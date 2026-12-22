use std::path::Path;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hongguo_reader_demo::ai_model::{AiClient, AiError, MAX_TEXT, ModelProfile};
use hongguo_reader_demo::chapter_heatmap::CachedBodies;
use hongguo_reader_demo::chapter_summary::{
    ChapterSummary, SUMMARY_PROMPT_VERSION, SummaryCache, SummaryKey, SummaryScope,
};
use serde::Serialize;

use crate::heatmap_bridge::read_config;
use crate::local_reader::PreviewLibrary;

pub struct SummarySession {
    progress: Mutex<SummaryProgress>,
    worker: Mutex<Option<SummaryWorker>>,
    #[cfg(test)]
    in_flight: AtomicUsize,
}

impl Default for SummarySession {
    fn default() -> Self {
        Self {
            progress: Mutex::new(SummaryProgress::default()),
            worker: Mutex::new(None),
            #[cfg(test)]
            in_flight: AtomicUsize::new(0),
        }
    }
}

#[derive(Default)]
struct SummaryProgress {
    generation: u64,
    target: Option<(String, String)>,
    body_sha256: Option<String>,
    scope_signature: Option<(String, String, u32)>,
    summary: Option<ChapterSummary>,
    running: bool,
    error: Option<String>,
    too_long: bool,
    missing: bool,
    notice: Option<String>,
}

struct SummaryWorker {
    generation: u64,
    book_id: String,
    cancelled: Arc<AtomicBool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChapterSummarySnapshot {
    pub book_id: String,
    pub chapter_id: String,
    pub chapter_title: String,
    pub configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    pub running: bool,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<ChapterSummary>,
}

impl SummarySession {
    fn signature(profile: Option<&ModelProfile>) -> Option<(String, String, u32)> {
        profile.map(|p| {
            (
                p.base_url().into(),
                p.model().into(),
                SUMMARY_PROMPT_VERSION,
            )
        })
    }

    pub fn reset(&self) {
        if let Ok(mut progress) = self.progress.lock() {
            let next = progress.generation.wrapping_add(1);
            if let Ok(mut worker) = self.worker.lock()
                && let Some(active) = worker.take()
            {
                active.cancelled.store(true, Ordering::Release);
            }
            *progress = SummaryProgress {
                generation: next,
                ..SummaryProgress::default()
            };
        }
    }

    pub fn prepare(
        &self,
        book_id: &str,
        chapter_id: &str,
        profile: Option<&ModelProfile>,
    ) -> Result<(), String> {
        let sig = Self::signature(profile);
        let mut progress = self.progress.lock().map_err(|_| "无法访问本章总结状态")?;
        if progress.scope_signature != sig {
            let next = progress.generation.wrapping_add(1);
            if let Ok(mut worker) = self.worker.lock()
                && let Some(active) = worker.take()
            {
                active.cancelled.store(true, Ordering::Release);
            }
            *progress = SummaryProgress {
                generation: next,
                target: Some((book_id.into(), chapter_id.into())),
                scope_signature: sig,
                ..SummaryProgress::default()
            };
        }
        Ok(())
    }

    pub fn cancel(&self, notice: Option<&str>, only_book: Option<&str>) -> bool {
        let mut progress = match self.progress.lock() {
            Ok(guard) => guard,
            Err(_) => return false,
        };
        if let Some(target_book) = only_book
            && progress.target.as_ref().map(|(b, _)| b.as_str()) != Some(target_book)
        {
            return false;
        }
        let was_running = progress.running;
        progress.generation = progress.generation.wrapping_add(1);
        progress.running = false;
        progress.error = None;
        progress.too_long = false;
        progress.missing = false;
        if let Some(message) = notice {
            progress.notice = if was_running {
                Some(message.into())
            } else {
                None
            };
        } else {
            progress.notice = None;
            if only_book.is_some() {
                progress.target = None;
                progress.body_sha256 = None;
                progress.summary = None;
            }
        }
        if let Ok(mut worker) = self.worker.lock()
            && worker
                .as_ref()
                .is_some_and(|active| only_book.is_none_or(|book| active.book_id == book))
            && let Some(active) = worker.take()
        {
            active.cancelled.store(true, Ordering::Release);
        }
        was_running
    }
}

fn make_scope(profile: &ModelProfile, book_id: &str, item_id: &str) -> SummaryScope {
    SummaryScope {
        book_id: book_id.into(),
        item_id: item_id.into(),
        base_url: profile.base_url().into(),
        model: profile.model().into(),
        prompt_version: SUMMARY_PROMPT_VERSION,
    }
}

fn error_message(error: &AiError) -> String {
    match error {
        AiError::TooLong => "本章正文超过 48 KiB 上限，暂不支持生成总结".into(),
        _ => error.to_string(),
    }
}

impl PreviewLibrary {
    fn has_shelf_book(&self, book_id: &str) -> bool {
        self.library()
            .map(|lib| lib.books.iter().any(|b| b.book.book_id == book_id))
            .unwrap_or(false)
    }

    fn resolve_cached_summary(
        &self,
        root: &Path,
        book_id: &str,
        chapter_id: &str,
        origin: &str,
        profile: &ModelProfile,
    ) -> Result<(Option<(String, String)>, Option<ChapterSummary>), String> {
        let cache = SummaryCache::open(&root.join("ai-chapter-scores.sqlite"))
            .map_err(|_| "无法访问章节总结缓存")?;
        let bodies = if origin == "local" {
            None
        } else {
            CachedBodies::open(&root.join("reader-cache.sqlite"))?
        };
        let scope = make_scope(profile, book_id, chapter_id);
        let body = self.chapter_body(book_id, chapter_id, origin, bodies.as_ref())?;
        match body {
            Some(text) if !text.trim().is_empty() => {
                let key = SummaryKey::new(scope, &text);
                let cached = cache.lookup(&key).map_err(|_| "无法读取章节总结缓存")?;
                Ok((Some((text, key.body_sha256)), cached))
            }
            _ => {
                let cached = cache.latest(&scope).map_err(|_| "无法读取章节总结缓存")?;
                Ok((None, cached))
            }
        }
    }

    pub fn chapter_summary_state(
        &self,
        book_id: &str,
        chapter_id: &str,
        origin: Option<&str>,
    ) -> Result<ChapterSummarySnapshot, String> {
        let root = self.data_root()?;
        let config = read_config(root)?;
        let profile = config.validate().ok();
        self.summary
            .prepare(book_id, chapter_id, profile.as_ref())?;
        let origin = self.heatmap_origin(book_id, origin)?;
        let catalog = self.heatmap_catalog(book_id, Some(origin))?;
        let chapter = catalog
            .into_iter()
            .find(|entry| entry.id == chapter_id)
            .ok_or_else(|| "找不到当前章节".to_string())?;

        let Some(profile) = profile else {
            return Ok(ChapterSummarySnapshot {
                book_id: book_id.into(),
                chapter_id: chapter.id,
                chapter_title: chapter.title,
                configured: false,
                endpoint: None,
                running: false,
                status: "unconfigured",
                notice: None,
                summary: None,
            });
        };

        let (body, cached) =
            self.resolve_cached_summary(root, book_id, chapter_id, origin, &profile)?;
        let progress = self
            .summary
            .progress
            .lock()
            .map_err(|_| "无法访问本章总结状态")?;
        let current_sha = body.as_ref().map(|(_, sha)| sha.as_str());
        let same_chapter = progress
            .target
            .as_ref()
            .is_some_and(|(b, c)| b == book_id && c == chapter_id);
        let same_body = current_sha.is_none() || progress.body_sha256.as_deref() == current_sha;
        let matches_target = same_chapter && same_body;

        let summary = cached.or_else(|| {
            if matches_target {
                progress.summary.clone()
            } else {
                None
            }
        });

        let (running, status, notice) = if matches_target && progress.running {
            (true, "running", progress.notice.clone())
        } else if matches_target && progress.too_long {
            (
                false,
                "too_long",
                progress.error.clone().or_else(|| progress.notice.clone()),
            )
        } else if matches_target && progress.error.is_some() {
            (false, "failed", progress.error.clone())
        } else if matches_target && progress.missing && body.is_none() && summary.is_none() {
            (false, "missing", progress.notice.clone())
        } else if summary.is_some() {
            (
                false,
                "ready",
                if matches_target {
                    progress.notice.clone()
                } else {
                    None
                },
            )
        } else {
            match &body {
                None => (false, "missing", None),
                Some((text, _)) if text.len() > MAX_TEXT => (
                    false,
                    "too_long",
                    Some("本章正文超过 48 KiB 上限，暂不支持生成总结".into()),
                ),
                Some(_) => (
                    false,
                    "ready",
                    if matches_target {
                        progress.notice.clone()
                    } else {
                        None
                    },
                ),
            }
        };

        Ok(ChapterSummarySnapshot {
            book_id: book_id.into(),
            chapter_id: chapter.id,
            chapter_title: chapter.title,
            configured: true,
            endpoint: Some(profile.endpoint()),
            running,
            status,
            notice,
            summary,
        })
    }

    pub fn chapter_summary_start(
        self: &Arc<Self>,
        book_id: &str,
        chapter_id: &str,
        origin: Option<&str>,
        force: bool,
    ) -> Result<ChapterSummarySnapshot, String> {
        let root = self.data_root()?.to_path_buf();
        let config = read_config(&root)?;
        let profile = config.validate().map_err(|err| err.to_string())?;
        let origin_str = self.heatmap_origin(book_id, origin)?;
        let catalog = self.heatmap_catalog(book_id, Some(origin_str))?;
        if !catalog.iter().any(|entry| entry.id == chapter_id) {
            return Err("找不到当前章节".into());
        }
        self.summary.prepare(book_id, chapter_id, Some(&profile))?;

        let (body, cached) =
            self.resolve_cached_summary(&root, book_id, chapter_id, origin_str, &profile)?;

        if !force && cached.is_some() {
            self.summary.cancel(None, None);
            return self.chapter_summary_state(book_id, chapter_id, Some(origin_str));
        }

        let Some((body_text, body_sha256)) = body else {
            self.summary.cancel(None, None);
            if let Ok(mut progress) = self.summary.progress.lock() {
                progress.target = Some((book_id.into(), chapter_id.into()));
                progress.body_sha256 = None;
                progress.summary = cached.clone();
                if cached.is_some() {
                    progress.missing = false;
                    progress.error = Some("当前章节缺少本地或离线缓存正文，请先加载章节".into());
                } else {
                    progress.missing = true;
                    progress.error = None;
                    progress.notice = Some("当前章节缺少本地或离线缓存正文，请先加载章节".into());
                }
            }
            return self.chapter_summary_state(book_id, chapter_id, Some(origin_str));
        };

        if body_text.len() > MAX_TEXT {
            self.summary.cancel(None, None);
            if let Ok(mut progress) = self.summary.progress.lock() {
                progress.target = Some((book_id.into(), chapter_id.into()));
                progress.body_sha256 = Some(body_sha256);
                progress.summary = cached.clone();
                let message = "本章正文超过 48 KiB 上限，暂不支持生成总结".to_string();
                if cached.is_some() {
                    progress.too_long = false;
                    progress.error = Some(message);
                } else {
                    progress.too_long = true;
                    progress.error = None;
                    progress.notice = Some(message);
                }
            }
            return self.chapter_summary_state(book_id, chapter_id, Some(origin_str));
        }

        let client = AiClient::new(&config).map_err(|err| err.to_string())?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let generation = {
            let mut progress = self
                .summary
                .progress
                .lock()
                .map_err(|_| "无法访问本章总结状态")?;
            if progress.running
                && progress
                    .target
                    .as_ref()
                    .is_some_and(|(b, c)| b == book_id && c == chapter_id)
                && progress.body_sha256.as_deref() == Some(body_sha256.as_str())
            {
                drop(progress);
                return self.chapter_summary_state(book_id, chapter_id, Some(origin_str));
            }
            if let Ok(mut worker) = self.summary.worker.lock()
                && let Some(previous) = worker.take()
            {
                previous.cancelled.store(true, Ordering::Release);
            }
            let next = progress.generation.wrapping_add(1);
            progress.generation = next;
            progress.target = Some((book_id.into(), chapter_id.into()));
            progress.body_sha256 = Some(body_sha256.clone());
            progress.summary = cached;
            progress.running = true;
            progress.error = None;
            progress.too_long = false;
            progress.missing = false;
            progress.notice = None;
            if let Ok(mut worker) = self.summary.worker.lock() {
                *worker = Some(SummaryWorker {
                    generation: next,
                    book_id: book_id.into(),
                    cancelled: cancelled.clone(),
                });
            }
            next
        };

        #[cfg(test)]
        self.summary.in_flight.fetch_add(1, Ordering::AcqRel);

        let library = Arc::clone(self);
        let book_id_owned = book_id.to_owned();
        let key = SummaryKey {
            scope: make_scope(&profile, book_id, chapter_id),
            body_sha256,
        };
        let spawn = std::thread::Builder::new()
            .name("qidu-chapter-summary".into())
            .spawn(move || {
                #[cfg(test)]
                struct InFlightGuard<'a>(&'a AtomicUsize);
                #[cfg(test)]
                impl Drop for InFlightGuard<'_> {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                #[cfg(test)]
                let _guard = InFlightGuard(&library.summary.in_flight);

                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                let result = client.summarize(&body_text);

                if let Ok(mut progress) = library.summary.progress.lock() {
                    let active_and_valid = !cancelled.load(Ordering::Acquire)
                        && progress.generation == generation
                        && progress.running
                        && library.ai_config_matches(&root, &config)
                        && library.has_shelf_book(&book_id_owned);

                    if active_and_valid {
                        match result {
                            Ok(summary) => {
                                let store_err = match SummaryCache::open(
                                    &root.join("ai-chapter-scores.sqlite"),
                                ) {
                                    Ok(cache) => cache
                                        .store(&key, &summary)
                                        .err()
                                        .map(|_| "写入章节总结缓存失败".to_string()),
                                    Err(_) => Some("无法访问章节总结缓存".to_string()),
                                };
                                if let Some(err_msg) = store_err {
                                    progress.running = false;
                                    progress.error = Some(err_msg);
                                    progress.too_long = false;
                                    progress.missing = false;
                                    progress.notice = None;
                                } else {
                                    progress.summary = Some(summary);
                                    progress.running = false;
                                    progress.error = None;
                                    progress.too_long = false;
                                    progress.missing = false;
                                    progress.notice = None;
                                }
                            }
                            Err(err) => {
                                progress.running = false;
                                progress.too_long = matches!(err, AiError::TooLong);
                                progress.missing = false;
                                progress.error = Some(error_message(&err));
                                progress.notice = None;
                            }
                        }
                    } else if progress.generation == generation {
                        progress.running = false;
                    }

                    if let Ok(mut worker) = library.summary.worker.lock()
                        && worker.as_ref().is_some_and(|w| w.generation == generation)
                    {
                        *worker = None;
                    }
                }
            });

        if spawn.is_err() {
            #[cfg(test)]
            self.summary.in_flight.fetch_sub(1, Ordering::AcqRel);
            if let Ok(mut progress) = self.summary.progress.lock() {
                if progress.generation == generation {
                    progress.running = false;
                }
                if let Ok(mut worker) = self.summary.worker.lock()
                    && worker.as_ref().is_some_and(|w| w.generation == generation)
                {
                    *worker = None;
                }
            }
            return Err("无法启动本章总结任务".into());
        }

        self.chapter_summary_state(book_id, chapter_id, Some(origin_str))
    }

    pub fn chapter_summary_cancel(&self) -> Result<Option<ChapterSummarySnapshot>, String> {
        let target = self
            .summary
            .progress
            .lock()
            .map_err(|_| "无法访问本章总结状态")?
            .target
            .clone();
        self.summary
            .cancel(Some("已取消；已发送的请求无法撤回"), None);
        if let Some((book_id, chapter_id)) = target {
            self.chapter_summary_state(&book_id, &chapter_id, None)
                .map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn cancel_summary_for_book(&self, book_id: &str) {
        self.summary.cancel(None, Some(book_id));
    }

    pub fn cancel_all_summaries(&self) {
        self.summary.cancel(None, None);
    }

    pub fn cancel_summary_if_book_missing(&self) {
        let target_book = self
            .summary
            .progress
            .lock()
            .ok()
            .and_then(|p| p.target.as_ref().map(|(b, _)| b.clone()));
        if let Some(book_id) = target_book
            && !self.has_shelf_book(&book_id)
        {
            self.cancel_summary_for_book(&book_id);
        }
    }

    pub fn delete_book_summaries(&self, book_id: &str) {
        if let Ok(mut progress) = self.summary.progress.lock()
            && progress.target.as_ref().is_some_and(|(b, _)| b == book_id)
        {
            progress.summary = None;
        }
        if let Ok(root) = self.data_root()
            && let Ok(cache) = SummaryCache::open(&root.join("ai-chapter-scores.sqlite"))
        {
            let _ = cache.delete_book(book_id);
        }
    }

    pub fn prune_orphaned_summaries(&self) {
        if let (Ok(root), Ok(library)) = (self.data_root(), self.library()) {
            let keep: Vec<&str> = library
                .books
                .iter()
                .map(|saved| saved.book.book_id.as_str())
                .collect();
            if let Ok(mut progress) = self.summary.progress.lock()
                && progress
                    .target
                    .as_ref()
                    .is_some_and(|(b, _)| !keep.contains(&b.as_str()))
            {
                progress.target = None;
                progress.body_sha256 = None;
                progress.summary = None;
            }
            if let Ok(cache) = SummaryCache::open(&root.join("ai-chapter-scores.sqlite")) {
                let _ = cache.retain_books(keep);
            }
        }
    }
}

#[tauri::command]
pub async fn chapter_summary_state(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
    chapter_id: String,
    origin: Option<String>,
) -> Result<ChapterSummarySnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.chapter_summary_state(&book_id, &chapter_id, origin.as_deref())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn chapter_summary_start(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
    chapter_id: String,
    origin: Option<String>,
    force: bool,
) -> Result<ChapterSummarySnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.chapter_summary_start(&book_id, &chapter_id, origin.as_deref(), force)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn chapter_summary_cancel(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<Option<ChapterSummarySnapshot>, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.chapter_summary_cancel())
        .await
        .map_err(|err| err.to_string())?
}

#[cfg(test)]
mod tests {
    use crate::local_reader::PreviewLibrary;
    use hongguo_reader_demo::ai_model::{AiConfig, MAX_TEXT};
    use hongguo_reader_demo::chapter_summary::{
        ChapterPacing, ChapterSummary, SUMMARY_PROMPT_VERSION, SummaryCache, SummaryKey,
        SummaryScope,
    };
    use serde_json::Value;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        sync::{Arc, atomic::Ordering, mpsc},
        time::{Duration, Instant},
    };

    fn fixture_with_body(body: &str) -> (tempfile::TempDir, String) {
        use hongguo_reader_demo::local_books::{ImportInput, commit_book, prepare_book};
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("sample.txt");
        std::fs::write(&source, format!("第一章 起点\n\n{body}\n")).unwrap();
        let imported = commit_book(
            directory.path(),
            prepare_book(ImportInput::File(source)).unwrap(),
            "测试手记".into(),
        )
        .unwrap();
        let id = imported.book.book_id.clone();
        let mut library =
            hongguo_reader_demo::library::Library::open(directory.path().join("library.json"))
                .unwrap();
        library.register_local(imported.book, imported.format);
        library.save().unwrap();
        (directory, id)
    }

    fn add_local_book(
        root: &std::path::Path,
        file_name: &str,
        title: &str,
        body: &str,
        pinned: bool,
    ) -> String {
        use hongguo_reader_demo::local_books::{ImportInput, commit_book, prepare_book};
        let source = root.join(file_name);
        std::fs::write(&source, format!("第一章 起点\n\n{body}\n")).unwrap();
        let imported = commit_book(
            root,
            prepare_book(ImportInput::File(source)).unwrap(),
            title.into(),
        )
        .unwrap();
        let id = imported.book.book_id.clone();
        let mut library =
            hongguo_reader_demo::library::Library::open(root.join("library.json")).unwrap();
        library.register_local(imported.book, imported.format);
        if !pinned && let Some(saved) = library.books.iter_mut().find(|b| b.book.book_id == id) {
            saved.pinned = false;
        }
        library.save().unwrap();
        id
    }

    fn read_request(stream: TcpStream) -> Value {
        let mut reader = BufReader::new(stream);
        let mut content_length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                content_length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; content_length];
        reader.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn wait_for_summary(preview: &PreviewLibrary, book_id: &str, chapter_id: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(state) = preview.chapter_summary_state(book_id, chapter_id, Some("local"))
                && !state.running
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("summary worker did not finish in time");
    }

    fn wait_for_workers_idle(preview: &PreviewLibrary) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while preview.summary.in_flight.load(Ordering::Acquire) > 0 {
            assert!(
                Instant::now() < deadline,
                "summary background worker did not exit in time"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn reports_unconfigured_and_too_long_without_network_calls() {
        let oversized = "甲".repeat(MAX_TEXT + 64);
        let (directory, book_id) = fixture_with_body(&oversized);
        let preview = Arc::new(PreviewLibrary::open(Some(directory.path()), &[]).unwrap());

        let unconfigured = preview
            .chapter_summary_state(&book_id, "local-chapter:0", Some("local"))
            .unwrap();
        assert_eq!(unconfigured.status, "unconfigured");
        assert!(!unconfigured.configured);

        preview
            .ai_settings_save(AiConfig {
                base_url: "http://127.0.0.1:9/v1".into(),
                model: "test-model".into(),
                api_key: String::new(),
            })
            .unwrap();

        let too_long = preview
            .chapter_summary_state(&book_id, "local-chapter:0", Some("local"))
            .unwrap();
        assert_eq!(too_long.status, "too_long");
        assert!(too_long.summary.is_none());

        let start_too_long = preview
            .chapter_summary_start(&book_id, "local-chapter:0", Some("local"), false)
            .unwrap();
        assert_eq!(start_too_long.status, "too_long");
        assert!(!start_too_long.running);
        assert!(start_too_long.summary.is_none());
    }

    #[test]
    fn caches_summary_and_preserves_existing_card_when_force_regenerate_fails() {
        let body_text = "沈砚在渡口遇到青竹伞客。";
        let (directory, book_id) = fixture_with_body(body_text);
        let preview = Arc::new(PreviewLibrary::open(Some(directory.path()), &[]).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            // Request 1: valid summary
            let (mut stream1, _) = listener.accept().unwrap();
            let req1 = read_request(stream1.try_clone().unwrap());
            assert_eq!(req1["messages"][0]["role"], "system");
            assert!(
                req1["messages"][1]["content"]
                    .as_str()
                    .unwrap()
                    .contains(body_text)
            );
            let ok_body = r#"{"choices":[{"message":{"content":"{\"pacing\":\"climax\",\"headline\":\"雨夜渡口相逢\",\"events\":[\"沈砚下石阶\",\"青竹伞客偏伞\"],\"characters\":[{\"name\":\"沈砚\",\"action\":\"提空书箱候船\"}]}"}}]}"#;
            write!(
                stream1,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                ok_body.len(),
                ok_body
            )
            .unwrap();

            // Request 2 (force regenerate): 500 failure
            let (mut stream2, _) = listener.accept().unwrap();
            let _ = read_request(stream2.try_clone().unwrap());
            write!(
                stream2,
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        });

        preview
            .ai_settings_save(AiConfig {
                base_url: format!("http://{address}/v1"),
                model: "test-model".into(),
                api_key: String::new(),
            })
            .unwrap();

        preview
            .chapter_summary_start(&book_id, "local-chapter:0", Some("local"), false)
            .unwrap();
        wait_for_summary(&preview, &book_id, "local-chapter:0");

        let ready = preview
            .chapter_summary_state(&book_id, "local-chapter:0", Some("local"))
            .unwrap();
        assert_eq!(ready.status, "ready");
        assert_eq!(
            ready.summary.as_ref().unwrap().pacing,
            ChapterPacing::Climax
        );
        assert_eq!(ready.summary.as_ref().unwrap().headline, "雨夜渡口相逢");

        // Second start with force=false hits cache without consuming socket
        let cached_hit = preview
            .chapter_summary_start(&book_id, "local-chapter:0", Some("local"), false)
            .unwrap();
        assert!(!cached_hit.running);
        assert_eq!(
            cached_hit.summary.as_ref().unwrap().headline,
            "雨夜渡口相逢"
        );

        // Force regenerate fails with 500, preserving cached summary!
        preview
            .chapter_summary_start(&book_id, "local-chapter:0", Some("local"), true)
            .unwrap();
        wait_for_summary(&preview, &book_id, "local-chapter:0");
        server.join().unwrap();
        wait_for_workers_idle(&preview);

        let failed = preview
            .chapter_summary_state(&book_id, "local-chapter:0", Some("local"))
            .unwrap();
        assert_eq!(failed.status, "failed");
        assert!(failed.notice.is_some());
        assert_eq!(
            failed.summary.as_ref().unwrap().headline,
            "雨夜渡口相逢",
            "failed regenerate must never overwrite existing cached summary"
        );
    }

    #[test]
    fn cancel_and_book_removal_prevent_late_writes_and_clean_up_book_rows() {
        let (directory, book_id) = fixture_with_body("正文内容。");
        let preview = Arc::new(PreviewLibrary::open(Some(directory.path()), &[]).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (received_tx, received_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let req = read_request(stream.try_clone().unwrap());
            received_tx.send(req).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let body = r#"{"choices":[{"message":{"content":"{\"pacing\":\"plot\",\"headline\":\"不应落盘\",\"events\":[\"事件\"],\"characters\":[]}"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });

        let base_url = format!("http://{address}/v1");
        preview
            .ai_settings_save(AiConfig {
                base_url: base_url.clone(),
                model: "test-model".into(),
                api_key: String::new(),
            })
            .unwrap();
        preview
            .chapter_summary_start(&book_id, "local-chapter:0", Some("local"), false)
            .unwrap();
        let req = received_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(req["messages"][0]["role"], "system");
        assert!(
            req["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains("正文内容。")
        );

        let cancelled = preview.chapter_summary_cancel().unwrap().unwrap();
        assert!(!cancelled.running);
        assert_eq!(cancelled.status, "ready");
        assert_eq!(
            cancelled.notice.as_deref(),
            Some("已取消；已发送的请求无法撤回")
        );
        release_tx.send(()).unwrap();
        server.join().unwrap();
        wait_for_workers_idle(&preview);

        let cache = SummaryCache::open(&directory.path().join("ai-chapter-scores.sqlite")).unwrap();
        let key = SummaryKey::new(
            SummaryScope {
                book_id: book_id.clone(),
                item_id: "local-chapter:0".into(),
                base_url,
                model: "test-model".into(),
                prompt_version: SUMMARY_PROMPT_VERSION,
            },
            "正文内容。",
        );
        assert_eq!(cache.lookup(&key).unwrap(), None);

        // Seed a cached row, verify shelf_remove_book deletes it
        cache
            .store(
                &key,
                &ChapterSummary {
                    pacing: ChapterPacing::Setup,
                    headline: "待清理梗概".into(),
                    events: vec!["事件".into()],
                    characters: vec![],
                },
            )
            .unwrap();
        assert!(cache.lookup(&key).unwrap().is_some());
        preview.shelf_remove_book(&book_id).unwrap();
        assert_eq!(cache.lookup(&key).unwrap(), None);
    }

    #[test]
    fn in_flight_ai_settings_save_discards_late_worker_response_without_caching() {
        let (directory, book_id) = fixture_with_body("切换模型测试正文。");
        let preview = Arc::new(PreviewLibrary::open(Some(directory.path()), &[]).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (received_tx, received_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let req = read_request(stream.try_clone().unwrap());
            received_tx.send(req).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let body = r#"{"choices":[{"message":{"content":"{\"pacing\":\"plot\",\"headline\":\"旧配置晚到响应\",\"events\":[\"不应写入数据库\"],\"characters\":[]}"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });

        let base_url = format!("http://{address}/v1");
        preview
            .ai_settings_save(AiConfig {
                base_url: base_url.clone(),
                model: "model-v1".into(),
                api_key: String::new(),
            })
            .unwrap();
        preview
            .chapter_summary_start(&book_id, "local-chapter:0", Some("local"), false)
            .unwrap();
        let req = received_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(req["model"], "model-v1");

        // Switch model while the HTTP request is in-flight before server replies
        preview
            .ai_settings_save(AiConfig {
                base_url: base_url.clone(),
                model: "model-v2".into(),
                api_key: String::new(),
            })
            .unwrap();

        let switched_state = preview
            .chapter_summary_state(&book_id, "local-chapter:0", Some("local"))
            .unwrap();
        assert!(!switched_state.running);
        assert!(switched_state.summary.is_none());

        release_tx.send(()).unwrap();
        server.join().unwrap();
        wait_for_workers_idle(&preview);

        let cache = SummaryCache::open(&directory.path().join("ai-chapter-scores.sqlite")).unwrap();
        for model in ["model-v1", "model-v2"] {
            let scope = SummaryScope {
                book_id: book_id.clone(),
                item_id: "local-chapter:0".into(),
                base_url: base_url.clone(),
                model: model.into(),
                prompt_version: SUMMARY_PROMPT_VERSION,
            };
            let key = SummaryKey::new(scope.clone(), "切换模型测试正文。");
            assert_eq!(
                cache.lookup(&key).unwrap(),
                None,
                "late worker response must not be cached under {model}"
            );
            assert_eq!(cache.latest(&scope).unwrap(), None);
        }
    }

    #[test]
    fn clear_unpinned_backup_restore_and_shutdown_clean_up_summaries_and_workers() {
        let directory = tempfile::tempdir().unwrap();
        let pinned_id =
            add_local_book(directory.path(), "pinned.txt", "置顶书", "置顶正文。", true);
        let unpinned_id = add_local_book(
            directory.path(),
            "unpinned.txt",
            "未置顶书",
            "未置顶正文。",
            false,
        );
        let preview = Arc::new(PreviewLibrary::open(Some(directory.path()), &[]).unwrap());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let base_url = format!("http://{address}/v1");
        preview
            .ai_settings_save(AiConfig {
                base_url: base_url.clone(),
                model: "test-model".into(),
                api_key: String::new(),
            })
            .unwrap();

        let backup_path = directory.path().join("exports/shelf-backup.json");
        preview
            .export_library_backup(&backup_path.to_string_lossy())
            .unwrap();

        let cache = SummaryCache::open(&directory.path().join("ai-chapter-scores.sqlite")).unwrap();
        let sample = ChapterSummary {
            pacing: ChapterPacing::Plot,
            headline: "测试缓存卡片".into(),
            events: vec!["事件一".into()],
            characters: vec![],
        };
        let pinned_key = SummaryKey::new(
            SummaryScope {
                book_id: pinned_id.clone(),
                item_id: "local-chapter:0".into(),
                base_url: base_url.clone(),
                model: "test-model".into(),
                prompt_version: SUMMARY_PROMPT_VERSION,
            },
            "置顶正文。",
        );
        let unpinned_key = SummaryKey::new(
            SummaryScope {
                book_id: unpinned_id.clone(),
                item_id: "local-chapter:0".into(),
                base_url: base_url.clone(),
                model: "test-model".into(),
                prompt_version: SUMMARY_PROMPT_VERSION,
            },
            "未置顶正文。",
        );
        cache.store(&pinned_key, &sample).unwrap();
        cache.store(&unpinned_key, &sample).unwrap();

        // Start an in-flight summary on unpinned_id, then clear unpinned books
        let (received_tx, received_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            // Connection 1: unpinned in-flight during shelf_clear_unpinned
            let (mut stream1, _) = listener.accept().unwrap();
            let _ = read_request(stream1.try_clone().unwrap());
            received_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let body = r#"{"choices":[{"message":{"content":"{\"pacing\":\"plot\",\"headline\":\"已删未置顶书响应\",\"events\":[\"不应落盘\"],\"characters\":[]}"}}]}"#;
            write!(
                stream1,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();

            // Connection 2: pinned in-flight during heatmap_shutdown
            let (mut stream2, _) = listener.accept().unwrap();
            let _ = read_request(stream2.try_clone().unwrap());
            received_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            write!(
                stream2,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });

        preview
            .chapter_summary_start(&unpinned_id, "local-chapter:0", Some("local"), true)
            .unwrap();
        received_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        preview.shelf_clear_unpinned().unwrap();
        release_tx.send(()).unwrap();
        wait_for_workers_idle(&preview);

        assert_eq!(
            cache.lookup(&pinned_key).unwrap(),
            Some(sample.clone()),
            "pinned book summary must survive shelf_clear_unpinned"
        );
        assert_eq!(
            cache.lookup(&unpinned_key).unwrap(),
            None,
            "unpinned book summary and late worker must be cleaned up"
        );

        // Seed an orphan book summary, restore backup, verify orphan pruned while restored books kept
        let orphan_key = SummaryKey::new(
            SummaryScope {
                book_id: "orphan-book".into(),
                item_id: "local-chapter:0".into(),
                base_url: base_url.clone(),
                model: "test-model".into(),
                prompt_version: SUMMARY_PROMPT_VERSION,
            },
            "孤儿正文。",
        );
        cache.store(&orphan_key, &sample).unwrap();
        preview
            .restore_library_backup(&backup_path.to_string_lossy())
            .unwrap();
        assert_eq!(cache.lookup(&orphan_key).unwrap(), None);
        assert_eq!(cache.lookup(&pinned_key).unwrap(), Some(sample));

        // Verify heatmap_shutdown cancels an in-flight summary worker
        cache.delete_book(&pinned_id).unwrap();
        preview
            .chapter_summary_start(&pinned_id, "local-chapter:0", Some("local"), false)
            .unwrap();
        received_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        preview.heatmap_shutdown();
        release_tx.send(()).unwrap();
        server.join().unwrap();
        wait_for_workers_idle(&preview);
        assert_eq!(
            cache.lookup(&pinned_key).unwrap(),
            None,
            "heatmap_shutdown must cancel in-flight summary worker"
        );
    }
}

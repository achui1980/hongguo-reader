use crate::local_reader::{ChapterEntry, PreviewLibrary};
use hongguo_reader_demo::{
    ai_model::{AiClient, AiConfig, AiError, ModelProfile, RUBRIC_VERSION},
    chapter_heatmap::{CachedBodies, ScoreCache, ScoreKey, ScoreScope},
    library::BookOrigin,
    model::ChapterItem,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[derive(Default)]
pub struct HeatmapSession {
    generation: AtomicU64,
    active: Mutex<Option<ActiveRun>>,
    progress: Mutex<HeatmapProgress>,
}

struct ActiveRun {
    generation: u64,
    book_id: String,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct HeatmapProgress {
    book_id: Option<String>,
    profile: Option<(String, String)>,
    running: bool,
    completed: usize,
    skipped: usize,
    failed: usize,
    notice: Option<String>,
    cells: HashMap<String, HeatmapCellState>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeatmapCellState {
    Pending,
    Missing,
    Rated(u8),
    Failed,
    TooLong,
}

#[derive(Serialize)]
pub struct AiSettingsPayload {
    base_url: String,
    model: String,
    api_key: String,
    configured: bool,
    endpoint: Option<String>,
    notice: Option<String>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct AiConfigInput {
    base_url: String,
    model: String,
    api_key: String,
}

impl From<AiConfigInput> for AiConfig {
    fn from(value: AiConfigInput) -> Self {
        Self {
            base_url: value.base_url,
            model: value.model,
            api_key: value.api_key,
        }
    }
}

#[derive(Serialize)]
pub struct HeatmapChapter {
    id: String,
    title: String,
    is_read: bool,
    status: &'static str,
    score: Option<u8>,
}

#[derive(Serialize)]
pub struct HeatmapSnapshot {
    book_id: String,
    configured: bool,
    endpoint: Option<String>,
    running: bool,
    completed: usize,
    skipped: usize,
    failed: usize,
    notice: Option<String>,
    chapters: Vec<HeatmapChapter>,
}

fn settings_path(root: &Path) -> PathBuf {
    root.join("ai-settings.json")
}

pub(crate) fn read_config(root: &Path) -> Result<AiConfig, String> {
    AiConfig::load(&settings_path(root)).map_err(|_| "无法读取 AI 模型设置".into())
}

fn to_payload(config: AiConfig) -> AiSettingsPayload {
    let profile = config.validate().ok();
    AiSettingsPayload {
        base_url: config.base_url,
        model: config.model,
        api_key: config.api_key,
        configured: profile.is_some(),
        endpoint: profile.map(|profile| profile.endpoint()),
        notice: None,
    }
}

impl HeatmapSession {
    fn cancel(&self, notice: Option<&str>, book_id: Option<&str>) {
        let cancelled = self
            .active
            .lock()
            .ok()
            .and_then(|active| {
                active.as_ref().and_then(|run| {
                    if book_id.is_none_or(|id| id == run.book_id) {
                        run.cancel.store(true, Ordering::Release);
                        Some(())
                    } else {
                        None
                    }
                })
            })
            .is_some();
        if cancelled {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        if let Ok(mut progress) = self.progress.lock()
            && book_id.is_none_or(|id| progress.book_id.as_deref() == Some(id))
        {
            progress.running = false;
            if let Some(notice) = notice {
                progress.notice = Some(notice.into());
            }
        }
    }

    fn reset(&self) {
        self.cancel(None, None);
        if let Ok(mut progress) = self.progress.lock() {
            *progress = HeatmapProgress::default();
        }
    }

    fn prepare(&self, book_id: &str, profile: Option<&ModelProfile>) -> Result<(), String> {
        let mut progress = self.progress.lock().map_err(|_| "无法访问热力图状态")?;
        let profile_key = profile.map(|value| (value.base_url().into(), value.model().into()));
        if progress.book_id.as_deref() != Some(book_id) || progress.profile != profile_key {
            *progress = HeatmapProgress {
                book_id: Some(book_id.into()),
                profile: profile_key,
                ..HeatmapProgress::default()
            };
        }
        Ok(())
    }

    fn current(&self, generation: u64, cancel: &AtomicBool) -> bool {
        !cancel.load(Ordering::Acquire)
            && self.generation.load(Ordering::Acquire) == generation
            && self.active.lock().is_ok_and(|active| {
                active
                    .as_ref()
                    .is_some_and(|run| run.generation == generation)
            })
    }

    fn finish(&self, generation: u64) {
        if let Ok(mut active) = self.active.lock()
            && active
                .as_ref()
                .is_some_and(|run| run.generation == generation)
        {
            *active = None;
        }
        if self.generation.load(Ordering::Acquire) == generation
            && let Ok(mut progress) = self.progress.lock()
        {
            progress.running = false;
            progress.notice = Some("分析结束".into());
        }
    }

    fn record(&self, generation: u64, cell_id: &str, cell: HeatmapCellState, counter: Counter) {
        if self.generation.load(Ordering::Acquire) != generation {
            return;
        }
        if let Ok(mut progress) = self.progress.lock() {
            progress.cells.insert(cell_id.into(), cell);
            match counter {
                Counter::Completed => progress.completed += 1,
                Counter::Skipped => progress.skipped += 1,
                Counter::Failed => progress.failed += 1,
            }
        }
    }
}

enum Counter {
    Completed,
    Skipped,
    Failed,
}

impl PreviewLibrary {
    pub(crate) fn data_root(&self) -> Result<&Path, String> {
        self.root
            .as_deref()
            .ok_or_else(|| "尚未连接预览书库".into())
    }

    pub fn ai_settings_get(&self) -> Result<AiSettingsPayload, String> {
        Ok(to_payload(read_config(self.data_root()?)?))
    }

    pub fn ai_settings_save(&self, config: AiConfig) -> Result<AiSettingsPayload, String> {
        config.validate().map_err(|error| error.to_string())?;
        let root = self.data_root()?;
        let path = settings_path(root);
        let previous = AiConfig::load(&path).ok();
        config
            .save(&path)
            .map_err(|_| "无法保存 AI 模型设置".to_string())?;
        if previous.as_ref() != Some(&config) {
            self.heatmap.reset();
            self.summary.reset();
        }
        Ok(to_payload(config))
    }

    pub fn ai_settings_probe(config: AiConfig) -> Result<String, String> {
        AiClient::new(&config)
            .and_then(|client| client.probe())
            .map(|()| "连接测试通过".into())
            .map_err(|error| error.to_string())
    }

    pub fn set_chapter_read(
        &self,
        book_id: &str,
        chapter_id: &str,
        read: bool,
    ) -> Result<bool, String> {
        if !self
            .heatmap_catalog(book_id, None)?
            .iter()
            .any(|chapter| chapter.id == chapter_id)
        {
            return Err("找不到当前章节".into());
        }
        if !read && self.library()?.chapter_is_read(book_id, chapter_id) {
            self.cancel_heatmap_for_book(book_id);
        }
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let mut changed = false;
        store.update(|raw| {
            if raw["read_chapters"].is_null() {
                raw["read_chapters"] = serde_json::json!({});
            }
            let map = raw["read_chapters"]
                .as_object_mut()
                .ok_or("书库字段 read_chapters 格式无效")?;
            if !map.contains_key(book_id) && read {
                map.insert(book_id.into(), serde_json::json!([]));
            }
            let Some(chapters) = map.get_mut(book_id) else {
                return Ok(());
            };
            let ids = chapters
                .as_array_mut()
                .ok_or("书库字段 read_chapters 格式无效")?;
            if ids.iter().any(|id| !id.is_string()) {
                return Err("书库字段 read_chapters 格式无效".into());
            }
            let exists = ids.iter().any(|id| id.as_str() == Some(chapter_id));
            if read && !exists {
                ids.push(serde_json::json!(chapter_id));
                changed = true;
            } else if !read && exists {
                ids.retain(|id| id.as_str() != Some(chapter_id));
                changed = true;
            }
            if ids.is_empty() {
                map.remove(book_id);
            }
            if map.is_empty() {
                raw.as_object_mut().unwrap().remove("read_chapters");
            }
            Ok(())
        })?;
        Ok(changed)
    }

    pub(crate) fn heatmap_catalog(
        &self,
        book_id: &str,
        origin: Option<&str>,
    ) -> Result<Vec<ChapterEntry>, String> {
        let library = self.library()?;
        let saved = library
            .books
            .iter()
            .find(|saved| saved.book.book_id == book_id)
            .ok_or("书库中没有找到这本书")?;
        match (&saved.origin, origin) {
            (BookOrigin::Local { .. }, Some("hongguo")) | (BookOrigin::Hongguo, Some("local")) => {
                return Err("书籍来源已变更，请重试".into());
            }
            _ => {}
        }
        if matches!(saved.origin, BookOrigin::Local { .. }) {
            return self.with_local_book(book_id, |_, parsed| {
                Ok(parsed
                    .chapters
                    .iter()
                    .map(|chapter| ChapterEntry {
                        id: chapter.item_id.clone(),
                        title: chapter.title.clone(),
                    })
                    .collect())
            });
        }
        let chapters = self.online_find_catalog(book_id).ok().or_else(|| {
            saved.catalog_ids.as_ref().map(|ids| {
                ids.iter()
                    .enumerate()
                    .map(|(index, id)| ChapterItem {
                        item_id: id.clone(),
                        title: id.clone(),
                        chapter_index: index as u32,
                    })
                    .collect()
            })
        });
        chapters
            .map(|chapters| {
                chapters
                    .into_iter()
                    .map(|chapter| ChapterEntry {
                        id: chapter.item_id,
                        title: chapter.title,
                    })
                    .collect()
            })
            .ok_or_else(|| "请先打开这本红果书籍的目录".into())
    }

    pub(crate) fn heatmap_origin(
        &self,
        book_id: &str,
        requested: Option<&str>,
    ) -> Result<&'static str, String> {
        let saved = self
            .library()?
            .books
            .into_iter()
            .find(|saved| saved.book.book_id == book_id)
            .ok_or("书库中没有找到这本书")?;
        let origin = match saved.origin {
            BookOrigin::Local { .. } => "local",
            BookOrigin::Hongguo => "hongguo",
        };
        if requested.is_some_and(|requested| requested != origin) {
            return Err("书籍来源已变更，请重试".into());
        }
        Ok(origin)
    }

    pub(crate) fn chapter_body(
        &self,
        book_id: &str,
        chapter_id: &str,
        origin: &str,
        cached: Option<&CachedBodies>,
    ) -> Result<Option<String>, String> {
        if origin == "local" {
            return self.with_local_book(book_id, |_, parsed| {
                Ok(parsed
                    .chapters
                    .iter()
                    .find(|chapter| chapter.item_id == chapter_id)
                    .map(|chapter| chapter.text.clone()))
            });
        }
        cached
            .map(|cache| cache.body(book_id, chapter_id))
            .unwrap_or(Ok(None))
    }

    fn chapter_is_read(&self, book_id: &str, chapter_id: &str) -> Result<bool, String> {
        Ok(self.library()?.chapter_is_read(book_id, chapter_id))
    }

    pub fn heatmap_state(
        &self,
        book_id: &str,
        origin: Option<&str>,
    ) -> Result<HeatmapSnapshot, String> {
        let root = self.data_root()?;
        let config = read_config(root)?;
        let profile = config.validate().ok();
        self.heatmap.prepare(book_id, profile.as_ref())?;
        let origin = self.heatmap_origin(book_id, origin)?;
        let catalog = self.heatmap_catalog(book_id, Some(origin))?;
        let library = self.library()?;
        let scores = ScoreCache::open(&root.join("ai-chapter-scores.sqlite"))
            .map_err(|_| "无法访问章节评分缓存")?;
        let source = if origin == "local" {
            None
        } else {
            CachedBodies::open(&root.join("reader-cache.sqlite"))?
        };
        let progress = self
            .heatmap
            .progress
            .lock()
            .map_err(|_| "无法访问热力图状态")?;
        let mut chapters = Vec::with_capacity(catalog.len());
        for entry in catalog {
            let is_read = library.chapter_is_read(book_id, &entry.id);
            let (status, score) = if !is_read {
                ("unread", None)
            } else if let Some(cell) = progress.cells.get(&entry.id).copied() {
                match cell {
                    HeatmapCellState::Pending => ("pending", None),
                    HeatmapCellState::Missing => ("missing", None),
                    HeatmapCellState::Rated(score) => ("rated", Some(score)),
                    HeatmapCellState::Failed => ("failed", None),
                    HeatmapCellState::TooLong => ("too_long", None),
                }
            } else if let Some(profile) = &profile {
                let scope = make_scope(profile, book_id, entry.id.clone());
                match self.chapter_body(book_id, &entry.id, origin, source.as_ref())? {
                    Some(body) if !body.trim().is_empty() => {
                        let key = ScoreKey::new(scope, &body);
                        match scores.lookup(&key).map_err(|_| "无法读取章节评分缓存")? {
                            Some(score) => ("rated", Some(score)),
                            None => ("pending", None),
                        }
                    }
                    _ => match scores.latest(&scope).map_err(|_| "无法读取章节评分缓存")?
                    {
                        Some(score) => ("rated", Some(score)),
                        None => ("missing", None),
                    },
                }
            } else {
                ("pending", None)
            };
            chapters.push(HeatmapChapter {
                id: entry.id,
                title: entry.title,
                is_read,
                status,
                score,
            });
        }
        Ok(HeatmapSnapshot {
            book_id: book_id.into(),
            configured: profile.is_some(),
            endpoint: profile.map(|profile| profile.endpoint()),
            running: progress.running,
            completed: progress.completed,
            skipped: progress.skipped,
            failed: progress.failed,
            notice: progress.notice.clone(),
            chapters,
        })
    }

    pub fn heatmap_start(
        self: &Arc<Self>,
        book_id: &str,
        origin: Option<&str>,
    ) -> Result<HeatmapSnapshot, String> {
        let root = self.data_root()?.to_path_buf();
        let config = read_config(&root)?;
        let profile = config.validate().map_err(|error| error.to_string())?;
        let origin = self.heatmap_origin(book_id, origin)?;
        let catalog = self.heatmap_catalog(book_id, Some(origin))?;
        self.heatmap.prepare(book_id, Some(&profile))?;
        let library = self.library()?;
        let candidates = catalog
            .into_iter()
            .filter(|chapter| library.chapter_is_read(book_id, &chapter.id))
            .collect::<Vec<_>>();
        let cancel = Arc::new(AtomicBool::new(false));
        let generation;
        {
            let mut active = self
                .heatmap
                .active
                .lock()
                .map_err(|_| "无法访问热力图任务")?;
            if active.is_some() {
                return Err("章节分析任务正在结束，请稍后重试".into());
            }
            generation = self.heatmap.generation.fetch_add(1, Ordering::AcqRel) + 1;
            *active = Some(ActiveRun {
                generation,
                book_id: book_id.into(),
                cancel: cancel.clone(),
            });
        }
        {
            let mut progress = self
                .heatmap
                .progress
                .lock()
                .map_err(|_| "无法访问热力图状态")?;
            progress.running = true;
            progress.completed = 0;
            progress.skipped = 0;
            progress.failed = 0;
            progress.notice = None;
            progress.cells.clear();
            progress.cells.extend(
                candidates
                    .iter()
                    .map(|chapter| (chapter.id.clone(), HeatmapCellState::Pending)),
            );
        }
        let library = Arc::clone(self);
        let worker_config = config.clone();
        let worker_profile = profile;
        let worker_origin = origin.to_owned();
        let worker_book_id = book_id.to_owned();
        let spawn = std::thread::Builder::new()
            .name("qidu-chapter-heatmap".into())
            .spawn(move || {
                library.run_heatmap(
                    generation,
                    &cancel,
                    &root,
                    &worker_config,
                    &worker_profile,
                    &worker_origin,
                    &worker_book_id,
                    candidates,
                );
                library.heatmap.finish(generation);
            });
        if spawn.is_err() {
            self.heatmap.finish(generation);
            return Err("无法启动章节分析任务".into());
        }
        self.heatmap_state(book_id, Some(origin))
    }

    fn run_heatmap(
        &self,
        generation: u64,
        cancel: &AtomicBool,
        root: &Path,
        config: &AiConfig,
        profile: &ModelProfile,
        origin: &str,
        book_id: &str,
        chapters: Vec<ChapterEntry>,
    ) {
        let Ok(scores) = ScoreCache::open(&root.join("ai-chapter-scores.sqlite")) else {
            if let Ok(mut progress) = self.heatmap.progress.lock() {
                progress.notice = Some("无法访问章节评分缓存".into());
            }
            return;
        };
        let cached = if origin == "local" {
            None
        } else {
            match CachedBodies::open(&root.join("reader-cache.sqlite")) {
                Ok(cache) => cache,
                Err(_) => {
                    if let Ok(mut progress) = self.heatmap.progress.lock() {
                        progress.notice = Some("无法读取本机正文缓存".into());
                    }
                    return;
                }
            }
        };
        for chapter in chapters {
            if !self.heatmap.current(generation, cancel) {
                break;
            }
            let Ok(is_read) = self.chapter_is_read(book_id, &chapter.id) else {
                self.heatmap.record(
                    generation,
                    &chapter.id,
                    HeatmapCellState::Failed,
                    Counter::Failed,
                );
                continue;
            };
            if !is_read {
                self.heatmap.record(
                    generation,
                    &chapter.id,
                    HeatmapCellState::Pending,
                    Counter::Skipped,
                );
                continue;
            }
            let scope = make_scope(profile, book_id, chapter.id.clone());
            let body = match self.chapter_body(book_id, &chapter.id, origin, cached.as_ref()) {
                Ok(body) => body.filter(|body| !body.trim().is_empty()),
                Err(_) => {
                    self.heatmap.record(
                        generation,
                        &chapter.id,
                        HeatmapCellState::Failed,
                        Counter::Failed,
                    );
                    continue;
                }
            };
            let Some(body) = body else {
                let cell = match scores.latest(&scope) {
                    Ok(Some(score)) => HeatmapCellState::Rated(score),
                    Ok(None) => HeatmapCellState::Missing,
                    Err(_) => {
                        self.heatmap.record(
                            generation,
                            &chapter.id,
                            HeatmapCellState::Failed,
                            Counter::Failed,
                        );
                        continue;
                    }
                };
                self.heatmap
                    .record(generation, &chapter.id, cell, Counter::Skipped);
                continue;
            };
            let key = ScoreKey::new(scope, &body);
            match scores.lookup(&key) {
                Ok(Some(score)) => {
                    self.heatmap.record(
                        generation,
                        &chapter.id,
                        HeatmapCellState::Rated(score),
                        Counter::Skipped,
                    );
                    continue;
                }
                Err(_) => {
                    self.heatmap.record(
                        generation,
                        &chapter.id,
                        HeatmapCellState::Failed,
                        Counter::Failed,
                    );
                    continue;
                }
                Ok(None) => {}
            }
            if !self.heatmap.current(generation, cancel) {
                break;
            }
            if !self.ai_config_matches(root, config) {
                self.heatmap.cancel(Some("AI 模型设置已变化"), None);
                break;
            }
            if !self.chapter_is_read(book_id, &chapter.id).unwrap_or(false) {
                self.heatmap.record(
                    generation,
                    &chapter.id,
                    HeatmapCellState::Pending,
                    Counter::Skipped,
                );
                continue;
            }
            let scored = AiClient::new(config).and_then(|client| client.score(&body));
            if !self.heatmap.current(generation, cancel) {
                break;
            }
            if !self.ai_config_matches(root, config) {
                self.heatmap.cancel(Some("AI 模型设置已变化"), None);
                break;
            }
            if !self.chapter_is_read(book_id, &chapter.id).unwrap_or(false) {
                self.heatmap.record(
                    generation,
                    &chapter.id,
                    HeatmapCellState::Pending,
                    Counter::Skipped,
                );
                continue;
            }
            match scored {
                Ok(score) if scores.store(&key, score).is_ok() => self.heatmap.record(
                    generation,
                    &chapter.id,
                    HeatmapCellState::Rated(score),
                    Counter::Completed,
                ),
                Err(AiError::TooLong) => self.heatmap.record(
                    generation,
                    &chapter.id,
                    HeatmapCellState::TooLong,
                    Counter::Failed,
                ),
                _ => self.heatmap.record(
                    generation,
                    &chapter.id,
                    HeatmapCellState::Failed,
                    Counter::Failed,
                ),
            }
        }
    }

    pub(crate) fn ai_config_matches(&self, root: &Path, expected: &AiConfig) -> bool {
        read_config(root).is_ok_and(|config| config == *expected)
    }

    pub fn heatmap_cancel(&self) -> Result<HeatmapSnapshot, String> {
        self.heatmap
            .cancel(Some("已取消；已发送的请求无法撤回"), None);
        let book_id = self
            .heatmap
            .progress
            .lock()
            .map_err(|_| "无法访问热力图状态")?
            .book_id
            .clone();
        if let Some(book_id) = book_id {
            self.heatmap_state(&book_id, None)
        } else {
            Err("当前没有章节热力图".into())
        }
    }

    pub fn heatmap_shutdown(&self) {
        self.heatmap.cancel(None, None);
        self.cancel_all_summaries();
    }

    pub fn cancel_heatmap_for_book(&self, book_id: &str) {
        self.heatmap.cancel(None, Some(book_id));
    }

    pub fn cancel_all_heatmaps(&self) {
        self.heatmap.cancel(None, None);
    }
}

fn make_scope(profile: &ModelProfile, book_id: &str, item_id: String) -> ScoreScope {
    ScoreScope {
        book_id: book_id.into(),
        item_id,
        base_url: profile.base_url().into(),
        model: profile.model().into(),
        rubric_version: RUBRIC_VERSION,
    }
}

#[tauri::command]
pub async fn ai_settings_get(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<AiSettingsPayload, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.ai_settings_get())
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn ai_settings_save(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    config: AiConfigInput,
) -> Result<AiSettingsPayload, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.ai_settings_save(config.into()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn ai_settings_probe(config: AiConfigInput) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || PreviewLibrary::ai_settings_probe(config.into()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn set_chapter_read(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
    chapter_id: String,
    read: bool,
) -> Result<bool, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.set_chapter_read(&book_id, &chapter_id, read)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn heatmap_state(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
    origin: Option<String>,
) -> Result<HeatmapSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.heatmap_state(&book_id, origin.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn heatmap_start(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
    origin: Option<String>,
) -> Result<HeatmapSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.heatmap_start(&book_id, origin.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn heatmap_cancel(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<HeatmapSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.heatmap_cancel())
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn heatmap_shutdown(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.heatmap_shutdown();
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use crate::local_reader::PreviewLibrary;
    use hongguo_reader_demo::ai_model::AiConfig;
    use serde_json::{Value, json};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    };

    fn fixture() -> (tempfile::TempDir, String) {
        use hongguo_reader_demo::local_books::{ImportInput, commit_book, prepare_book};
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("sample.txt");
        std::fs::write(&source, "第一章 起点\n\n正文内容。\n").unwrap();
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
        let path = directory.path().join("library.json");
        let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["future_extension"] = json!({"must":"survive"});
        std::fs::write(path, serde_json::to_vec(&raw).unwrap()).unwrap();
        (directory, id)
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

    fn wait_for_heatmap_to_finish(preview: &PreviewLibrary) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while preview.heatmap.active.lock().unwrap().is_some() {
            assert!(Instant::now() < deadline, "heatmap worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn ai_settings_are_private_and_chapter_read_state_preserves_unknown_library_fields() {
        let (directory, book_id) = fixture();
        let preview = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let settings = AiConfig {
            base_url: "http://localhost:11434/v1".into(),
            model: "local".into(),
            api_key: "test-secret".into(),
        };
        assert!(
            preview
                .ai_settings_save(settings.clone())
                .unwrap()
                .configured
        );
        assert!(
            preview
                .set_chapter_read(&book_id, "local-chapter:0", true)
                .unwrap()
        );
        assert!(
            preview
                .set_chapter_read(&book_id, "local-chapter:0", false)
                .unwrap()
        );

        let saved: Value =
            serde_json::from_slice(&std::fs::read(directory.path().join("library.json")).unwrap())
                .unwrap();
        assert_eq!(saved["future_extension"], json!({"must":"survive"}));
        assert!(saved.get("read_chapters").is_none());
        assert!(saved.to_string().find("test-secret").is_none());

        let private: Value = serde_json::from_slice(
            &std::fs::read(directory.path().join("ai-settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(private["api_key"], "test-secret");

        let backup = directory.path().join("export.json");
        preview
            .store
            .as_ref()
            .unwrap()
            .export_backup(&backup)
            .unwrap();
        let backup: Value = serde_json::from_slice(&std::fs::read(backup).unwrap()).unwrap();
        assert!(backup.to_string().find("test-secret").is_none());
    }

    #[test]
    fn cancelled_heatmap_discards_late_score_without_caching_it() {
        use hongguo_reader_demo::chapter_heatmap::{ScoreCache, ScoreKey, ScoreScope};
        let (directory, book_id) = fixture();
        let preview = Arc::new(PreviewLibrary::open(Some(directory.path()), &[]).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (received_tx, received_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let body = read_request(stream.try_clone().unwrap());
            received_tx.send(body).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let response = r#"{"choices":[{"message":{"content":"{\"score\":5}"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response.len(),
                response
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
            .set_chapter_read(&book_id, "local-chapter:0", true)
            .unwrap();
        preview.heatmap_start(&book_id, Some("local")).unwrap();
        let request = received_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(request["messages"][1]["content"], "正文内容。");

        let cancelled = preview.heatmap_cancel().unwrap();
        assert_eq!(
            cancelled.notice.as_deref(),
            Some("已取消；已发送的请求无法撤回")
        );
        release_tx.send(()).unwrap();
        server.join().unwrap();
        wait_for_heatmap_to_finish(&preview);

        let scores = ScoreCache::open(&directory.path().join("ai-chapter-scores.sqlite")).unwrap();
        let key = ScoreKey::new(
            ScoreScope {
                book_id,
                item_id: "local-chapter:0".into(),
                base_url: format!("http://{address}/v1"),
                model: "test-model".into(),
                rubric_version: 1,
            },
            "正文内容。",
        );
        assert_eq!(scores.lookup(&key).unwrap(), None);
        let snapshot = preview
            .heatmap_state(&key.scope.book_id, Some("local"))
            .unwrap();
        assert_eq!(snapshot.chapters[0].status, "pending");
        assert_eq!(snapshot.completed, 0);
    }

    #[test]
    fn revoking_read_cancels_in_flight_score_before_it_can_be_cached() {
        use hongguo_reader_demo::chapter_heatmap::{ScoreCache, ScoreKey, ScoreScope};
        let (directory, book_id) = fixture();
        let preview = Arc::new(PreviewLibrary::open(Some(directory.path()), &[]).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (received_tx, received_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let body = read_request(stream.try_clone().unwrap());
            received_tx.send(body).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let response = r#"{"choices":[{"message":{"content":"{\"score\":5}"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response.len(),
                response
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
            .set_chapter_read(&book_id, "local-chapter:0", true)
            .unwrap();
        preview.heatmap_start(&book_id, Some("local")).unwrap();
        received_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        assert!(
            preview
                .set_chapter_read(&book_id, "local-chapter:0", false)
                .unwrap()
        );
        let snapshot = preview.heatmap_state(&book_id, Some("local")).unwrap();
        assert!(
            !snapshot.running,
            "revoking read must invalidate the active generation immediately"
        );
        release_tx.send(()).unwrap();
        server.join().unwrap();
        wait_for_heatmap_to_finish(&preview);

        let scores = ScoreCache::open(&directory.path().join("ai-chapter-scores.sqlite")).unwrap();
        let key = ScoreKey::new(
            ScoreScope {
                book_id,
                item_id: "local-chapter:0".into(),
                base_url: format!("http://{address}/v1"),
                model: "test-model".into(),
                rubric_version: 1,
            },
            "正文内容。",
        );
        assert_eq!(scores.lookup(&key).unwrap(), None);
        assert!(
            !preview
                .heatmap_state(&key.scope.book_id, Some("local"))
                .unwrap()
                .chapters[0]
                .is_read
        );
    }
}

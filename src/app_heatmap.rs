use super::{ReaderApp, Screen};
use crate::{
    ai_model::{AiClient, AiConfig, AiError, ModelProfile, RUBRIC_VERSION},
    chapter_heatmap::{CachedBodies, ScoreCache, ScoreKey, ScoreScope},
    library::data_root,
    local_books::ParsedBook,
};
use eframe::egui;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Pending,
    Missing,
    Rated(u8),
    Failed,
    TooLong,
}

impl Cell {
    fn label(self) -> String {
        match self {
            Self::Pending => "待分析".into(),
            Self::Missing => "缺正文".into(),
            Self::Rated(score) => format!("张力 {score}/5"),
            Self::Failed => "分析失败".into(),
            Self::TooLong => "正文过长，未分析".into(),
        }
    }
}

#[derive(Clone)]
struct ChapterSource {
    root: PathBuf,
    book_id: String,
    local: Option<Arc<ParsedBook>>,
}

impl ChapterSource {
    fn cache(&self) -> Result<ScoreCache, ()> {
        std::fs::create_dir_all(&self.root).map_err(|_| ())?;
        ScoreCache::open(&self.root.join("ai-chapter-scores.sqlite")).map_err(|_| ())
    }

    fn inspect(
        &self,
        cache: &ScoreCache,
        cached: Option<&CachedBodies>,
        scope: ScoreScope,
    ) -> Result<Prepared, ()> {
        let body = if let Some(book) = &self.local {
            book.chapters
                .iter()
                .find(|chapter| chapter.item_id == scope.item_id)
                .map(|chapter| chapter.text.clone())
        } else if let Some(cached) = cached {
            cached.body(&self.book_id, &scope.item_id).map_err(|_| ())?
        } else {
            None
        };
        let Some(body) = body.filter(|body| !body.trim().is_empty()) else {
            let score = cache.latest(&scope).map_err(|_| ())?;
            return Ok(Prepared::Settled(score.map_or(Cell::Missing, Cell::Rated)));
        };
        let key = ScoreKey::new(scope, &body);
        if let Some(score) = cache.lookup(&key).map_err(|_| ())? {
            return Ok(Prepared::Settled(Cell::Rated(score)));
        }
        Ok(Prepared::Send(key, body))
    }

    fn cached(&self) -> Result<Option<CachedBodies>, ()> {
        if self.local.is_some() {
            return Ok(None);
        }
        CachedBodies::open(&self.root.join("reader-cache.sqlite")).map_err(|_| ())
    }
}

fn scope(profile: &ModelProfile, book: &str, item: String) -> ScoreScope {
    ScoreScope {
        book_id: book.into(),
        item_id: item,
        base_url: profile.base_url().into(),
        model: profile.model().into(),
        rubric_version: RUBRIC_VERSION,
    }
}

enum Prepared {
    Settled(Cell),
    Send(ScoreKey, String),
}
enum WorkResult {
    Prepared(String, Result<Prepared, ()>),
    Scored(ScoreKey, Result<u8, AiError>),
}

struct Batch {
    source: ChapterSource,
    config: AiConfig,
    profile: ModelProfile,
    remaining: VecDeque<String>,
}

#[derive(Default)]
pub(super) struct Heatmap {
    pub(super) open: bool,
    book_id: Option<String>,
    batch: Option<Batch>,
    work: Option<mpsc::Receiver<WorkResult>>,
    preview: Option<mpsc::Receiver<HashMap<String, Cell>>>,
    checked: Option<Instant>,
    cells: HashMap<String, Cell>,
    // Kept independently of the batch so cancel cannot overlap an issued HTTP request.
    in_flight: Option<mpsc::Receiver<WorkResult>>,
    sending: Option<Arc<AtomicBool>>,
    discarded: bool,
    completed: usize,
    skipped: usize,
    failed: usize,
    notice: Option<String>,
}

impl Heatmap {
    pub(super) fn invalidate_preview(&mut self) {
        self.checked = None;
        self.preview = None;
    }

    fn cancel(&mut self) {
        if let Some(sending) = &self.sending {
            sending.store(false, Ordering::Release);
        }
        self.batch = None;
        self.work = None;
        self.discarded = self.in_flight.is_some();
        self.invalidate_preview();
    }
}

fn background<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<mpsc::Receiver<T>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("chapter-heatmap".into())
        .spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        })
        .ok()?;
    Some(rx)
}

fn take_result<T>(rx: &mut Option<mpsc::Receiver<T>>) -> Option<Option<T>> {
    match rx.as_ref()?.try_recv() {
        Err(mpsc::TryRecvError::Empty) => None,
        result => {
            *rx = None;
            Some(result.ok())
        }
    }
}

impl ReaderApp {
    pub(super) fn reset_heatmap(&mut self) {
        self.heatmap.cancel();
        self.heatmap.cells.clear();
        self.heatmap.completed = 0;
        self.heatmap.skipped = 0;
        self.heatmap.failed = 0;
        self.heatmap.notice = None;
    }

    fn heatmap_source(&self) -> Option<ChapterSource> {
        Some(ChapterSource {
            root: data_root()?,
            book_id: self.book.as_ref()?.book_id.clone(),
            local: self.local_book.clone(),
        })
    }

    fn heatmap_candidates(&self, book: &str) -> VecDeque<String> {
        self.chapters
            .iter()
            .filter(|chapter| self.library.chapter_is_read(book, &chapter.item_id))
            .map(|chapter| chapter.item_id.clone())
            .collect()
    }

    fn sync_heatmap_book(&mut self) {
        let book_id = self.book.as_ref().map(|book| &book.book_id);
        if self.heatmap.book_id.as_ref() != book_id
            || self.screen != Screen::Reader && (self.heatmap.open || self.heatmap.batch.is_some())
        {
            self.reset_heatmap();
            self.heatmap.book_id = self.book.as_ref().map(|book| book.book_id.clone());
            self.heatmap.open = false;
        }
    }

    fn start_heatmap(&mut self) {
        if self.heatmap.batch.is_some() || self.heatmap.in_flight.is_some() {
            return;
        }
        let Some(source) = self.heatmap_source() else {
            self.heatmap.notice = Some("无法定位本机数据目录".into());
            return;
        };
        self.start_heatmap_at(source);
    }

    fn start_heatmap_at(&mut self, source: ChapterSource) {
        let config = self.ai_settings.config.clone();
        let Ok(profile) = config.validate() else {
            return;
        };
        let remaining = self.heatmap_candidates(&source.book_id);
        self.reset_heatmap();
        self.heatmap.batch = Some(Batch {
            source,
            config,
            profile,
            remaining,
        });
    }

    fn record_heatmap(&mut self, item: String, cell: Cell, count: &mut impl FnMut(&mut Heatmap)) {
        self.heatmap.cells.insert(item, cell);
        count(&mut self.heatmap);
    }

    fn heatmap_cell(&self, item: &str) -> Option<Cell> {
        let book = self.book.as_ref()?;
        self.library.chapter_is_read(&book.book_id, item).then(|| {
            self.heatmap
                .cells
                .get(item)
                .copied()
                .unwrap_or(Cell::Pending)
        })
    }

    fn jump_to_heatmap_chapter(&mut self, item: &str) {
        if matches!(self.heatmap_cell(item), Some(Cell::Rated(_))) {
            if let Some(index) = self
                .chapters
                .iter()
                .position(|chapter| chapter.item_id == item)
            {
                self.select_chapter(index);
            }
        }
    }

    fn poll_heatmap(&mut self, ctx: &egui::Context) {
        if let Some(result) = take_result(&mut self.heatmap.in_flight) {
            self.heatmap.sending = None;
            if !self.heatmap.discarded {
                if let Some(WorkResult::Scored(key, score)) = result {
                    if self
                        .library
                        .chapter_is_read(&key.scope.book_id, &key.scope.item_id)
                    {
                        let cell = match score {
                            Ok(score)
                                if self
                                    .heatmap
                                    .batch
                                    .as_ref()
                                    .and_then(|batch| batch.source.cache().ok())
                                    .is_some_and(|cache| cache.store(&key, score).is_ok()) =>
                            {
                                Cell::Rated(score)
                            }
                            Err(AiError::TooLong) => Cell::TooLong,
                            _ => Cell::Failed,
                        };
                        self.record_heatmap(key.scope.item_id, cell, &mut |state| {
                            if matches!(cell, Cell::Rated(_)) {
                                state.completed += 1;
                            } else {
                                state.failed += 1;
                            }
                        });
                    } else {
                        self.heatmap.skipped += 1;
                    }
                } else {
                    self.heatmap.failed += 1;
                }
            }
            self.heatmap.discarded = false;
        }
        if let Some(result) = take_result(&mut self.heatmap.work) {
            if let Some(WorkResult::Prepared(item, prepared)) = result {
                if let Some(batch) = &self.heatmap.batch {
                    if !self.library.chapter_is_read(&batch.source.book_id, &item) {
                        self.heatmap.skipped += 1;
                    } else {
                        match prepared {
                            Ok(Prepared::Send(key, body)) => {
                                let config = batch.config.clone();
                                let sending = Arc::new(AtomicBool::new(true));
                                self.heatmap.sending = Some(sending.clone());
                                self.heatmap.in_flight = background(ctx, move || {
                                    let result = AiClient::new(&config).and_then(|client| {
                                        if !sending.load(Ordering::Acquire) {
                                            return Err(AiError::Transport);
                                        }
                                        client.score(&body)
                                    });
                                    WorkResult::Scored(key, result)
                                });
                                if self.heatmap.in_flight.is_none() {
                                    self.record_heatmap(item, Cell::Failed, &mut |state| {
                                        state.failed += 1
                                    });
                                }
                            }
                            Ok(Prepared::Settled(cell)) => {
                                self.record_heatmap(item, cell, &mut |state| state.skipped += 1)
                            }
                            Err(()) => self
                                .record_heatmap(item, Cell::Failed, &mut |state| state.failed += 1),
                        }
                    }
                }
            } else {
                self.heatmap.failed += 1;
            }
        }
        if self.heatmap.work.is_some() || self.heatmap.in_flight.is_some() {
            return;
        }
        if let Some(batch) = &mut self.heatmap.batch {
            while let Some(item) = batch.remaining.pop_front() {
                if !self.library.chapter_is_read(&batch.source.book_id, &item) {
                    self.heatmap.skipped += 1;
                    continue;
                }
                let source = batch.source.clone();
                let scope = scope(&batch.profile, &source.book_id, item.clone());
                self.heatmap.work = background(ctx, move || {
                    let result = source.cache().and_then(|cache| {
                        let cached = source.cached()?;
                        source.inspect(&cache, cached.as_ref(), scope)
                    });
                    WorkResult::Prepared(item, result)
                });
                if self.heatmap.work.is_none() {
                    self.heatmap.failed += 1;
                }
                ctx.request_repaint();
                return;
            }
            self.heatmap.batch = None;
            self.heatmap.notice = Some("分析结束".into());
            self.heatmap.checked = Some(Instant::now());
        }
    }

    fn poll_heatmap_preview(&mut self, ctx: &egui::Context) {
        if self.heatmap.batch.is_some() {
            return;
        }
        if let Some(Some(cells)) = take_result(&mut self.heatmap.preview) {
            // A local refresh must not erase a visible per-chapter error from the last run.
            self.heatmap.cells.retain(|id, cell| {
                cells.contains_key(id) && matches!(cell, Cell::Failed | Cell::TooLong)
            });
            for (id, cell) in cells {
                if cell != Cell::Pending || !self.heatmap.cells.contains_key(&id) {
                    self.heatmap.cells.insert(id, cell);
                }
            }
            ctx.request_repaint();
        }
        let refresh_interval = Duration::from_secs(8);
        ctx.request_repaint_after(refresh_interval);
        if self.heatmap.preview.is_some()
            || self
                .heatmap
                .checked
                .is_some_and(|at| at.elapsed() < refresh_interval)
        {
            return;
        }
        let Some(source) = self.heatmap_source() else {
            return;
        };
        let Ok(profile) = self.ai_settings.config.validate() else {
            return;
        };
        let candidates = self.heatmap_candidates(&source.book_id);
        self.heatmap.checked = Some(Instant::now());
        self.heatmap.preview = background(ctx, move || {
            let cache = source.cache();
            let cached = source.cached();
            candidates
                .into_iter()
                .map(|id| {
                    let scope = scope(&profile, &source.book_id, id.clone());
                    let cell = match (&cache, &cached) {
                        (Ok(cache), Ok(cached)) => {
                            match source.inspect(cache, cached.as_ref(), scope) {
                                Ok(Prepared::Settled(cell)) => cell,
                                Ok(Prepared::Send(..)) => Cell::Pending,
                                Err(()) => Cell::Failed,
                            }
                        }
                        _ => Cell::Failed,
                    };
                    (id, cell)
                })
                .collect()
        });
    }

    pub(super) fn draw_heatmap(&mut self, ctx: &egui::Context) {
        self.sync_heatmap_book();
        if self.heatmap.open {
            self.poll_heatmap_preview(ctx);
            let mut open = true;
            let mut jump = None;
            let profile = self.ai_settings.config.validate();
            egui::Window::new("章节热力图")
                .open(&mut open)
                .default_width(430.0)
                .show(ctx, |ui| {
                    if let Ok(profile) = &profile {
                        ui.label(format!("发送到：{}", profile.endpoint()));
                    } else if ui.button("设置 AI 模型").clicked() {
                        self.open_ai_settings();
                    }
                    ui.weak("只分析已读且本机有正文的章节。颜色表示剧情张力，1 低 · 5 高。");
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                profile.is_ok()
                                    && self.heatmap.batch.is_none()
                                    && self.heatmap.in_flight.is_none(),
                                egui::Button::new("分析已读章节"),
                            )
                            .clicked()
                        {
                            self.start_heatmap();
                        }
                        if self.heatmap.batch.is_some() && ui.button("取消").clicked() {
                            self.heatmap.cancel();
                            self.heatmap.notice = Some("已取消；已发送的请求无法撤回".into());
                        }
                    });
                    ui.label(format!(
                        "完成 {} · 跳过 {} · 失败 {}",
                        self.heatmap.completed, self.heatmap.skipped, self.heatmap.failed
                    ));
                    if self.heatmap.batch.is_some() {
                        ui.spinner();
                    }
                    if let Some(notice) = &self.heatmap.notice {
                        ui.label(notice);
                    }
                    let row_height = ui.spacing().interact_size.y;
                    egui::ScrollArea::vertical().max_height(380.0).show_rows(
                        ui,
                        row_height,
                        self.chapters.len(),
                        |ui, rows| {
                            for index in rows {
                                let chapter = &self.chapters[index];
                                let cell = self.heatmap_cell(&chapter.item_id);
                                ui.horizontal(|ui| {
                                    if let Some(Cell::Rated(score)) = cell {
                                        let color =
                                            [0x297363, 0x426e30, 0x816a20, 0xa54222, 0x942a43]
                                                [usize::from(score - 1)];
                                        let color = egui::Color32::from_rgb(
                                            (color >> 16) as u8,
                                            (color >> 8) as u8,
                                            color as u8,
                                        );
                                        let text = egui::RichText::new(Cell::Rated(score).label())
                                            .color(egui::Color32::WHITE);
                                        if ui.add(egui::Button::new(text).fill(color)).clicked() {
                                            jump = Some(chapter.item_id.clone());
                                        }
                                    } else {
                                        ui.weak(cell.map_or_else(|| "未读".into(), Cell::label));
                                    }
                                    ui.add(
                                        egui::Label::new(format!(
                                            "{}. {}",
                                            index + 1,
                                            chapter.title
                                        ))
                                        .truncate(),
                                    );
                                });
                            }
                        },
                    );
                });
            self.heatmap.open = open;
            if let Some(item) = jump {
                self.jump_to_heatmap_chapter(&item);
            }
        }
        self.poll_heatmap(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Book, ChapterItem},
        reader_cache::ReaderCache,
        worker::{WorkerCommand, WorkerEvent, WorkerHandle, WorkerRequest},
    };
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };

    fn finish(app: &mut ReaderApp, ctx: &egui::Context) {
        let deadline = Instant::now() + Duration::from_secs(250);
        while app.heatmap.batch.is_some() || app.heatmap.in_flight.is_some() {
            assert!(Instant::now() < deadline, "heatmap timed out");
            app.poll_heatmap(ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn fixture() -> (
        ReaderApp,
        mpsc::Receiver<WorkerRequest>,
        mpsc::SyncSender<crate::worker::WorkerResult>,
    ) {
        let (tx, requests) = mpsc::sync_channel(8);
        let (results, rx) = mpsc::sync_channel(8);
        (
            ReaderApp::new(WorkerHandle::from_channels(tx, rx)),
            requests,
            results,
        )
    }

    fn request(stream: &std::net::TcpStream) -> (String, serde_json::Value) {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut headers = String::new();
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            headers.push_str(&line);
        }
        let length: usize = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().unwrap())
            })
            .unwrap();
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        (headers, serde_json::from_slice(&body).unwrap())
    }

    #[test]
    fn heatmap_analyzes_only_read_local_bodies_and_reuses_scores() {
        let ctx = egui::Context::default();
        let (mut app, requests, _results) = fixture();
        let root = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        app.ai_settings.config = AiConfig {
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            model: "test-model".into(),
            api_key: "fixture-key".into(),
        };
        let seen = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut seen = Vec::new();
            while seen.len() < 3 && Instant::now() < deadline {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let (headers, body) = request(&stream);
                assert!(headers.starts_with("POST /v1/chat/completions HTTP/1.1"));
                assert!(
                    headers
                        .to_ascii_lowercase()
                        .contains("authorization: bearer fixture-key")
                );
                assert_eq!(body["model"], "test-model");
                let content = body["messages"][1]["content"].as_str().unwrap().to_owned();
                let score = if content == "无效响应" { 6 } else { 4 };
                seen.push(content);
                let response = serde_json::json!({"choices":[{"message":{"content":format!("{{\"score\":{score}}}")}}]}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .unwrap();
            }
            seen
        });
        AiClient::new(&app.ai_settings.config)
            .unwrap()
            .probe()
            .unwrap();
        app.book = Some(Book {
            book_id: "book".into(),
            title: "Title".into(),
            author: "Author".into(),
        });
        app.replace_chapters(
            ["1", "2", "3", "4"]
                .into_iter()
                .enumerate()
                .map(|(index, id)| ChapterItem {
                    item_id: id.into(),
                    title: "Same title".into(),
                    chapter_index: index as u32,
                })
                .collect(),
        );
        for id in ["1", "3", "4"] {
            app.library.set_chapter_read("book", id, true);
        }
        let mut cache = ReaderCache::open(&root.path().join("reader-cache.sqlite")).unwrap();
        cache.put_chapter("book", "1", "无效响应");
        cache.put_chapter("book", "2", "未读正文");
        cache.put_chapter("book", "3", "阅读缓存正文");
        cache.save_offline_body("book", "3", "离线正文").unwrap();
        let source = ChapterSource {
            root: root.path().into(),
            book_id: "book".into(),
            local: None,
        };
        app.start_heatmap_at(source.clone());
        finish(&mut app, &ctx);
        assert_eq!(
            (
                app.heatmap.completed,
                app.heatmap.skipped,
                app.heatmap.failed
            ),
            (1, 1, 1)
        );
        assert!(app.heatmap.cells.get("2").is_none());
        assert!(app.heatmap.cells.get("4") == Some(&Cell::Missing));
        assert_eq!(
            seen.join().unwrap(),
            ["天已亮。窗边有一杯温水。", "无效响应", "离线正文"]
        );
        app.library.set_chapter_read("book", "1", false);
        app.start_heatmap_at(source);
        finish(&mut app, &ctx);
        assert_eq!(
            (
                app.heatmap.completed,
                app.heatmap.skipped,
                app.heatmap.failed
            ),
            (0, 2, 0)
        );
        assert!(app.heatmap.cells.get("3") == Some(&Cell::Rated(4)));
        app.jump_to_heatmap_chapter("3");
        assert_eq!(app.selected_index, Some(2));
        assert!(
            matches!(requests.try_recv().unwrap().command, WorkerCommand::LoadChapter { item_id, .. } if item_id == "3")
        );
        app.set_current_chapter_read(false);
        assert!(app.heatmap_cell("3").is_none());
    }

    #[test]
    fn heatmap_keeps_evicted_scores_but_checks_restored_content() {
        let root = tempfile::tempdir().unwrap();
        let source = ChapterSource {
            root: root.path().into(),
            book_id: "book".into(),
            local: None,
        };
        let scope = ScoreScope {
            book_id: source.book_id.clone(),
            item_id: "chapter".into(),
            base_url: "http://localhost:11434/v1".into(),
            model: "model-a".into(),
            rubric_version: RUBRIC_VERSION,
        };
        let scores = source.cache().unwrap();
        scores
            .store(&ScoreKey::new(scope.clone(), "旧正文"), 4)
            .unwrap();
        assert!(matches!(
            source.inspect(&scores, None, scope.clone()).unwrap(),
            Prepared::Settled(Cell::Rated(4))
        ));

        let mut bodies = ReaderCache::open(&root.path().join("reader-cache.sqlite")).unwrap();
        bodies.put_chapter("book", "chapter", "新正文");
        let cached = source.cached().unwrap().unwrap();
        assert!(matches!(
            source.inspect(&scores, Some(&cached), scope.clone()).unwrap(),
            Prepared::Send(_, body) if body == "新正文"
        ));

        let changed_profiles = [
            ScoreScope {
                model: "model-b".into(),
                ..scope.clone()
            },
            ScoreScope {
                base_url: "http://localhost:9000/v1".into(),
                ..scope.clone()
            },
            ScoreScope {
                rubric_version: RUBRIC_VERSION + 1,
                ..scope
            },
        ];
        for changed in changed_profiles {
            assert!(matches!(
                source.inspect(&scores, None, changed).unwrap(),
                Prepared::Settled(Cell::Missing)
            ));
        }
    }

    #[test]
    fn heatmap_cancellation_discards_late_scores_and_revoked_chapters() {
        let ctx = egui::Context::default();
        let (mut app, _, _) = fixture();
        let root = tempfile::tempdir().unwrap();
        let source = ChapterSource {
            root: root.path().into(),
            book_id: "book".into(),
            local: None,
        };
        app.ai_settings.config = AiConfig {
            base_url: "http://127.0.0.1:1/v1".into(),
            model: "test-model".into(),
            api_key: String::new(),
        };
        let profile = app.ai_settings.config.validate().unwrap();
        let key = || ScoreKey {
            scope: scope(&profile, "book", "chapter".into()),
            body_sha256: [0; 32],
        };
        app.library.set_chapter_read("book", "chapter", true);
        app.start_heatmap_at(source.clone());
        let (tx, rx) = mpsc::channel();
        app.heatmap.work = Some(rx);
        tx.send(WorkResult::Prepared(
            "chapter".into(),
            Ok(Prepared::Send(key(), "未发送的正文".into())),
        ))
        .unwrap();
        app.library.set_chapter_read("book", "chapter", false);
        app.poll_heatmap(&ctx);
        assert_eq!(app.heatmap.skipped, 1);
        assert!(app.heatmap.in_flight.is_none());

        app.library.set_chapter_read("book", "chapter", true);
        app.start_heatmap_at(source.clone());
        let (tx, rx) = mpsc::channel();
        app.heatmap.in_flight = Some(rx);
        let sending = Arc::new(AtomicBool::new(true));
        app.heatmap.sending = Some(sending.clone());
        app.reset_heatmap();
        assert!(!sending.load(Ordering::Acquire));
        tx.send(WorkResult::Scored(key(), Ok(5))).unwrap();
        app.poll_heatmap(&ctx);
        assert_eq!(app.heatmap.completed, 0);
        assert!(app.heatmap.cells.is_empty());
        assert_eq!(source.cache().unwrap().lookup(&key()).unwrap(), None);
    }

    #[test]
    #[ignore = "requires provisioned Hongguo runtime and a real OpenAI-compatible endpoint"]
    fn heatmap_live_hongguo_named_novel() {
        let ctx = egui::Context::default();
        let root = tempfile::tempdir().unwrap();
        let worker =
            WorkerHandle::start_with_cache(ctx.clone(), root.path().join("reader-cache.sqlite"));
        let call = |generation, command| {
            worker
                .enqueue(WorkerRequest {
                    generation,
                    command,
                    retry_target: None,
                })
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(120);
            loop {
                assert!(Instant::now() < deadline, "Hongguo request timed out");
                match worker.try_recv() {
                    Ok(result) => match result.event {
                        WorkerEvent::Progress { .. } => {}
                        WorkerEvent::Failed { stage, message } => {
                            panic!("{}: {message}", stage.label())
                        }
                        event => break event,
                    },
                    Err(mpsc::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(15)),
                    Err(_) => panic!("Hongguo worker disconnected"),
                }
            }
        };
        let title = "开局酒色昏君，反手玩弄九恶妃";
        let alternate = "九恶妃每日一问，陛下驾崩了吗";
        let mut selected = None;
        for (index, query) in [title, alternate].into_iter().enumerate() {
            let WorkerEvent::SearchLoaded { page, .. } = call(
                index as u64 + 1,
                WorkerCommand::Search {
                    query: query.into(),
                },
            ) else {
                panic!("expected red-fruit search results")
            };
            selected = page.books.into_iter().map(|entry| entry.book).find(|book| {
                book.author == "溪九皇"
                    && (book.title.contains(title) || book.title.contains(alternate))
            });
            if selected.is_some() {
                break;
            }
        }
        let book = selected.expect("specified book not found in Hongguo by title and author");
        let book_id = book.book_id.clone();
        let WorkerEvent::BookLoaded { chapters, .. } = call(
            3,
            WorkerCommand::LoadBook {
                book_id: book_id.clone(),
            },
        ) else {
            panic!("expected red-fruit catalog")
        };
        assert!(chapters.len() >= 5);
        assert!(chapters[0].title.contains("夜弦月"));
        assert!(chapters[3].title.contains("云宫掠天术"));
        eprintln!(
            "Hongguo: {} by {}, catalog count {}",
            book.title,
            book.author,
            chapters.len()
        );
        for (generation, index) in [1, 2, 3].into_iter().enumerate() {
            let item_id = chapters[index].item_id.clone();
            let WorkerEvent::ChapterLoaded { plaintext, .. } = call(
                generation as u64 + 4,
                WorkerCommand::LoadChapter {
                    book_id: book_id.clone(),
                    item_id,
                },
            ) else {
                panic!("expected red-fruit chapter")
            };
            assert!(!plaintext.trim().is_empty());
            eprintln!(
                "Hongguo chapter {} loaded ({} bytes)",
                index + 1,
                plaintext.len()
            );
        }
        drop(worker);
        let (mut app, _requests, _results) = fixture();
        app.ai_settings.config = AiConfig {
            base_url: std::env::var("QIDU_LIVE_AI_BASE").expect("set QIDU_LIVE_AI_BASE"),
            model: std::env::var("QIDU_LIVE_AI_MODEL").expect("set QIDU_LIVE_AI_MODEL"),
            api_key: std::env::var("QIDU_LIVE_AI_KEY").unwrap_or_default(),
        };
        AiClient::new(&app.ai_settings.config)
            .unwrap()
            .probe()
            .expect("model connection test failed");
        let rated_ids: Vec<_> = [1, 3]
            .into_iter()
            .map(|index| chapters[index].item_id.clone())
            .collect();
        let unread_id = chapters[2].item_id.clone();
        let missing_id = chapters.last().unwrap().item_id.clone();
        for id in rated_ids.iter().chain(std::iter::once(&missing_id)) {
            app.library.set_chapter_read(&book_id, id, true);
        }
        app.book = Some(book);
        app.replace_chapters(chapters);
        let source = ChapterSource {
            root: root.path().into(),
            book_id,
            local: None,
        };
        app.start_heatmap_at(source.clone());
        finish(&mut app, &ctx);
        assert_eq!(
            (
                app.heatmap.completed,
                app.heatmap.skipped,
                app.heatmap.failed
            ),
            (2, 1, 0)
        );
        assert!(!app.heatmap.cells.contains_key(&unread_id));
        assert!(app.heatmap.cells.get(&missing_id) == Some(&Cell::Missing));
        for (index, id) in [2, 4].into_iter().zip(&rated_ids) {
            let Some(Cell::Rated(score)) = app.heatmap.cells.get(id) else {
                panic!("chapter {index} not rated")
            };
            eprintln!("Hongguo chapter {index}: {score}/5");
        }
        app.start_heatmap_at(source);
        finish(&mut app, &ctx);
        assert_eq!(
            (
                app.heatmap.completed,
                app.heatmap.skipped,
                app.heatmap.failed
            ),
            (0, 3, 0)
        );
    }
}

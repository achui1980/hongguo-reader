use super::{ReaderApp, Screen};
use crate::library::BookOrigin;
use crate::local_books::{ImportInput, ParsedBook, PreparedBook};
use crate::local_worker::{LocalAction, LocalOutcome, LocalRequest, LocalWorker};
use crate::model::{Book, ChapterItem};
use eframe::egui;
use std::{fs, io, sync::Arc};

#[derive(Default)]
pub(super) struct Imports {
    worker: Option<LocalWorker>,
    ticket: u64,
    opening: Option<(u64, Book)>,
    pending: Option<u64>,
    visible: bool,
    saving: bool,
    url: String,
    title: String,
    draft: Option<Arc<PreparedBook>>,
    message: Option<String>,
    source_visible: bool,
    source_name: String,
    source_url: String,
    source_ticket: Option<u64>,
    source_message: Option<String>,
}

impl ReaderApp {
    pub(super) fn poll_imports(&mut self, ctx: &egui::Context) {
        if self.imports.worker.is_none() {
            if let Some(root) = self.library.storage_root() {
                self.imports.worker = Some(LocalWorker::start(root, ctx.clone()));
            }
        }
        while let Some(result) = self.imports.worker.as_ref().and_then(|w| w.rx.try_recv().ok()) {
            if self.imports.opening.as_ref().is_some_and(|(ticket, _)| *ticket == result.ticket) {
                let (_, book) = self.imports.opening.take().unwrap();
                match result.outcome {
                    Ok(LocalOutcome::Opened(parsed)) => self.install_local_book(book, parsed),
                    Err(error) => {
                        self.open_book_import();
                        self.imports.message = Some(error.to_string());
                    }
                    _ => {}
                }
            } else if self.imports.source_ticket == Some(result.ticket) {
                self.imports.source_ticket = None;
                match result.outcome {
                    Ok(LocalOutcome::SourcePrepared(config)) => {
                        self.preview_source(&config.name);
                        self.imports.source_message = Some("配置已读取，确认名称后保存。".into());
                    }
                    Err(error) => self.imports.source_message = Some(error.to_string()),
                    _ => {}
                }
            } else if self.imports.pending == Some(result.ticket) {
                self.imports.pending = None;
                self.imports.saving = false;
                match result.outcome {
                    Ok(LocalOutcome::Prepared(draft)) => {
                        self.imports.title.clone_from(&draft.parsed.title);
                        self.imports.draft = Some(Arc::new(draft));
                    }
                    Ok(LocalOutcome::Committed(entry)) => {
                        let before = self.library.books.clone();
                        let id = entry.book.book_id.clone();
                        let title = self.library.books.iter().find(|saved| saved.book.book_id == id)
                            .map_or_else(|| entry.book.title.clone(), |saved| saved.book.title.clone());
                        self.library.register_local_with_words(
                            entry.book,
                            entry.format,
                            Some(entry.word_count.to_string()),
                        );
                        let error = if !self.library.books.iter().any(|saved| saved.book.book_id == id && saved.origin == (BookOrigin::Local { format: entry.format })) {
                            Some("无法登记本地书籍，请重试")
                        } else if self.library.save().is_err() {
                            Some("书架保存失败，请检查权限后重试")
                        } else {
                            None
                        };
                        if let Some(error) = error {
                            self.library.books = before;
                            let mut message = error.to_owned();
                            if let Some(path) = entry.new_original
                                && let Err(error) = fs::remove_file(path)
                                && error.kind() != io::ErrorKind::NotFound
                            {
                                message.push_str("；未能清理本次导入的文件");
                            }
                            self.imports.message = Some(message);
                        } else {
                            self.dirty = false;
                            self.return_to_store();
                            self.screen = Screen::Shelf;
                            self.shelf_query.clear();
                            self.shelf_favorites = false;
                            self.update_message = Some(format!("已导入《{title}》"));
                            self.open_saved_book(&id);
                            self.close_book_import();
                        }
                    }
                    Err(error) => self.imports.message = Some(error.to_string()),
                    _ => {}
                }
            }
        }
    }

    fn submit_import(&mut self, action: LocalAction) -> Result<u64, &'static str> {
        let worker = self.imports.worker.as_ref().ok_or("本地存储不可用")?;
        self.imports.ticket += 1;
        let ticket = self.imports.ticket;
        worker.tx.try_send(LocalRequest { ticket, action }).map_err(|_| "导入任务正忙，请重试")?;
        Ok(ticket)
    }

    pub(super) fn cancel_local_open(&mut self) {
        self.imports.opening = None;
    }

    pub(super) fn open_saved_book(&mut self, id: &str) {
        let Some(saved) = self.library.books.iter().find(|saved| saved.book.book_id == id).cloned() else { return; };
        let BookOrigin::Local { format } = saved.origin else {
            self.resume_book(id);
            return;
        };
        self.return_to_store();
        self.screen = Screen::Shelf;
        self.update_message = Some("正在打开本地书籍…".into());
        match self.submit_import(LocalAction::Open { id: id.into(), format }) {
            Ok(ticket) => self.imports.opening = Some((ticket, saved.book)),
            Err(message) => self.update_message = Some(message.into()),
        }
    }

    pub(super) fn install_local_book(&mut self, book: Book, parsed: ParsedBook) {
        self.source_screen = Screen::Shelf;
        self.update_message = None;
        self.listing = None;
        self.selected_index = None;
        self.catalog_query.clear();
        self.catalog_number.clear();
        self.catalog_focus = None;
        self.catalog_highlight = None;
        self.catalog_message = None;
        self.show_catalog = false;
        self.clear_text();
        self.replace_chapters(parsed.chapters.iter().enumerate().map(|(i, chapter)| ChapterItem {
            item_id: chapter.item_id.clone(), title: chapter.title.clone(), chapter_index: i as u32,
        }).collect());
        self.book = Some(book);
        self.local_book = Some(parsed);
        self.screen = Screen::Reader;
        self.continue_reading();
    }

    pub(super) fn open_book_import(&mut self) {
        self.imports.visible = true;
    }

    pub(super) fn open_source_import(&mut self) {
        self.imports.source_visible = true;
        self.preview_source("红果");
    }

    fn preview_source(&mut self, default: &str) {
        self.imports.source_name = self.library.custom_hongguo_name().unwrap_or(default).into();
    }

    fn save_source_name(&mut self) -> Result<(), &'static str> {
        let name = self.imports.source_name.trim();
        if !(1..=80).contains(&name.chars().count()) {
            return Err("显示名应为 1–80 个字符");
        }
        let mut updated = self.library.clone();
        updated.set_hongguo_name(name.into());
        updated.save().map_err(|_| "书源名称保存失败，请检查数据目录权限")?;
        self.library = updated;
        Ok(())
    }

    pub(super) fn source_import_dialog(&mut self, ctx: &egui::Context) {
        if !self.imports.source_visible { return; }
        let mut load = false;
        let mut save = false;
        let mut close = false;
        let busy = self.imports.source_ticket.is_some();
        let modal = egui::Modal::new(egui::Id::unique("source-import")).show(ctx, |ui| {
            ui.heading("书源管理");
            ui.label("内置红果书源 · 可直接改名，或通过配置链接导入显示名称。");
            ui.add_enabled_ui(!busy, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.imports.source_url).hint_text("书源配置链接"));
                    load = ui.add_enabled(!self.imports.source_url.trim().is_empty(), egui::Button::new("读取配置")).clicked();
                });
                ui.label("书源显示名");
                ui.text_edit_singleline(&mut self.imports.source_name);
                save = ui.button("保存名称").clicked();
            });
            if busy { ui.spinner(); }
            if let Some(message) = &self.imports.source_message { ui.label(message); }
            close = ui.button("关闭").clicked();
        });
        if load {
            let url = self.imports.source_url.trim().to_owned();
            match self.submit_import(LocalAction::PrepareSource(url)) {
                Ok(ticket) => {
                    self.imports.source_ticket = Some(ticket);
                    self.imports.source_message = None;
                }
                Err(message) => self.imports.source_message = Some(message.into()),
            }
        }
        if save {
            match self.save_source_name() {
                Ok(()) => close = true,
                Err(message) => self.imports.source_message = Some(message.into()),
            }
        }
        if close || modal.should_close() {
            self.imports.source_visible = false;
            self.imports.source_ticket = None;
            self.imports.source_url.clear();
            self.imports.source_message = None;
        }
    }

    fn close_book_import(&mut self) {
        self.imports.visible = false;
        self.imports.pending = None;
        self.imports.draft = None;
        self.imports.url.clear();
        self.imports.title.clear();
        self.imports.message = None;
    }

    pub(super) fn book_import_dialog(&mut self, ctx: &egui::Context) {
        if !self.imports.visible { return; }
        let mut action = None;
        let mut close = false;
        let busy = self.imports.pending.is_some();
        let modal = egui::Modal::new(egui::Id::unique("book-import")).show(ctx, |ui| {
            ui.heading("导入书籍");
            ui.label("选择 TXT、EPUB 或 MOBI 文件，或粘贴单本书的下载链接。");
            ui.add_enabled_ui(!busy, |ui| {
                if ui.button("选择文件…").clicked() { action = Some(LocalAction::PickFile); }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.imports.url).hint_text("HTTP(S) 下载链接"));
                    if ui.add_enabled(!self.imports.url.trim().is_empty(), egui::Button::new("读取链接")).clicked() {
                        action = Some(LocalAction::Prepare(ImportInput::Url(self.imports.url.trim().into())));
                    }
                });
                if let Some(draft) = &self.imports.draft {
                    ui.label(format!("{} 章 · {}", draft.parsed.chapters.len(), draft.parsed.author));
                    ui.label("书名");
                    ui.text_edit_singleline(&mut self.imports.title);
                    if ui.add_enabled(!self.imports.title.trim().is_empty(), egui::Button::new("确认导入")).clicked() {
                        action = Some(LocalAction::Commit { draft: Arc::clone(draft), title: self.imports.title.clone() });
                    }
                }
            });
            if busy { ui.spinner(); }
            if let Some(message) = &self.imports.message { ui.label(message); }
            close = ui.add_enabled(!self.imports.saving, egui::Button::new("关闭")).clicked();
        });
        if !self.imports.saving && (close || modal.should_close()) {
            self.close_book_import();
        } else if let Some(action) = action {
            let saving = matches!(action, LocalAction::Commit { .. });
            match self.submit_import(action) {
                Ok(ticket) => {
                    self.imports.pending = Some(ticket);
                    self.imports.saving = saving;
                    if !saving {
                        self.imports.draft = None;
                    }
                    self.imports.message = None;
                }
                Err(message) => self.imports.message = Some(message.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;
    use crate::local_books::{commit_book, commit_prepared_book, open_local_book, prepare_book};
    use crate::local_worker::LocalResult;
    use crate::worker::WorkerHandle;
    use std::{path::Path, sync::mpsc};

    fn import_app(root: &Path) -> (ReaderApp, mpsc::Receiver<LocalRequest>, mpsc::Sender<LocalResult>) {
        let (tx, _) = mpsc::sync_channel(2);
        let (_, rx) = mpsc::channel();
        let library = Library::open(root.join("library.json")).unwrap();
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx)).with_library(library);
        let (tx, requests) = mpsc::sync_channel(1);
        let (results, rx) = mpsc::channel();
        app.imports.worker = Some(LocalWorker { tx, rx });
        app.open_book_import();
        (app, requests, results)
    }

    fn preview_fixture(root: &Path) -> PreparedBook {
        let path = root.join("sample.txt");
        fs::write(&path, "第一章\n这是一本用于测试的书。\n").unwrap();
        prepare_book(ImportInput::File(path)).unwrap()
    }

    fn click_confirm(ctx: &egui::Context, app: &mut ReaderApp) {
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1120.0, 900.0))),
                    events,
                    ..Default::default()
                },
                |ui| app.book_import_dialog(ui.ctx()),
            );
            output.textures_delta.clear();
            output
        };
        frame(vec![]);
        let pos = frame(vec![]).shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == "确认导入" => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        }).expect("import preview must show the confirm button");
        let button = |pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(vec![button(false)]);
    }

    #[test]
    fn full_import_queue_preserves_preview_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, requests, _) = import_app(dir.path());
        let ctx = egui::Context::default();
        app.imports.draft = Some(Arc::new(preview_fixture(dir.path())));
        app.imports.title = "编辑过的书名".into();
        app.submit_import(LocalAction::PickFile).unwrap();

        click_confirm(&ctx, &mut app);

        assert_eq!(app.imports.message.as_deref(), Some("导入任务正忙，请重试"));
        requests.try_recv().unwrap();
        click_confirm(&ctx, &mut app);
        assert!(matches!(requests.try_recv().unwrap().action,
            LocalAction::Commit { title, .. } if title == "编辑过的书名"));
    }

    fn failed_library_save(preexisting: bool) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (mut app, requests, results) = import_app(root);
        let ctx = egui::Context::default();
        app.imports.draft = Some(Arc::new(preview_fixture(root)));
        app.imports.title = "编辑过的书名".into();
        if preexisting {
            commit_book(root, preview_fixture(root), "已有书名".into()).unwrap();
        }
        fs::create_dir(root.join("library.json")).unwrap();
        click_confirm(&ctx, &mut app);
        let request = requests.try_recv().unwrap();
        let LocalAction::Commit { draft, title } = request.action else { panic!("expected import commit"); };
        let entry = commit_prepared_book(root, &draft, &title).unwrap();
        let id = entry.book.book_id.clone();
        let format = entry.format;
        assert!(open_local_book(root, &id, format).is_ok());
        results.send(LocalResult { ticket: request.ticket, outcome: Ok(LocalOutcome::Committed(entry)) }).ok().unwrap();

        app.poll_imports(&ctx);

        assert!(app.library.books.is_empty());
        assert!(app.imports.message.as_deref().unwrap().contains("书架保存失败"));
        if preexisting {
            assert!(open_local_book(root, &id, format).is_ok(), "existing original must survive");
        } else {
            assert!(matches!(open_local_book(root, &id, format), Err(crate::local_books::ImportError::MissingBook)),
                "newly published original must be removed");
        }

        fs::remove_dir(root.join("library.json")).unwrap();
        click_confirm(&ctx, &mut app);
        let request = requests.try_recv().unwrap();
        let LocalAction::Commit { draft, title } = request.action else { panic!("expected import retry"); };
        let entry = commit_prepared_book(root, &draft, &title).unwrap();
        results.send(LocalResult { ticket: request.ticket, outcome: Ok(LocalOutcome::Committed(entry)) }).ok().unwrap();
        app.poll_imports(&ctx);
        assert_eq!(Library::open(root.join("library.json")).unwrap().books[0].book.title, "编辑过的书名");
        assert!(open_local_book(root, &id, format).is_ok());
        assert!(!app.imports.visible);
    }

    #[test]
    fn failed_library_save_removes_new_original_and_can_retry() {
        failed_library_save(false);
    }

    #[test]
    fn failed_library_save_preserves_existing_original_and_can_retry() {
        failed_library_save(true);
    }

    #[test]
    fn import_does_not_overwrite_a_conflicting_original() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let draft = preview_fixture(root);
        let entry = commit_book(root, preview_fixture(root), "已有书名".into()).unwrap();
        let hash = entry.book.book_id.strip_prefix("local:").unwrap();
        let original = root.join("local-books").join(format!("{hash}.txt"));
        fs::write(&original, b"preexisting bytes").unwrap();

        let result = commit_prepared_book(root, &draft, "编辑过的书名");

        assert_eq!(fs::read(original).unwrap(), b"preexisting bytes");
        assert!(matches!(result, Err(crate::local_books::ImportError::OriginalConflict)));
    }

    #[test]
    fn source_reimport_preserves_custom_name_and_positions() {
        use crate::library::ReadingPosition;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let mut library = Library::open(path.clone()).unwrap();
        library.remember(Book { book_id: "100".into(), title: "示例".into(), author: "作者".into() }, None);
        library.pin("100", true);
        library.set_position("100", ReadingPosition { item_id: "10".into(), chapter_title: "第一章".into(), scroll: 42.0, text_anchor: None });
        library.set_hongguo_name("我的红果".into());
        let (tx, _) = std::sync::mpsc::sync_channel(2);
        let (_, rx) = std::sync::mpsc::channel();
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx)).with_library(library);
        app.preview_source("配置名称");
        assert_eq!(app.imports.source_name, "我的红果");
        app.imports.source_name = "新名称".into();
        app.save_source_name().unwrap();
        let loaded = Library::open(path).unwrap();
        assert_eq!(loaded.hongguo_name(), "新名称");
        assert!(loaded.books[0].pinned);
        assert_eq!(loaded.books[0].position.as_ref().unwrap().scroll, 42.0);
    }
}

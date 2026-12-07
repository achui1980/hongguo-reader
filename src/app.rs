//! Immediate-mode view and generation-gated state; no HTTP or crypto here.
use crate::{
    bookstore::{BrowseQuery, BrowseState, ListingBook},
    model::{Book, ChapterItem},
    worker::*,
};
use eframe::egui::{self, Color32, RichText};

#[path = "app_view.rs"]
mod view;

#[cfg(test)]
mod catalog_tests {
    use super::*;

    #[test]
    fn trend_selection_starts_search_and_stale_trends_do_not_replace_it() {
        let (tx, requests) = std::sync::mpsc::sync_channel(8);
        let (events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.load_trends();
        let old = requests.recv().unwrap();
        assert_eq!(old.command, WorkerCommand::LoadTrends);
        app.search_trend("柳江南".into());
        let request = requests.recv().unwrap();
        assert_eq!(
            request.command,
            WorkerCommand::Search {
                query: "柳江南".into()
            }
        );
        assert!(app.screen == Screen::Search);
        events
            .send(WorkerResult {
                generation: old.generation,
                event: WorkerEvent::TrendsLoaded { cells: Vec::new() },
            })
            .unwrap();
        app.poll();
        assert!(app.trends.is_none());
        assert_eq!(app.loading, Some(Stage::Search));
    }

    #[test]
    fn search_bottom_wheel_appends_once_without_initial_auto_request() {
        let (tx, requests) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Search;
        app.searched_query = "合成".into();
        app.search_offset = 1;
        app.search_session = "synthetic-session".into();
        app.search_more = true;
        app.search_results = vec![
            serde_json::from_value(serde_json::json!({
                "book_id":"100","book_name":"合成","author":"作者","genre_type":"0"
            }))
            .unwrap(),
        ];
        let ctx = egui::Context::default();
        for wheel in [false, true, true] {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1120.0, 900.0),
                )),
                ..Default::default()
            };
            if wheel {
                input
                    .events
                    .push(egui::Event::PointerMoved(egui::pos2(700.0, 500.0)));
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -100.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Default::default(),
                });
            }
            let mut output = ctx.run_ui(input, |ui| app.draw(ui));
            output.textures_delta.clear();
            if !wheel {
                assert!(requests.try_recv().is_err());
            }
        }
        assert!(matches!(
            requests.try_recv().unwrap().command,
            WorkerCommand::SearchMore { offset: 1, .. }
        ));
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn reader_bottom_wheel_queues_one_chapter_but_initial_draw_does_not() {
        let (tx, requests) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Reader;
        app.show_catalog = false;
        app.book = Some(Book {
            book_id: "100".into(),
            title: "测试".into(),
            author: "测试".into(),
        });
        app.chapters = (0..2)
            .map(|i| ChapterItem {
                item_id: (i + 1).to_string(),
                title: format!("第{}章", i + 1),
                chapter_index: i,
            })
            .collect();
        app.selected_index = Some(0);
        app.plaintext = "合成短章节".into();
        let ctx = egui::Context::default();
        for (wheel, momentum) in [(false, false), (true, true), (true, false), (true, false)] {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1120.0, 900.0),
                )),
                ..Default::default()
            };
            if wheel {
                input
                    .events
                    .push(egui::Event::PointerMoved(egui::pos2(700.0, 800.0)));
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -100.0),
                    phase: egui::TouchPhase::Move,
                    source: if momentum {
                        egui::MouseWheelSource::Momentum
                    } else {
                        egui::MouseWheelSource::Unknown
                    },
                    modifiers: Default::default(),
                });
            }
            let mut output = ctx.run_ui(input, |ui| app.draw(ui));
            output.textures_delta.clear();
            if !wheel || momentum {
                assert!(requests.try_recv().is_err());
            }
        }
        assert!(matches!(
            requests.try_recv().unwrap().command,
            WorkerCommand::LoadAdjacentChapter {
                direction: Direction::Next
            }
        ));
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn search_pages_deduplicate_and_stop_when_no_new_books_arrive() {
        let (tx, requests) = std::sync::mpsc::sync_channel(8);
        let (events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.search_input = "合成".into();
        app.search();
        let first = requests.try_recv().unwrap();
        let page = || {
            serde_json::from_value(serde_json::json!({
            "search_result":[{"book_id":"100","book_name":"合成","author":"作者","genre_type":"0"}],
            "has_more":1,"search_id":"synthetic-session"
        })).unwrap()
        };
        events
            .send(WorkerResult {
                generation: first.generation,
                event: WorkerEvent::SearchLoaded {
                    query: "合成".into(),
                    page: page(),
                },
            })
            .unwrap();
        app.poll();
        assert_eq!(app.search_results.len(), 1);
        app.more_search_results();
        let next = requests.try_recv().unwrap();
        assert!(matches!(
            next.command,
            WorkerCommand::SearchMore { offset: 1, .. }
        ));
        // A pending page cannot be queued twice.
        app.more_search_results();
        assert!(requests.try_recv().is_err());
        events
            .send(WorkerResult {
                generation: next.generation,
                event: WorkerEvent::SearchLoaded {
                    query: "合成".into(),
                    page: page(),
                },
            })
            .unwrap();
        app.poll();
        assert_eq!(app.search_results.len(), 1);
        assert!(!app.search_more);
        app.more_search_results();
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn reopened_reader_prefers_text_anchor_over_old_pixel_offset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let mut library = crate::library::Library::open(path.clone()).unwrap();
        let book = Book {
            book_id: "100".into(),
            title: "合成书籍".into(),
            author: "作者".into(),
        };
        library.remember(book.clone(), None);
        library.set_position(
            "100",
            crate::library::ReadingPosition {
                item_id: "1".into(),
                chapter_title: "第一章".into(),
                scroll: 50.0,
                text_anchor: Some((3000, 0.25)),
            },
        );
        library.save().unwrap();
        let (tx, _) = std::sync::mpsc::sync_channel(8);
        let (_, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx))
            .with_library(crate::library::Library::open(path).unwrap());
        app.book = Some(book);
        app.chapters = vec![ChapterItem {
            item_id: "1".into(),
            title: "第一章".into(),
            chapter_index: 0,
        }];
        app.continue_reading();
        app.loading = None;
        app.plaintext = "合成文字用于续读定位测试。\n".repeat(2000);
        app.font_size = 27.0;
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1120.0, 780.0),
                )),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        output.textures_delta.clear();
        assert!(app.reading_scroll > 500.0);
        assert!(
            app.reading_layout
                .anchor(app.reading_scroll)
                .0
                .abs_diff(3000)
                < 100
        );
    }

    #[test]
    fn reader_reflows_at_same_text_after_typography_change() {
        let (tx, _) = std::sync::mpsc::sync_channel(8);
        let (_, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Reader;
        app.show_catalog = false;
        app.plaintext = "用于验证排版变化时保持阅读位置的合成文字。\n".repeat(2000);
        let ctx = egui::Context::default();
        let draw = |app: &mut ReaderApp| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1120.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| app.draw(ui),
            );
            assert!(output.shapes.len() < 1000);
            output.textures_delta.clear();
        };
        app.restore_scroll = Some(4000.0);
        draw(&mut app);
        let before = app.reading_layout.anchor(app.reading_scroll).0;
        app.font_size = 27.0;
        app.library.settings.line_height = 2.2;
        app.library.settings.text_width = 480.0;
        app.library.settings.paragraph_gap = 24.0;
        draw(&mut app);
        let after = app.reading_layout.anchor(app.reading_scroll).0;
        assert!(
            before.abs_diff(after) < 80,
            "text anchor drifted: {before} -> {after}"
        );
        assert!(app.reading_scroll > 4000.0);
    }

    #[test]
    fn update_check_preserves_reading_and_does_not_open_a_chapter() {
        let (tx, commands) = std::sync::mpsc::sync_channel(8);
        let (events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        let book = Book {
            book_id: "100".into(),
            title: "书".into(),
            author: "作者".into(),
        };
        app.library.remember(book.clone(), None);
        app.library.update_catalog("100", vec!["1".into()]);
        app.library.set_position(
            "100",
            crate::library::ReadingPosition {
                item_id: "1".into(),
                chapter_title: "第一章".into(),
                scroll: 80.0,
                text_anchor: None,
            },
        );
        app.book = Some(book.clone());
        app.plaintext = "Synthetic reading state".into();
        app.screen = Screen::Shelf;
        app.check_book_updates("100".into());
        let request = commands.try_recv().unwrap();
        events
            .send(WorkerResult {
                generation: request.generation,
                event: WorkerEvent::BookLoaded {
                    book,
                    chapters: vec![
                        ChapterItem {
                            item_id: "1".into(),
                            title: "第一章".into(),
                            chapter_index: 0,
                        },
                        ChapterItem {
                            item_id: "2".into(),
                            title: "第二章".into(),
                            chapter_index: 1,
                        },
                    ],
                },
            })
            .unwrap();
        app.poll();
        assert!(app.screen == Screen::Shelf);
        assert_eq!(app.plaintext, "Synthetic reading state");
        assert_eq!(app.library.books[0].position.as_ref().unwrap().scroll, 80.0);
        assert_eq!(app.library.books[0].unread_updates, vec!["2"]);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn detail_returns_to_search_without_losing_results() {
        let (tx, _) = std::sync::mpsc::sync_channel(8);
        let (_, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.screen = Screen::Search;
        app.search_input = "作者".into();
        app.book_id_input = "100".into();
        app.load_book();
        app.return_to_source();
        assert!(app.screen == Screen::Search);
        assert_eq!(app.search_input, "作者");
    }

    #[test]
    fn unchanged_catalog_filter_reuses_results() {
        let (tx, _) = std::sync::mpsc::sync_channel(1);
        let (_, rx) = std::sync::mpsc::sync_channel(1);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.chapters = vec![ChapterItem {
            item_id: "1".into(),
            title: "山雨".into(),
            chapter_index: 0,
        }];
        app.catalog_query = "山雨".into();
        app.refresh_catalog_filter();
        let first = app.catalog_filter.as_ref().unwrap().1.as_ptr();
        app.refresh_catalog_filter();
        let (_, second) = app.catalog_filter.as_ref().unwrap();
        assert_eq!(second, &[0]);
        assert_eq!(first, second.as_ptr());

        app.replace_chapters(vec![ChapterItem {
            item_id: "2".into(),
            title: "晴空".into(),
            chapter_index: 0,
        }]);
        app.refresh_catalog_filter();
        assert!(app.catalog_filter.as_ref().unwrap().1.is_empty());

        app.catalog_query = "  ".into();
        app.refresh_catalog_filter();
        assert!(app.catalog_filter.is_none());
    }

    #[test]
    fn catalog_search_and_position_do_not_start_reading() {
        let (tx, commands) = std::sync::mpsc::sync_channel(8);
        let (_, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.chapters = (0..400)
            .map(|i| ChapterItem {
                item_id: (i + 1).to_string(),
                title: format!("第{}章 山雨", i + 1),
                chapter_index: i,
            })
            .collect();
        app.catalog_query = "第328章".into();
        app.refresh_catalog_filter();
        assert_eq!(app.catalog_filter.as_ref().unwrap().1, [327]);
        app.locate_chapter_number("328");
        assert!(app.catalog_query.is_empty());
        assert_eq!(app.catalog_focus, Some(327));
        app.locate_chapter_number("0");
        assert!(app.catalog_message.is_some());
        app.locate_chapter_number("401");
        assert!(app.catalog_message.is_some());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn detail_continues_saved_chapter_and_restores_scroll() {
        let (tx, commands) = std::sync::mpsc::sync_channel(8);
        let (_, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        let book = Book {
            book_id: "100".into(),
            title: "书".into(),
            author: "作者".into(),
        };
        app.library.remember(book.clone(), None);
        app.library.set_position(
            "100",
            crate::library::ReadingPosition {
                item_id: "11".into(),
                chapter_title: "第二章".into(),
                scroll: 240.0,
                text_anchor: None,
            },
        );
        app.book = Some(book);
        app.chapters = vec![ChapterItem {
            item_id: "11".into(),
            title: "第二章".into(),
            chapter_index: 0,
        }];
        app.continue_reading();
        assert_eq!(app.restore_scroll, Some(240.0));
        assert!(
            matches!(commands.try_recv().unwrap().command, WorkerCommand::LoadChapter { item_id, .. } if item_id == "11")
        );
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Trends,
    Shelf,
    Search,
    Store,
    Detail,
    Reader,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DesktopScene {
    Discover,
    Collection,
    Reading,
}

enum WholeBookDownload {
    ChooseAudio {
        folder: String,
        input: crate::book_download::BookDownload,
        voice: crate::read_aloud::Voice,
    },
    Running {
        job: crate::book_download::Job,
        done: usize,
        total: usize,
        cancelling: bool,
    },
    Finished(Result<Option<std::path::PathBuf>, String>),
}

impl WholeBookDownload {
    fn start(
        input: crate::book_download::BookDownload,
        destination: crate::book_download::Destination,
    ) -> Self {
        let total = input.chapters.len();
        match crate::book_download::Job::start(input, destination) {
            Ok(job) => Self::Running {
                job,
                done: 0,
                total,
                cancelling: false,
            },
            Err(error) => Self::Finished(Err(error)),
        }
    }
}

enum AudioDownload {
    Choose {
        path: String,
        text: String,
        voice: crate::read_aloud::Voice,
    },
    Running {
        job: crate::read_aloud::Mp3Export,
        done: usize,
        total: usize,
        cancelling: bool,
    },
    Finished(Result<std::path::PathBuf, String>),
}

#[derive(Clone, PartialEq, Eq)]
enum ShelfGroupFilter {
    All,
    Ungrouped,
    Group(String),
}

pub struct ReaderApp {
    pub browse: BrowseState,
    screen: Screen,
    listing: Option<ListingBook>,
    started: bool,
    font_size: f32,
    night: bool,
    show_catalog: bool,
    covers: crate::covers::Covers,
    pub book_id_input: String,
    pub book: Option<Book>,
    chapters: Vec<ChapterItem>,
    pub selected_index: Option<usize>,
    pub plaintext: String,
    pub loading: Option<Stage>,
    pub error: Option<String>,
    worker: WorkerHandle,
    generation: u64,
    pending: Option<WorkerCommand>,
    retry_target: Option<WorkerCommand>,
    reading_layout: crate::reading_layout::ReadingLayout,
    layout_key: Option<(u64, usize, u32, u32)>,
    reading_scroll: f32,
    read_aloud: crate::read_aloud::ReadAloud,
    reading_stats: reading_activity::ReadingActivity,
    audio_download: Option<AudioDownload>,
    whole_book_download: Option<WholeBookDownload>,
    download_notice: Option<String>,
    library: crate::library::Library,
    resume: Option<crate::library::ReadingPosition>,
    read_first: bool,
    show_quick_search: bool,
    quick_search: String,
    restore_scroll: Option<f32>,
    restore_anchor: Option<(usize, f32)>,
    dirty: bool,
    last_save: std::time::Instant,
    search_input: String,
    search_results: Vec<ListingBook>,
    search_more: bool,
    search_offset: usize,
    search_session: String,
    searched_query: String,
    list_bottom: crate::scroll_loading::BottomLatch,
    reader_bottom: crate::scroll_loading::BottomLatch,
    focus_mode: bool,
    find_text: String,
    find_index: usize,
    find_query: String,
    find_matches: Vec<std::ops::Range<usize>>,
    backup_path: String,
    import_pending: bool,
    local_message: Option<String>,
    show_about: bool,
    reading_report_week: Option<bool>,
    trends: Option<Vec<crate::search::TrendCell>>,
    catalog_query: String,
    catalog_filter: Option<(String, Vec<usize>)>,
    catalog_number: String,
    catalog_focus: Option<usize>,
    catalog_highlight: Option<usize>,
    catalog_message: Option<String>,
    source_screen: Screen,
    discover_screen: Screen,
    shelf_query: String,
    shelf_group: ShelfGroupFilter,
    shelf_group_name: String,
    shelf_group_error: Option<&'static str>,
    shelf_group_confirm_delete: bool,
    shelf_favorites: bool,
    remove_candidate: Option<String>,
    update_target: Option<String>,
    update_message: Option<String>,
    show_reader_settings: bool,
    ai_settings: AiSettings,
    heatmap: Heatmap,
    show_reader_find: bool,
    imports: imports::Imports,
    local_book: Option<std::sync::Arc<crate::local_books::ParsedBook>>,
    book_find: book_find::BookFind,
}
#[path = "app_import.rs"]
mod imports;
#[path = "app_tools.rs"]
mod tools;
#[path = "app_ai_settings.rs"]
mod ai_settings;
use ai_settings::AiSettings;
#[path = "app_heatmap.rs"]
mod heatmap;
use heatmap::Heatmap;
#[path = "app_reading_stats.rs"]
mod reading_activity;
#[path = "app_reading_report.rs"]
pub(crate) mod reading_report;
#[path = "app_book_find.rs"]
pub(crate) mod book_find;

#[cfg(test)]
mod local_reader_tests {
    use super::*;

    #[test]
    fn local_import_uses_reader_without_online_worker() {
        use crate::local_books::{ImportInput, commit_book, open_local_book, prepare_book};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("小说.txt");
        std::fs::write(&path, "第一章 起\n甲\n第二章 续\n乙").unwrap();
        let entry = commit_book(
            dir.path(),
            prepare_book(ImportInput::File(path)).unwrap(),
            "小说".into(),
        )
        .unwrap();
        let id = entry.book.book_id.clone();
        let parsed = open_local_book(dir.path(), &id, entry.format).unwrap();
        let (tx, requests) = std::sync::mpsc::sync_channel(4);
        let (_events, rx) = std::sync::mpsc::channel();
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.library.register_local(entry.book.clone(), entry.format);
        app.library.books[0].position = Some(crate::library::ReadingPosition {
            item_id: parsed.chapters[0].item_id.clone(),
            chapter_title: "第一章 起".into(),
            scroll: 42.0,
            text_anchor: None,
        });
        app.install_local_book(entry.book, parsed);
        assert_eq!(app.restore_scroll, Some(42.0));
        assert!(app.plaintext.contains('甲'));
        app.navigate(Direction::Next);
        assert!(app.plaintext.contains('乙'));
        assert!(requests.try_recv().is_err());
    }
}
impl ReaderApp {
    pub fn new(worker: WorkerHandle) -> Self {
        Self {
            browse: BrowseState::default(),
            screen: Screen::Store,
            listing: None,
            started: false,
            font_size: 21.0,
            night: false,
            show_catalog: false,
            covers: crate::covers::Covers::default(),
            book_id_input: String::new(),
            book: None,
            chapters: Vec::new(),
            selected_index: None,
            plaintext: String::new(),
            loading: None,
            error: None,
            worker,
            generation: 0,
            pending: None,
            retry_target: None,
            reading_layout: Default::default(),
            layout_key: None,
            reading_scroll: 0.0,
            read_aloud: crate::read_aloud::ReadAloud::default(),
            reading_stats: Default::default(),
            audio_download: None,
            whole_book_download: None,
            download_notice: None,
            library: Default::default(),
            resume: None,
            read_first: false,
            show_quick_search: false,
            quick_search: String::new(),
            restore_scroll: None,
            restore_anchor: None,
            dirty: false,
            last_save: std::time::Instant::now(),
            search_input: String::new(),
            search_results: Vec::new(),
            search_more: false,
            search_offset: 0,
            search_session: String::new(),
            searched_query: String::new(),
            list_bottom: Default::default(),
            reader_bottom: Default::default(),
            focus_mode: false,
            find_text: String::new(),
            find_index: 0,
            find_query: String::new(),
            find_matches: Vec::new(),
            backup_path: crate::library::data_root()
                .map(|p| p.join("qidu-backup.json").to_string_lossy().into_owned())
                .unwrap_or_default(),
            import_pending: false,
            local_message: None,
                show_about: false,
                reading_report_week: None,
            trends: None,
            catalog_query: String::new(),
            catalog_filter: None,
            catalog_number: String::new(),
            catalog_focus: None,
            catalog_highlight: None,
            catalog_message: None,
            source_screen: Screen::Store,
            discover_screen: Screen::Store,
            shelf_query: String::new(),
            shelf_group: ShelfGroupFilter::All,
            shelf_group_name: String::new(),
            shelf_group_error: None,
            shelf_group_confirm_delete: false,
            shelf_favorites: false,
            remove_candidate: None,
            update_target: None,
            update_message: None,
            show_reader_settings: false,
            ai_settings: AiSettings::load(),
            heatmap: Heatmap::default(),
            show_reader_find: false,
            imports: Default::default(),
            local_book: None,
            book_find: Default::default(),
        }
    }
    pub fn chapters(&self) -> &[ChapterItem] {
        &self.chapters
    }

    pub(crate) fn replace_chapters(&mut self, chapters: Vec<ChapterItem>) {
        self.chapters = chapters;
        self.catalog_filter = None;
        self.book_find = Default::default();
    }

    fn refresh_catalog_filter(&mut self) {
        let query = self.catalog_query.trim();
        if query.is_empty() {
            self.catalog_filter = None;
            return;
        }
        let query = query.to_lowercase();
        if self
            .catalog_filter
            .as_ref()
            .is_some_and(|(cached, _)| *cached == query)
        {
            return;
        }
        let matches = self
            .chapters
            .iter()
            .enumerate()
            .filter(|(_, chapter)| chapter.title.to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect();
        self.catalog_filter = Some((query, matches));
    }
    fn locate_chapter_number(&mut self, number: &str) {
        match number
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0 && *n <= self.chapters.len())
        {
            Some(number) => self.focus_catalog(number - 1),
            None => {
                self.catalog_message = Some(format!("请输入 1–{} 之间的章号", self.chapters.len()))
            }
        }
    }
    fn focus_catalog(&mut self, index: usize) {
        self.catalog_query.clear();
        self.catalog_focus = Some(index);
        self.catalog_highlight = Some(index);
        self.catalog_message = None;
    }
    fn saved_position(&self) -> Option<&crate::library::ReadingPosition> {
        let id = &self.book.as_ref()?.book_id;
        self.library
            .books
            .iter()
            .find(|saved| &saved.book.book_id == id)?
            .position
            .as_ref()
    }
    fn reading_target(&self) -> Option<(usize, f32)> {
        if let Some(position) = self.saved_position() {
            self.chapters
                .iter()
                .position(|chapter| chapter.item_id == position.item_id)
                .map(|index| (index, position.scroll))
        } else {
            (!self.chapters.is_empty()).then_some((0, 0.0))
        }
    }
    fn continue_reading(&mut self) {
        let anchor = self
            .saved_position()
            .and_then(|position| position.text_anchor);
        if let Some((index, scroll)) = self.reading_target() {
            self.select_chapter(index);
            self.restore_scroll = Some(scroll);
            self.restore_anchor = anchor;
        } else {
            self.error = Some("上次阅读的章节已不在目录中，请从目录重新选择。".into());
        }
    }
    pub fn with_library(mut self, library: crate::library::Library) -> Self {
        self.font_size = library.settings.font_size;
        self.night = library.settings.night;
        self.library = library;
        self.screen = Screen::Shelf;
        self.started = true;
        self
    }
    pub fn resume_book(&mut self, id: &str) {
        let Some(saved) = self
            .library
            .books
            .iter()
            .find(|b| b.book.book_id == id)
            .cloned()
        else {
            return;
        };
        self.book_id_input = id.into();
        self.load_book();
        self.listing = saved.listing;
        self.resume = saved.position;
    }
    fn save_local(&mut self, force: bool) {
        self.flush_reading_stats();
        if self.dirty && (force || self.last_save.elapsed().as_secs() >= 2) {
            match self.library.save() {
                Ok(()) => {
                    self.dirty = false;
                    self.last_save = std::time::Instant::now();
                }
                Err(_) => self.error = Some("本地阅读记录保存失败，请检查数据目录权限。".into()),
            }
        }
    }
    fn remember_scroll(&mut self, scroll: f32) {
        let text_anchor = Some(self.reading_layout.anchor(scroll));
        if let Some((book, chapter)) = self
            .book
            .as_ref()
            .zip(self.selected_index.and_then(|i| self.chapters.get(i)))
        {
            let changed = self
                .library
                .books
                .iter()
                .find(|b| b.book.book_id == book.book_id)
                .and_then(|b| b.position.as_ref())
                .is_none_or(|p| {
                    p.item_id != chapter.item_id
                        || (p.scroll - scroll).abs() > 1.0
                        || p.text_anchor != text_anchor
                });
            if changed {
                self.library.set_position(
                    &book.book_id,
                    crate::library::ReadingPosition {
                        item_id: chapter.item_id.clone(),
                        chapter_title: chapter.title.clone(),
                        scroll,
                        text_anchor,
                    },
                );
                self.dirty = true;
            }
        }
    }
    pub fn search(&mut self) {
        let query = self.search_input.trim().to_owned();
        if query.is_empty() || query.chars().count() > 100 {
            self.error = Some("请输入 1–100 字的书名或作者。".into());
            return;
        }
        self.search_results.clear();
        self.search_more = false;
        self.search_offset = 0;
        self.search_session.clear();
        self.searched_query = query.clone();
        self.list_bottom = Default::default();
        self.library.record_search(&query);
        self.dirty = true;
        let command = WorkerCommand::Search { query };
        self.send(command.clone(), command, Stage::Search);
    }

    fn load_trends(&mut self) {
        self.send(
            WorkerCommand::LoadTrends,
            WorkerCommand::LoadTrends,
            Stage::Trends,
        );
    }

    fn search_trend(&mut self, keyword: String) {
        self.return_to_store();
        self.screen = Screen::Search;
        self.discover_screen = Screen::Search;
        self.search_input = keyword;
        self.search();
    }
    fn more_search_results(&mut self) {
        if self.loading.is_some() || !self.search_more {
            return;
        }
        let command = WorkerCommand::SearchMore {
            query: self.searched_query.clone(),
            offset: self.search_offset,
            search_id: self.search_session.clone(),
        };
        self.send(command.clone(), command, Stage::Search);
    }
    pub fn browse_more(&mut self) {
        if self.loading.is_some() {
            return;
        }
        if let Some(query) = self.browse.next_query() {
            let command = WorkerCommand::Browse { query };
            self.send(command.clone(), command, Stage::Browse);
        }
    }
    pub fn change_browse(&mut self, query: BrowseQuery) {
        self.browse
            .reset(query.category_id, query.completed, query.hot);
        self.loading = None;
        self.browse_more();
    }
    pub fn open_listing(&mut self, index: usize) {
        let Some(listing) = self.browse.books.get(index).cloned() else {
            return;
        };
        self.book_id_input = listing.book.book_id.clone();
        self.load_book();
        self.listing = Some(listing);
    }
    fn desktop_scene(&self) -> DesktopScene {
        match self.screen {
            Screen::Reader => DesktopScene::Reading,
            Screen::Shelf => DesktopScene::Collection,
            Screen::Detail if self.source_screen == Screen::Shelf => DesktopScene::Collection,
            _ => DesktopScene::Discover,
        }
    }

    fn open_discover(&mut self, screen: Screen) {
        if self.screen == screen {
            return;
        }
        self.return_to_store();
        self.screen = screen;
        self.discover_screen = screen;
        if screen == Screen::Store && self.browse.books.is_empty() {
            self.browse_more();
        } else if screen == Screen::Trends && self.trends.is_none() {
            self.load_trends();
        }
    }

    fn activate_scene(&mut self, scene: DesktopScene) {
        match scene {
            DesktopScene::Discover => self.open_discover(self.discover_screen),
            DesktopScene::Collection if self.screen != Screen::Shelf => {
                self.return_to_store();
                self.screen = Screen::Shelf;
            }
            DesktopScene::Reading if self.screen != Screen::Reader => {
                if !self.plaintext.is_empty() && self.selected_index.is_some() {
                    self.restore_scroll = Some(self.reading_scroll);
                    self.restore_anchor = Some(self.reading_layout.anchor(self.reading_scroll));
                    self.screen = Screen::Reader;
                } else if let Some(id) = self
                    .library
                    .books
                    .iter()
                    .find(|entry| entry.position.is_some())
                    .map(|entry| entry.book.book_id.clone())
                {
                    self.open_saved_book(&id);
                } else {
                    self.return_to_store();
                    self.screen = Screen::Reader;
                }
            }
            _ => {}
        }
    }

    pub fn return_to_store(&mut self) {
        self.cancel_local_open();
        self.save_local(true);
        self.generation = self.generation.saturating_add(1);
        self.worker.invalidate(self.generation);
        self.loading = None;
        self.error = None;
        self.pending = None;
        self.retry_target = None;
        self.screen = Screen::Store;
        self.read_first = false;
        self.update_target = None;
    }
    fn return_to_source(&mut self) {
        let source = self.source_screen;
        self.return_to_store();
        self.screen = source;
    }
    fn check_book_updates(&mut self, id: String) {
        if self.loading.is_some() || id.starts_with("local:") {
            return;
        }
        self.update_message = None;
        self.update_target = Some(id.clone());
        let command = WorkerCommand::RefreshBook { book_id: id };
        self.send(command.clone(), command, Stage::Catalog);
    }
    fn clear_reading_cache(&mut self) {
        self.update_target = None;
        self.update_message = None;
        self.send(
            WorkerCommand::ClearCache,
            WorkerCommand::ClearCache,
            Stage::Cache,
        );
    }
    fn send(&mut self, command: WorkerCommand, target: WorkerCommand, stage: Stage) {
        let Some(generation) = self.generation.checked_add(1) else {
            self.fail(WorkerError::Unavailable);
            return;
        };
        self.generation = generation;
        self.loading = Some(stage);
        self.error = None;
        self.pending = Some(target.clone());
        self.retry_target = Some(target);
        let retry_target = self.pending.clone();
        if let Err(e) = self.worker.enqueue(WorkerRequest {
            generation,
            command,
            retry_target,
        }) {
            self.fail(e);
        }
    }
    fn fail(&mut self, error: WorkerError) {
        self.loading = None;
        self.error = Some(error.to_string());
    }
    pub fn load_book(&mut self) {
        self.cancel_local_open();
        self.read_first = false;
        let id = self.book_id_input.trim();
        if !crate::identity::positive_id(id) {
            self.generation = self.generation.saturating_add(1);
            self.worker.invalidate(self.generation);
            self.pending = None;
            self.retry_target = None;
            self.fail(WorkerError::InvalidSelection);
            return;
        }
        let command = WorkerCommand::LoadBook { book_id: id.into() };
        if matches!(
            self.screen,
            Screen::Shelf | Screen::Search | Screen::Store | Screen::Trends
        ) {
            self.source_screen = self.screen;
        }
        self.update_target = None;
        self.screen = Screen::Detail;
        self.resume = None;
        self.listing = None;
        self.book = None;
        self.local_book = None;
        self.replace_chapters(Vec::new());
        self.catalog_query.clear();
        self.catalog_number.clear();
        self.catalog_focus = None;
        self.catalog_highlight = None;
        self.catalog_message = None;
        self.selected_index = None;
        self.clear_text();
        self.send(command.clone(), command, Stage::Detail);
    }
    fn clear_text(&mut self) {
        self.end_reader_body();
        self.book_find.jump = None;
        self.download_notice = None;
        self.read_aloud.stop();
        self.plaintext.clear();
        self.invalidate_chapter_find();
    }
    pub fn select_chapter(&mut self, index: usize) {
        self.book_find.jump = None;
        let Some(book) = &self.book else {
            return;
        };
        let Some(chapter) = self.chapters.get(index) else {
            return;
        };
        if let Some(local) = self.local_book.clone() {
            let Some(chapter) = local.chapters.get(index) else {
                return;
            };
            self.read_aloud.stop();
            self.end_reader_body();
            self.generation = self.generation.saturating_add(1);
            self.selected_index = Some(index);
            self.screen = Screen::Reader;
            self.restore_scroll = Some(0.0);
            self.restore_anchor = None;
            self.layout_key = None;
            self.plaintext.clone_from(&chapter.text);
            self.invalidate_chapter_find();
            self.error = None;
            self.reader_bottom = Default::default();
            return;
        }
        let command = WorkerCommand::LoadChapter {
            book_id: book.book_id.clone(),
            item_id: chapter.item_id.clone(),
        };
        self.selected_index = Some(index);
        self.screen = Screen::Reader;
        self.restore_scroll = Some(0.0);
        self.restore_anchor = None;
        self.clear_text();
        self.send(command.clone(), command, Stage::Chapter);
    }
    pub fn can_navigate(&self, direction: Direction) -> bool {
        self.loading.is_none()
            && self.book.is_some()
            && adjacent(self.selected_index, self.chapters.len(), direction).is_some()
    }
    fn current_chapter_identity(&self) -> Option<(&str, &str)> {
        let book = self.book.as_ref()?;
        let chapter = self.chapters.get(self.selected_index?)?;
        Some((&book.book_id, &chapter.item_id))
    }

    pub(crate) fn current_chapter_is_read(&self) -> bool {
        self.current_chapter_identity()
            .is_some_and(|(book, item)| self.library.chapter_is_read(book, item))
    }

    fn set_current_chapter_read(&mut self, read: bool) {
        if let Some((book, item)) = self.current_chapter_identity() {
            let (book, item) = (book.to_owned(), item.to_owned());
            self.dirty |= self.library.set_chapter_read(&book, &item, read);
            self.heatmap.invalidate_preview();
        }
    }

    pub(crate) fn advance_from_reader_end(&mut self, at_end: bool) -> bool {
        if !self.can_navigate(Direction::Next) {
            return false;
        }
        if at_end && !self.plaintext.trim().is_empty() && self.error.is_none() {
            self.set_current_chapter_read(true);
        }
        self.navigate(Direction::Next);
        true
    }

    pub fn navigate(&mut self, direction: Direction) {
        if !self.can_navigate(direction) {
            return;
        }
        let index = adjacent(self.selected_index, self.chapters.len(), direction).unwrap();
        if self.local_book.is_some() {
            self.select_chapter(index);
            return;
        }
        let target = WorkerCommand::LoadChapter {
            book_id: self.book.as_ref().unwrap().book_id.clone(),
            item_id: self.chapters[index].item_id.clone(),
        };
        self.selected_index = Some(index);
        self.restore_scroll = Some(0.0);
        self.restore_anchor = None;
        self.clear_text();
        self.send(
            WorkerCommand::LoadAdjacentChapter { direction },
            target,
            Stage::Chapter,
        );
    }
    pub fn retry(&mut self) {
        if self.loading.is_some() || self.error.is_none() {
            return;
        }
        if let Some(target) = self.retry_target.clone() {
            let stage = match target {
                WorkerCommand::LoadTrends => Stage::Trends,
                WorkerCommand::Browse { .. } => Stage::Browse,
                WorkerCommand::Search { .. } | WorkerCommand::SearchMore { .. } => Stage::Search,
                WorkerCommand::LoadBook { .. } => Stage::Detail,
                WorkerCommand::RefreshBook { .. } => Stage::Catalog,
                _ => Stage::Chapter,
            };
            self.send(WorkerCommand::Retry, target, stage);
        }
    }
    pub fn poll(&mut self) {
        // Bounded drain per frame, independently of sender behavior.
        for _ in 0..16 {
            let result = match self.worker.try_recv() {
                Ok(e) => e,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if self.loading.is_some() {
                        self.fail(WorkerError::Unavailable);
                    }
                    break;
                }
            };
            if result.generation != self.generation || self.loading.is_none() {
                continue;
            }
            match result.event {
                WorkerEvent::CacheCleared => {
                    if matches!(self.pending, Some(WorkerCommand::ClearCache)) {
                        self.loading = None;
                        self.pending = None;
                        self.retry_target = None;
                        self.update_message = Some("在线阅读缓存已清除。".into());
                    }
                }
                WorkerEvent::TrendsLoaded { cells } => {
                    if matches!(self.pending, Some(WorkerCommand::LoadTrends)) {
                        self.trends = Some(cells);
                        self.loading = None;
                        self.error = None;
                    }
                }
                WorkerEvent::SearchLoaded { query, page } => {
                    if matches!(&self.pending, Some(WorkerCommand::Search { query: expected } | WorkerCommand::SearchMore { query: expected, .. }) if expected == &query)
                    {
                        let previous = self.search_results.len();
                        let more = page.has_more();
                        self.search_offset = self.search_offset.saturating_add(page.raw_count);
                        self.search_session = page.search_id;
                        for book in page.books {
                            if !self
                                .search_results
                                .iter()
                                .any(|b| b.book.book_id == book.book.book_id)
                            {
                                self.search_results.push(book);
                            }
                        }
                        self.search_more = more
                            && self.search_results.len() > previous
                            && self.search_offset < 1000;
                        self.loading = None;
                        self.error = None;
                    }
                }
                WorkerEvent::BrowseLoaded { query, page } => {
                    if !matches!(&self.pending, Some(WorkerCommand::Browse { query: expected }) if expected == &query)
                    {
                        continue;
                    }
                    match self.browse.apply(&query, page) {
                        Ok(()) => {
                            self.loading = None;
                            self.error = None;
                        }
                        Err(e) => self.fail(WorkerError::Api(e)),
                    }
                }
                WorkerEvent::Progress { stage } => self.loading = Some(stage),
                WorkerEvent::BookLoaded { book, chapters } => {
                    if !matches!(&self.pending, Some(WorkerCommand::LoadBook { book_id } | WorkerCommand::RefreshBook { book_id }) if *book_id == book.book_id)
                    {
                        continue;
                    }
                    if self.update_target.as_ref() == Some(&book.book_id) {
                        self.library.update_catalog(
                            &book.book_id,
                            chapters.iter().map(|c| c.item_id.clone()).collect(),
                        );
                        self.dirty = true;
                        self.update_target = None;
                        self.loading = None;
                        self.error = None;
                        self.update_message =
                            Some("目录检查完成；首次检查建立基线，之后显示新增未读章节。".into());
                        continue;
                    }
                    self.book = Some(book);
                    self.replace_chapters(chapters);
                    self.selected_index = None;
                    self.clear_text();
                    self.loading = None;
                    self.error = None;
                    self.library
                        .remember(self.book.as_ref().unwrap().clone(), self.listing.clone());
                    self.library.update_catalog(
                        &self.book.as_ref().unwrap().book_id,
                        self.chapters.iter().map(|c| c.item_id.clone()).collect(),
                    );
                    self.dirty = true;
                    let read_first = std::mem::take(&mut self.read_first);
                    if let Some(position) = self.resume.take() {
                        if let Some(index) = self
                            .chapters
                            .iter()
                            .position(|c| c.item_id == position.item_id)
                        {
                            self.select_chapter(index);
                            self.restore_scroll = Some(position.scroll);
                            self.restore_anchor = position.text_anchor;
                        } else {
                            self.error = Some("上次阅读的章节已不在目录中，请重新选择。".into());
                        }
                    } else if read_first && !self.chapters.is_empty() {
                        self.select_chapter(0);
                    }
                }
                WorkerEvent::ChapterLoaded { chapter, plaintext } => {
                    if !matches!(&self.pending, Some(WorkerCommand::LoadChapter { book_id, item_id }) if self.book.as_ref().is_some_and(|b| &b.book_id == book_id) && *item_id == chapter.item_id)
                        || self
                            .selected_index
                            .and_then(|i| self.chapters.get(i))
                            .is_none_or(|c| c != &chapter)
                    {
                        continue;
                    }
                    self.plaintext = plaintext;
                    self.invalidate_chapter_find();
                    self.loading = None;
                    self.error = None;
                    self.finish_book_find_jump();
                    if self.library.settings.preload {
                        if let Some(next) =
                            self.selected_index.and_then(|i| self.chapters.get(i + 1))
                        {
                            self.worker.preload(
                                self.generation,
                                self.book.as_ref().unwrap().book_id.clone(),
                                next.item_id.clone(),
                            );
                        }
                    }
                }
                WorkerEvent::Failed { stage, message } => {
                    self.loading = None;
                    if matches!(self.pending, Some(WorkerCommand::ClearCache)) {
                        self.pending = None;
                        self.retry_target = None;
                        self.update_message = Some(message.to_string());
                    } else {
                        self.error = Some(format!("{}: {message}", stage.label()));
                    }
                }
            }
        }
    }
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.draw_qidu(ui);
    }
}
impl Drop for ReaderApp {
    fn drop(&mut self) {
        self.save_local(true);
    }
}
impl eframe::App for ReaderApp {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}

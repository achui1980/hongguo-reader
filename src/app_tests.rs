use crate::{
    app::ReaderApp,
    model::{Book, ChapterItem},
    worker::*,
};
use std::sync::mpsc;

#[test]
fn heatmap_only_end_advance_marks_read() {
    let (mut app, _commands, _) = setup();
    app.book = Some(book("100"));
    app.replace_chapters(chapters());
    app.selected_index = Some(0);
    assert!(app.advance_from_reader_end(true));
    assert!(!app.current_chapter_is_read());
    app.loading = None;
    app.selected_index = Some(0);
    assert!(!app.current_chapter_is_read());
    app.plaintext = "正文".into();
    assert!(app.advance_from_reader_end(true));
    assert!(!app.current_chapter_is_read());
    app.selected_index = Some(0);
    assert!(app.current_chapter_is_read());
}

#[test]
fn book_search_counts_available_chapters_and_finds_exact_text_in_catalog_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reader-cache.sqlite");
    let mut cache = crate::reader_cache::ReaderCache::open(&path).unwrap();
    let mut catalog = chapters();
    catalog.push(ChapterItem {
        item_id: "12".into(),
        title: "Unavailable".into(),
        chapter_index: 2,
    });
    cache.put_chapter("100", "10", "星光");
    cache.save_offline_body("100", "10", "旧城的星光").unwrap();
    cache.put_chapter("100", "11", "🌟星光");
    cache.put_chapter("101", "12", "星光");

    let found =
        crate::app::book_find::scan_cached(&path, "100", &catalog, "星光", || false).unwrap();
    assert_eq!((found.scanned, found.total), (2, 3));
    assert_eq!(
        found
            .hits
            .iter()
            .map(|hit| (hit.index, hit.start))
            .collect::<Vec<_>>(),
        vec![(0, 9), (1, 4)]
    );
}

fn book(id: &str) -> Book {
    Book {
        book_id: id.into(),
        title: "Test book".into(),
        author: "Author".into(),
    }
}
fn chapters() -> Vec<ChapterItem> {
    (0..2)
        .map(|i| ChapterItem {
            item_id: format!("{}", i + 10),
            title: format!("Chapter {i}"),
            chapter_index: i,
        })
        .collect()
}
fn setup() -> (
    ReaderApp,
    mpsc::Receiver<WorkerRequest>,
    mpsc::SyncSender<WorkerResult>,
) {
    let (tx, commands) = mpsc::sync_channel(8);
    let (events, rx) = mpsc::sync_channel(8);
    (
        ReaderApp::new(WorkerHandle::from_channels(tx, rx)),
        commands,
        events,
    )
}

#[test]
fn saved_reading_resumes_matching_chapter_after_catalog_reload() {
    let (app, commands, events) = setup();
    let mut library = crate::library::Library::default();
    library.remember(book("100"), None);
    library.set_position(
        "100",
        crate::library::ReadingPosition {
            item_id: "11".into(),
            chapter_title: "Chapter 1".into(),
            scroll: 240.0,
            text_anchor: None,
        },
    );
    let mut app = app.with_library(library);
    app.resume_book("100");
    let request = commands.try_recv().unwrap();
    events
        .send(WorkerResult {
            generation: request.generation,
            event: WorkerEvent::BookLoaded {
                book: book("100"),
                chapters: chapters(),
            },
        })
        .unwrap();
    app.poll();
    assert!(matches!(commands.try_recv().unwrap().command,
        WorkerCommand::LoadChapter { item_id, .. } if item_id == "11"));
    assert_eq!(app.selected_index, Some(1));
}

#[test]
fn bookstore_filters_cancel_stale_pages_and_return_keeps_loaded_books() {
    use crate::bookstore::BrowseQuery;
    let (mut app, commands, events) = setup();
    app.browse_more();
    let old = commands.try_recv().unwrap();
    app.change_browse(BrowseQuery {
        category_id: 6,
        ..Default::default()
    });
    let current = commands.try_recv().unwrap();
    let page = || {
        serde_json::from_value(serde_json::json!({"book_info":[{
        "book_id":"100", "book_name":"Example", "author":"Author", "genre_type":"0", "abstract":"Description"
    }], "offset":8, "has_more":true})).unwrap()
    };
    events
        .send(WorkerResult {
            generation: old.generation,
            event: WorkerEvent::BrowseLoaded {
                query: BrowseQuery::default(),
                page: page(),
            },
        })
        .unwrap();
    app.poll();
    assert!(app.browse.books.is_empty());
    events
        .send(WorkerResult {
            generation: current.generation,
            event: WorkerEvent::BrowseLoaded {
                query: app.browse.query.clone(),
                page: page(),
            },
        })
        .unwrap();
    app.poll();
    app.open_listing(0);
    assert!(
        matches!(commands.try_recv().unwrap().command, WorkerCommand::LoadBook { book_id } if book_id == "100")
    );
    app.return_to_store();
    assert_eq!(app.browse.books.len(), 1);
    assert_eq!(app.browse.query.offset, 8);
    assert_eq!(app.browse.query.category_id, 6);
    assert!(commands.try_recv().is_err());
}
fn loaded(
    app: &mut ReaderApp,
    commands: &mpsc::Receiver<WorkerRequest>,
    events: &mpsc::SyncSender<WorkerResult>,
) {
    app.book_id_input = "100".into();
    app.load_book();
    let req = commands.try_recv().unwrap();
    events
        .send(WorkerResult {
            generation: req.generation,
            event: WorkerEvent::BookLoaded {
                book: book("100"),
                chapters: chapters(),
            },
        })
        .unwrap();
    app.poll();
}

#[test]
fn old_book_and_same_book_generations_cannot_replace_new_selection() {
    let (mut app, commands, events) = setup();
    app.book_id_input = "100".into();
    app.load_book();
    let old = commands.try_recv().unwrap();
    app.book_id_input = "200".into();
    app.load_book();
    let new = commands.try_recv().unwrap();
    events
        .send(WorkerResult {
            generation: old.generation,
            event: WorkerEvent::BookLoaded {
                book: book("100"),
                chapters: chapters(),
            },
        })
        .unwrap();
    app.poll();
    assert!(app.book.is_none());
    assert!(app.loading.is_some());
    events
        .send(WorkerResult {
            generation: new.generation,
            event: WorkerEvent::BookLoaded {
                book: book("200"),
                chapters: chapters(),
            },
        })
        .unwrap();
    app.poll();
    assert_eq!(app.book.as_ref().unwrap().book_id, "200");
    app.load_book();
    let reload = commands.try_recv().unwrap();
    events
        .send(WorkerResult {
            generation: new.generation,
            event: WorkerEvent::Failed {
                stage: Stage::Catalog,
                message: WorkerError::Unavailable,
            },
        })
        .unwrap();
    app.poll();
    assert!(app.error.is_none());
    assert!(reload.generation > new.generation);
}

#[test]
fn chapter_races_errors_retry_and_navigation_preserve_book() {
    let (mut app, commands, events) = setup();
    loaded(&mut app, &commands, &events);
    assert!(!app.can_navigate(Direction::Previous));
    assert!(!app.can_navigate(Direction::Next));
    app.select_chapter(0);
    let old = commands.try_recv().unwrap();
    app.select_chapter(1);
    let new = commands.try_recv().unwrap();
    events
        .send(WorkerResult {
            generation: old.generation,
            event: WorkerEvent::ChapterLoaded {
                chapter: chapters().remove(0),
                plaintext: "old".into(),
            },
        })
        .unwrap();
    app.poll();
    assert!(app.plaintext.is_empty());
    assert_eq!(app.selected_index, Some(1));
    events
        .send(WorkerResult {
            generation: new.generation,
            event: WorkerEvent::Failed {
                stage: Stage::Chapter,
                message: WorkerError::Api(crate::api::ApiError::Timeout),
            },
        })
        .unwrap();
    app.poll();
    assert_eq!(app.book.as_ref().unwrap().book_id, "100");
    assert!(app.loading.is_none());
    assert!(app.error.is_some());
    assert!(!app.can_navigate(Direction::Next));
    assert!(app.can_navigate(Direction::Previous));
    app.retry();
    let retry = commands.try_recv().unwrap();
    assert!(matches!(retry.command, WorkerCommand::Retry));
    events
        .send(WorkerResult {
            generation: retry.generation,
            event: WorkerEvent::ChapterLoaded {
                chapter: chapters().remove(1),
                plaintext: "new".into(),
            },
        })
        .unwrap();
    app.poll();
    assert_eq!(app.plaintext, "new");
    assert!(app.error.is_none());
    app.navigate(Direction::Next);
    assert!(commands.try_recv().is_err());
    app.navigate(Direction::Previous);
    assert!(matches!(
        commands.try_recv().unwrap().command,
        WorkerCommand::LoadAdjacentChapter {
            direction: Direction::Previous
        }
    ));
    assert_eq!(app.selected_index, Some(0));
}

#[test]
fn disconnected_or_full_channel_never_leaves_ui_loading() {
    let (mut app, commands, _) = setup();
    app.book_id_input = "100".into();
    for _ in 0..9 {
        app.load_book();
    }
    assert!(app.loading.is_none());
    assert!(app.error.is_some());
    drop(commands);
    app.load_book();
    assert!(app.loading.is_none());
    assert!(app.error.is_some());
}

#[test]
fn invalid_id_and_wrong_payload_do_not_publish_content() {
    let (mut app, commands, events) = setup();
    app.book_id_input = "https://invalid/secret".into();
    app.load_book();
    assert!(commands.try_recv().is_err());
    assert!(app.error.is_some());
    app.book_id_input = "100".into();
    app.load_book();
    let req = commands.try_recv().unwrap();
    events
        .send(WorkerResult {
            generation: req.generation,
            event: WorkerEvent::BookLoaded {
                book: book("200"),
                chapters: chapters(),
            },
        })
        .unwrap();
    app.poll();
    assert!(app.book.is_none());
}

#[test]
fn invalid_new_request_cancels_inflight_result_and_cannot_retry_prior_book() {
    let (mut app, commands, events) = setup();
    app.book_id_input = "100".into();
    app.load_book();
    let old = commands.try_recv().unwrap();
    app.book_id_input = "bad".into();
    app.load_book();
    events
        .send(WorkerResult {
            generation: old.generation,
            event: WorkerEvent::BookLoaded {
                book: book("100"),
                chapters: chapters(),
            },
        })
        .unwrap();
    app.poll();
    assert!(app.book.is_none());
    assert!(app.loading.is_none());
    app.retry();
    assert!(commands.try_recv().is_err());
}

#[test]
fn bookstore_draw_starts_one_request_and_handles_minimum_window() {
    let (mut app, commands, events) = setup();
    let ctx = eframe::egui::Context::default();
    for size in [[1120.0, 780.0], [760.0, 480.0]] {
        let mut output = ctx.run_ui(
            eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    size.into(),
                )),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
        if size[0] == 1120.0 {
            let request = commands.try_recv().unwrap();
            assert!(matches!(request.command, WorkerCommand::Browse { .. }));
            let page = serde_json::from_value(serde_json::json!({"book_info":[{
                "book_id":"100", "book_name":"中文示例书籍", "author":"示例作者", "genre_type":"0"
            }], "offset":8, "has_more":true}))
            .unwrap();
            events
                .send(WorkerResult {
                    generation: request.generation,
                    event: WorkerEvent::BrowseLoaded {
                        query: app.browse.query.clone(),
                        page,
                    },
                })
                .unwrap();
        }
    }
    assert_eq!(app.browse.books.len(), 1);
    assert!(commands.try_recv().is_err());
}

#[test]
fn detail_two_columns_keep_large_catalog_virtualized_at_minimum_window() {
    let (mut app, commands, events) = setup();
    loaded(&mut app, &commands, &events);
    app.replace_chapters(
        (0..10_000)
            .map(|i| ChapterItem {
                item_id: format!("{}", i + 10),
                title: format!("第 {i} 章 {}", "很长的章节标题".repeat(15)),
                chapter_index: i,
            })
            .collect(),
    );
    let ctx = eframe::egui::Context::default();
    for width in [760.0, 1120.0] {
        let mut output = ctx.run_ui(
            eframe::egui::RawInput {
                screen_rect: Some(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::vec2(width, 480.0),
                )),
                ..Default::default()
            },
            |ui| app.draw(ui),
        );
        assert!(!output.shapes.is_empty());
        assert!(output.shapes.len() < 1000, "offscreen catalog was laid out");
        output.textures_delta.clear();
    }
    assert!(commands.try_recv().is_err());
}

#[test]
fn native_ui_draws_large_unicode_chapter_without_laying_out_entire_body() {
    let (mut app, commands, events) = setup();
    loaded(&mut app, &commands, &events);
    app.select_chapter(0);
    let request = commands.try_recv().unwrap();
    events
        .send(WorkerResult {
            generation: request.generation,
            event: WorkerEvent::ChapterLoaded {
                chapter: chapters().remove(0),
                plaintext: "中文 paragraph\n\n".repeat(100_000),
            },
        })
        .unwrap();
    let ctx = eframe::egui::Context::default();
    let start = std::time::Instant::now();
    let mut output = ctx.run_ui(
        eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1120.0, 780.0),
            )),
            ..Default::default()
        },
        |ui| {
            app.draw(ui);
        },
    );
    assert!(start.elapsed() < std::time::Duration::from_secs(3));
    assert!(
        output.shapes.len() < 1000,
        "offscreen chapter text was laid out"
    );
    assert!(app.plaintext.starts_with("中文 paragraph"));
    assert!(
        commands.try_recv().is_err(),
        "drawing the reader must not start a bookstore request"
    );
    output.textures_delta.clear();
}
#[test]
fn weekly_programmatic_scroll_and_refocus_do_not_activate() {
    use crate::reading_stats::Sample;
    let (mut app, _, _) = setup();
    app.book = Some(book("100"));
    app.replace_chapters(chapters());
    app.selected_index = Some(0);
    let start = Sample::now();
    let at = |s| Sample {
        mono: start.mono + std::time::Duration::from_secs(s),
        utc: start.utc + chrono::TimeDelta::seconds(s as i64),
    };
    app.observe_reader_body(at(0), true, true, false);
    app.observe_reader_body(at(1), true, false, false);
    app.observe_reader_body(at(2), true, true, false);
    app.observe_reader_body(at(3), true, true, true);
    app.observe_reader_body(at(4), false, true, false);
    app.observe_reader_body(at(5), true, true, false);
    app.advance_reading_stats(at(6), None);
    let date = start.utc.with_timezone(&chrono::Local).date_naive();
    assert_eq!(app.reading_report_for_test(date).totals.reading_ms, 3000);
}
#[test]
fn weekly_report_duration_labels() {
    use crate::app::reading_report::format_duration;
    assert_eq!(format_duration(0), "0 分钟");
    assert_eq!(format_duration(1), "不到 1 分钟");
    assert_eq!(format_duration(60_000), "1 分钟");
    assert_eq!(format_duration(3_900_000), "1 小时 5 分钟");
}

use crate::{
    app::ReaderApp,
    model::{Book, ChapterItem},
    worker::*,
};
use std::sync::mpsc;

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
    output.textures_delta.clear();
}

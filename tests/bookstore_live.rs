//! Opt-in bookstore acceptance; use an isolated copy of the runtime.
use hongguo_reader_demo::{
    bookstore::{BrowsePage, BrowseQuery},
    worker::{WorkerCommand, WorkerEvent, WorkerHandle, WorkerRequest},
};
use std::time::{Duration, Instant};

fn browse(worker: &WorkerHandle, generation: u64, query: &BrowseQuery) -> BrowsePage {
    worker
        .enqueue(WorkerRequest {
            generation,
            command: WorkerCommand::Browse {
                query: query.clone(),
            },
            retry_target: None,
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        assert!(Instant::now() < deadline, "bookstore request timed out");
        match worker.try_recv() {
            Ok(result) => match result.event {
                WorkerEvent::Progress { .. } | WorkerEvent::BrowsePartial { .. } => {}
                WorkerEvent::Failed { stage, message } => panic!("{}: {message}", stage.label()),
                WorkerEvent::BrowseLoaded {
                    query: returned,
                    page,
                } => {
                    assert_eq!(&returned, query);
                    page.validate(query).unwrap();
                    return page;
                }
                _ => panic!("unexpected bookstore event"),
            },
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => panic!("bookstore worker disconnected"),
        }
    }
}

#[test]
#[ignore = "requires isolated runtime assets and performs live bookstore GETs"]
fn default_bookstore_loads_and_preserves_pagination() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    let query = BrowseQuery::default();
    let first = browse(&worker, 1, &query);
    assert!(!first.books.is_empty());
    assert!(first.has_more);
    let next = BrowseQuery {
        offset: first.offset,
        ..query
    };
    let second = browse(&worker, 2, &next);
    assert!(!second.books.is_empty());
    assert!(second.offset > first.offset);
    println!("Default bookstore and continuation verified (book data not logged)");
}

#[test]
#[ignore = "requires isolated runtime assets and performs live category GETs"]
fn individual_hot_categories_load() {
    for category_id in [512, 1141] {
        let worker = WorkerHandle::start(eframe::egui::Context::default());
        let query = BrowseQuery {
            category_id,
            ..Default::default()
        };
        let page = browse(&worker, 1, &query);
        assert!(!page.books.is_empty());
    }
}

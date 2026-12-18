//! Opt-in acceptance for the production chapter backend used by the desktop app.
use hongguo_reader_demo::worker::{WorkerCommand, WorkerEvent, WorkerHandle, WorkerRequest};
use std::time::{Duration, Instant};

fn receive(worker: &WorkerHandle) -> WorkerEvent {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        assert!(Instant::now() < deadline, "reader request timed out");
        match worker.try_recv() {
            Ok(result) => match result.event {
                WorkerEvent::Progress { .. } => {}
                WorkerEvent::Failed { stage, message } => panic!("{}: {message}", stage.label()),
                event => return event,
            },
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => panic!("reader worker disconnected"),
        }
    }
}

fn enqueue(worker: &WorkerHandle, generation: u64, command: WorkerCommand) {
    worker
        .enqueue(WorkerRequest {
            generation,
            command,
            retry_target: None,
        })
        .unwrap();
}

#[test]
#[ignore = "requires provisioned runtime assets and performs live chapter requests"]
fn desktop_worker_switches_chapters_and_reopens() {
    let book_id = "6796531601942514691";
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    enqueue(
        &worker,
        1,
        WorkerCommand::LoadBook {
            book_id: book_id.into(),
        },
    );
    let WorkerEvent::BookLoaded { chapters, .. } = receive(&worker) else {
        panic!("expected a loaded catalog");
    };
    assert!(chapters.len() >= 2);
    let items = [chapters[0].item_id.clone(), chapters[1].item_id.clone()];
    assert_ne!(items[0], items[1]);
    let mut texts = Vec::new();
    for (index, item_id) in items.iter().enumerate() {
        enqueue(
            &worker,
            index as u64 + 2,
            WorkerCommand::LoadChapter {
                book_id: book_id.into(),
                item_id: item_id.clone(),
            },
        );
        let WorkerEvent::ChapterLoaded { chapter, plaintext } = receive(&worker) else {
            panic!("expected chapter plaintext");
        };
        assert_eq!(chapter.item_id, *item_id);
        assert!(plaintext.trim().chars().count() > 20);
        texts.push(plaintext);
    }
    assert_ne!(texts[0], texts[1]);
    drop(worker);
    // start(), unlike start_with_cache(), has no disk chapter cache.
    let reopened = WorkerHandle::start(eframe::egui::Context::default());
    enqueue(&reopened, 1, WorkerCommand::LoadBook { book_id: book_id.into() });
    let WorkerEvent::BookLoaded { chapters, .. } = receive(&reopened) else {
        panic!("expected catalog after reopening");
    };
    assert!(chapters.iter().any(|chapter| chapter.item_id == items[1]));
    enqueue(
        &reopened,
        2,
        WorkerCommand::LoadChapter {
            book_id: book_id.into(),
            item_id: items[1].clone(),
        },
    );
    let WorkerEvent::ChapterLoaded { chapter, plaintext } = receive(&reopened) else {
        panic!("expected chapter after reopening");
    };
    assert_eq!(chapter.item_id, items[1]);
    assert_eq!(plaintext, texts[1]);
    println!(
        "Two distinct chapters decrypted; a fresh worker fetched the second again (content not logged)"
    );
}

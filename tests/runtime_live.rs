//! Opt-in live acceptance using the same environment/configuration as the app.
use hongguo_reader_demo::worker::{WorkerCommand, WorkerEvent, WorkerHandle, WorkerRequest};
use std::time::{Duration, Instant};

fn receive(worker: &WorkerHandle) -> WorkerEvent {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        assert!(Instant::now() < deadline, "worker request timed out");
        match worker.try_recv() {
            Ok(result) => match result.event {
                WorkerEvent::Progress { .. } => {}
                WorkerEvent::Failed { stage, message } => panic!("{}: {message}", stage.label()),
                event => return event,
            },
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(_) => panic!("reader worker disconnected"),
        }
    }
}

#[test]
#[ignore = "requires provisioned private runtime and performs live book/chapter GETs"]
fn jiang_daren_opens_first_chapter() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    let send = |generation, command| {
        worker
            .enqueue(WorkerRequest {
                generation,
                command,
                retry_target: None,
            })
            .unwrap();
    };
    send(
        1,
        WorkerCommand::Search {
            query: "那妖魔是姜大人".into(),
        },
    );
    let WorkerEvent::SearchLoaded { page, .. } = receive(&worker) else {
        panic!("expected search results")
    };
    let book_id = page
        .books
        .iter()
        .find(|entry| entry.book.title.contains("那妖魔是姜大人"))
        .expect("target book should be found")
        .book
        .book_id
        .clone();
    send(
        2,
        WorkerCommand::LoadBook {
            book_id: book_id.clone(),
        },
    );
    let WorkerEvent::BookLoaded { chapters, .. } = receive(&worker) else {
        panic!("expected book catalog")
    };
    let item_id = chapters.first().expect("nonempty catalog").item_id.clone();
    send(3, WorkerCommand::LoadChapter { book_id, item_id });
    let WorkerEvent::ChapterLoaded { plaintext, .. } = receive(&worker) else {
        panic!("expected chapter")
    };
    assert!(!plaintext.trim().is_empty());
}

#[test]
#[ignore = "requires private runtime assets and performs paginated live search"]
fn search_pagination_filters_non_novels() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    let mut offset = 0;
    let mut session = String::new();
    for generation in 1..=2 {
        let command = if generation == 1 {
            WorkerCommand::Search {
                query: "修仙".into(),
            }
        } else {
            WorkerCommand::SearchMore {
                query: "修仙".into(),
                offset,
                search_id: session,
            }
        };
        worker
            .enqueue(WorkerRequest {
                generation,
                command,
                retry_target: None,
            })
            .unwrap();
        let WorkerEvent::SearchLoaded { page, .. } = receive(&worker) else {
            panic!("expected search page")
        };
        assert!(page.raw_count > 0);
        assert!(!page.books.is_empty());
        offset += page.raw_count;
        session = page.search_id;
    }
}

#[test]
#[ignore = "requires private runtime assets and performs live search requests"]
fn search_by_title_and_author() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    for (generation, query) in ["都市之流氓修仙", "柳江南"].into_iter().enumerate() {
        worker
            .enqueue(WorkerRequest {
                generation: generation as u64 + 1,
                command: WorkerCommand::Search {
                    query: query.into(),
                },
                retry_target: None,
            })
            .unwrap();
        let WorkerEvent::SearchLoaded {
            query: actual,
            page,
        } = receive(&worker)
        else {
            panic!("expected search results")
        };
        assert_eq!(actual, query);
        assert!(
            page.books
                .iter()
                .any(|b| b.book.book_id == "6796531601942514691")
        );
    }
}

#[test]
#[ignore = "requires private runtime assets and performs live browse/book/chapter requests"]
fn bookstore_two_pages_to_decrypted_chapter() {
    use hongguo_reader_demo::bookstore::BrowseQuery;
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    let send = |generation, command| {
        worker
            .enqueue(WorkerRequest {
                generation,
                command,
                retry_target: None,
            })
            .unwrap()
    };
    let first_query = BrowseQuery {
        category_id: 6,
        ..Default::default()
    };
    send(
        1,
        WorkerCommand::Browse {
            query: first_query.clone(),
        },
    );
    let WorkerEvent::BrowseLoaded { query, page: first } = receive(&worker) else {
        panic!("expected browse page")
    };
    assert_eq!(query, first_query);
    assert_eq!(first.books.len(), 8);
    assert!(first.has_more);
    let listing = &first.books[0];
    assert!(!listing.category.trim().is_empty());
    assert!(listing.read_count.parse::<u64>().is_ok());
    let context = eframe::egui::Context::default();
    let mut covers = hongguo_reader_demo::covers::Covers::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(texture) = covers.texture(&context, &listing.thumb_url) {
            assert!(texture.size()[0] > 0 && texture.size()[1] > 0);
            break;
        }
        assert!(Instant::now() < deadline, "live cover load timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
    let second_query = BrowseQuery {
        offset: first.offset,
        ..first_query
    };
    send(
        2,
        WorkerCommand::Browse {
            query: second_query.clone(),
        },
    );
    let WorkerEvent::BrowseLoaded {
        query,
        page: second,
    } = receive(&worker)
    else {
        panic!("expected next page")
    };
    assert_eq!(query, second_query);
    assert!(!second.books.is_empty());
    assert!(second.offset > first.offset);
    assert!(
        second
            .books
            .iter()
            .all(|b| first.books.iter().all(|a| a.book.book_id != b.book.book_id))
    );
    let book_id = first.books[0].book.book_id.clone();
    send(
        3,
        WorkerCommand::LoadBook {
            book_id: book_id.clone(),
        },
    );
    let WorkerEvent::BookLoaded { book, chapters } = receive(&worker) else {
        panic!("expected detail/catalog")
    };
    assert_eq!(book.book_id, book_id);
    let item_id = chapters
        .first()
        .expect("catalog must not be empty")
        .item_id
        .clone();
    send(
        4,
        WorkerCommand::LoadChapter {
            book_id,
            item_id: item_id.clone(),
        },
    );
    let WorkerEvent::ChapterLoaded { chapter, plaintext } = receive(&worker) else {
        panic!("expected decrypted chapter")
    };
    assert_eq!(chapter.item_id, item_id);
    assert!(!plaintext.trim().is_empty());
    println!(
        "Verified two distinct bookstore pages, book detail/catalog and decrypted chapter (content not logged)"
    );
}

#[test]
#[ignore = "requires provisioned private runtime and performs cross-category GETs"]
fn hot_browse_categories_are_available() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    let mut failures = Vec::new();
    for (generation, (category_id, name)) in hongguo_reader_demo::bookstore::CATEGORIES
        .iter()
        .enumerate()
    {
        if [512, 1141].contains(category_id) {
            continue;
        }
        println!("Checking hot category {category_id} ({name})");
        worker
            .enqueue(WorkerRequest {
                generation: generation as u64 + 1,
                command: WorkerCommand::Browse {
                    query: hongguo_reader_demo::bookstore::BrowseQuery {
                        category_id: *category_id,
                        ..Default::default()
                    },
                },
                retry_target: None,
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            assert!(Instant::now() < deadline, "category request timed out");
            match worker.try_recv() {
                Ok(result) => match result.event {
                    WorkerEvent::Progress { .. } => {}
                    WorkerEvent::BrowseLoaded { .. } => break,
                    WorkerEvent::Failed { message, .. } => {
                        println!("Category {category_id}: {message}");
                        failures.push(*category_id);
                        break;
                    }
                    _ => panic!("expected browse result"),
                },
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => panic!("reader worker disconnected"),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "unavailable hot categories: {failures:?}"
    );
}

#[test]
#[ignore = "requires provisioned private runtime and performs cross-category GETs"]
fn all_hot_browse_aggregates_real_novel_pages() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    let mut query = hongguo_reader_demo::bookstore::BrowseQuery::default();
    let mut state = hongguo_reader_demo::bookstore::BrowseState::default();
    for generation in 1..=2 {
        worker
            .enqueue(WorkerRequest {
                generation,
                command: WorkerCommand::Browse {
                    query: query.clone(),
                },
                retry_target: None,
            })
            .unwrap();
        let WorkerEvent::BrowseLoaded {
            query: returned,
            page,
        } = receive(&worker)
        else {
            panic!("expected aggregated page")
        };
        assert_eq!(returned, query);
        assert!(!page.books.is_empty());
        assert!(page.books.len() <= hongguo_reader_demo::bookstore::CATEGORIES.len() * 8);
        state.apply(&query, page).unwrap();
        query = state.next_query().expect("categories have further pages");
    }
    assert!(state.books.len() > 8);
}

#[test]
#[ignore = "requires provisioned private runtime assets and performs live book GETs"]
fn default_runtime_loads_book_detail_and_catalog() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    for (generation, book_id) in ["7520196476979399705", "6796531601942514691"]
        .into_iter()
        .enumerate()
    {
        worker
            .enqueue(WorkerRequest {
                generation: generation as u64 + 1,
                command: WorkerCommand::LoadBook {
                    book_id: book_id.into(),
                },
                retry_target: None,
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            assert!(Instant::now() < deadline, "book load timed out");
            match worker.try_recv() {
                Ok(result) => match result.event {
                    WorkerEvent::BookLoaded { book, chapters } => {
                        assert_eq!(book.book_id, book_id);
                        assert!(!chapters.is_empty());
                        println!("Loaded book {book_id}: {} chapters", chapters.len());
                        break;
                    }
                    WorkerEvent::Failed { stage, message } => {
                        panic!("{}: {message}", stage.label());
                    }
                    _ => {}
                },
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => panic!("reader worker disconnected"),
            }
        }
    }
}

#[test]
#[ignore = "requires provisioned private runtime assets and performs live chapter requests"]
fn default_runtime_decrypts_first_chapter() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    let book_id = "6796531601942514691";
    worker
        .enqueue(WorkerRequest {
            generation: 1,
            command: WorkerCommand::LoadBook {
                book_id: book_id.into(),
            },
            retry_target: None,
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut requested_item = None;
    loop {
        assert!(Instant::now() < deadline, "chapter load timed out");
        match worker.try_recv() {
            Ok(result) => match result.event {
                WorkerEvent::BookLoaded { chapters, .. } => {
                    let item_id = chapters.first().expect("book has chapters").item_id.clone();
                    worker
                        .enqueue(WorkerRequest {
                            generation: 2,
                            command: WorkerCommand::LoadChapter {
                                book_id: book_id.into(),
                                item_id: item_id.clone(),
                            },
                            retry_target: None,
                        })
                        .unwrap();
                    requested_item = Some(item_id);
                }
                WorkerEvent::ChapterLoaded { chapter, plaintext } => {
                    assert_eq!(Some(chapter.item_id), requested_item);
                    assert!(!plaintext.trim().is_empty(), "chapter plaintext is empty");
                    println!("First chapter decrypted successfully (content not logged)");
                    break;
                }
                WorkerEvent::Failed { stage, message } => {
                    panic!("{}: {message}", stage.label());
                }
                _ => {}
            },
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => panic!("reader worker disconnected"),
        }
    }
}
#[test]
#[ignore = "requires configured local signer and network"]
fn trends_load_and_selected_keyword_searches() {
    let worker = WorkerHandle::start(eframe::egui::Context::default());
    worker
        .enqueue(WorkerRequest {
            generation: 1,
            command: WorkerCommand::LoadTrends,
            retry_target: None,
        })
        .unwrap();
    let keyword = loop {
        if let WorkerEvent::TrendsLoaded { cells } = receive(&worker) {
            let cell = cells
                .iter()
                .find(|c| c.title == "番茄热搜榜")
                .expect("named trend cell");
            assert!(!cell.entries.is_empty());
            break cell.entries[0].keyword.clone();
        }
    };
    assert!(!keyword.trim().is_empty());
    worker
        .enqueue(WorkerRequest {
            generation: 2,
            command: WorkerCommand::Search {
                query: keyword.clone(),
            },
            retry_target: None,
        })
        .unwrap();
    loop {
        if let WorkerEvent::SearchLoaded { query, .. } = receive(&worker) {
            assert_eq!(query, keyword);
            break;
        }
    }
}

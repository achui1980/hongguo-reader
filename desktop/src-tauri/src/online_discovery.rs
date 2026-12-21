use super::*;
use hongguo_reader_demo::bookstore::{BrowseQuery, CATEGORIES};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryQuery {
    category_id: u64,
    #[serde(default)]
    sub_category_id: u64,
    completed: bool,
    hot: bool,
    offset: u64,
    #[serde(default)]
    book_status: Option<u8>,
    #[serde(default)]
    sort_by: Option<u8>,
    #[serde(default)]
    word_type: u8,
}

impl DiscoveryQuery {
    pub fn into_browse(self) -> BrowseQuery {
        BrowseQuery {
            category_id: self.category_id,
            sub_category_id: self.sub_category_id,
            completed: self.completed,
            hot: self.hot,
            offset: self.offset,
            book_status: self.book_status,
            sort_by: self.sort_by,
            word_type: self.word_type,
        }
    }

    pub fn from_browse(query: &BrowseQuery) -> Self {
        Self {
            category_id: query.category_id,
            sub_category_id: query.sub_category_id,
            completed: query.effective_book_status() == 0,
            hot: query.effective_sort_by() == 24,
            offset: query.offset,
            book_status: query.book_status,
            sort_by: query.sort_by,
            word_type: query.word_type,
        }
    }
}

#[derive(Serialize)]
pub struct DiscoveryPage {
    query: DiscoveryQuery,
    books: Vec<OnlineCard>,
    next_offset: u64,
    has_more: bool,
    sub_categories: Vec<hongguo_reader_demo::bookstore::SubCategory>,
}
#[derive(Serialize)]
pub struct DiscoveryProgress {
    query: DiscoveryQuery,
    books: Vec<OnlineCard>,
    completed: usize,
    total: usize,
}

#[derive(Serialize)]
pub struct TrendGroup {
    title: String,
    entries: Vec<TrendKeyword>,
}

#[derive(Serialize)]
pub struct TrendKeyword {
    keyword: String,
    heat: String,
}

#[derive(Serialize)]
pub struct DiscoveryCategory {
    id: u64,
    label: &'static str,
}

#[tauri::command]
pub fn online_discovery_options() -> Vec<DiscoveryCategory> {
    std::iter::once((0, "全部"))
        .chain(CATEGORIES.iter().copied())
        .map(|(id, label)| DiscoveryCategory { id, label })
        .collect()
}

impl PreviewLibrary {
    #[cfg(test)]
    pub fn online_browse(&self, input: DiscoveryQuery) -> Result<DiscoveryPage, String> {
        self.online_browse_progress(input, &|_| Ok(()))
    }

    fn online_browse_progress(
        &self,
        input: DiscoveryQuery,
        progress: &dyn Fn(DiscoveryProgress) -> Result<(), String>,
    ) -> Result<DiscoveryPage, String> {
        let query = input.into_browse();
        query.validate().map_err(|_| "无效的书城分类")?;
        if query.offset >= 10_000 {
            return Err("已到达书城分页上限".into());
        }
        let completed_so_far = std::cell::Cell::new(0);
        let event = self.with_online_worker_lock(|worker| {
            worker.request_stream(
                WorkerCommand::Browse {
                    query: query.clone(),
                },
                WORKER_TIMEOUT,
                &|event| {
                    let WorkerEvent::BrowsePartial {
                        query: returned,
                        books,
                        completed,
                        total,
                    } = event
                    else {
                        return Ok(());
                    };
                    if query.category_id != 0
                        || returned != query
                        || completed <= completed_so_far.get()
                        || completed > total
                        || total > CATEGORIES.len()
                        || books.len() > total * 8
                        || books.iter().any(|item| !positive_id(&item.book.book_id))
                    {
                        return Err("书城汇总进度异常".into());
                    }
                    completed_so_far.set(completed);
                    let cards = {
                        let mut memory = self
                            .online
                            .memory
                            .lock()
                            .map_err(|_| "无法访问在线阅读会话")?;
                        let cards = books.iter().map(card).collect();
                        for item in books {
                            memory.listings.insert(item.book.book_id.clone(), item);
                        }
                        cards
                    };
                    progress(DiscoveryProgress {
                        query: DiscoveryQuery::from_browse(&returned),
                        books: cards,
                        completed,
                        total,
                    })
                },
            )
        })?;
        let WorkerEvent::BrowseLoaded {
            query: returned,
            page,
        } = event
        else {
            return Err("书城响应异常".into());
        };
        if returned != query {
            return Err("书城筛选条件已变化，请重新加载".into());
        }
        page.validate(&query).map_err(|_| "无效的书城分页响应")?;
        let mut memory = self
            .online
            .memory
            .lock()
            .map_err(|_| "无法访问在线阅读会话")?;
        let mut seen = HashSet::new();
        let mut books = Vec::new();
        for item in page.books {
            if seen.insert(item.book.book_id.clone()) {
                books.push(card(&item));
                memory.listings.insert(item.book.book_id.clone(), item);
            }
        }
        Ok(DiscoveryPage {
            query: DiscoveryQuery::from_browse(&returned),
            books,
            next_offset: page.offset,
            has_more: page.has_more && page.offset < 10_000,
            sub_categories: page.sub_categories,
        })
    }

    pub fn online_trends(&self) -> Result<Vec<TrendGroup>, String> {
        let event =
            self.with_online_worker_lock(|worker| worker.request(WorkerCommand::LoadTrends))?;
        let WorkerEvent::TrendsLoaded { cells } = event else {
            return Err("热搜响应异常".into());
        };
        Ok(cells
            .into_iter()
            .map(|cell| TrendGroup {
                title: cell.title,
                entries: cell
                    .entries
                    .into_iter()
                    .map(|entry| TrendKeyword {
                        keyword: entry.keyword,
                        heat: entry.heat,
                    })
                    .collect(),
            })
            .collect())
    }
}

#[tauri::command]
pub async fn online_browse(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    query: DiscoveryQuery,
    on_progress: tauri::ipc::Channel<DiscoveryProgress>,
) -> Result<DiscoveryPage, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.online_browse_progress(query, &|event| {
            on_progress.send(event).map_err(|error| error.to_string())?;
            Ok(())
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn online_trends(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
) -> Result<Vec<TrendGroup>, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.online_trends())
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires isolated runtime assets and performs live aggregate discovery"]
    fn live_aggregate_progress_arrives_before_completion() {
        let root = std::path::PathBuf::from(
            std::env::var_os("QIDU_PREVIEW_LIBRARY_DIR").expect("isolated runtime copy"),
        );
        let root = root.canonicalize().unwrap();
        assert_ne!(
            hongguo_reader_demo::library::data_root().and_then(|path| path.canonicalize().ok()),
            Some(root.clone())
        );
        if let Some(home) = std::env::var_os("HOME") {
            assert_ne!(
                std::path::PathBuf::from(home)
                    .join("Library/Application Support/hongguo-reader-demo")
                    .canonicalize()
                    .ok(),
                Some(root.clone())
            );
        }
        let before = std::fs::read(root.join("library.json")).unwrap();
        let library = PreviewLibrary::open(Some(&root), &[]).unwrap();
        let started = Instant::now();
        let first = std::cell::Cell::new(None);
        let snapshots = std::cell::Cell::new(0);
        let last_ids = std::cell::RefCell::new(Vec::new());
        let page = library
            .online_browse_progress(
                DiscoveryQuery {
                    category_id: 0,
                    sub_category_id: 0,
                    completed: false,
                    hot: true,
                    offset: 0,
                    ..Default::default()
                },
                &|snapshot| {
                    if first.get().is_none() && !snapshot.books.is_empty() {
                        first.set(Some(started.elapsed()));
                    }
                    snapshots.set(snapshots.get() + 1);
                    *last_ids.borrow_mut() =
                        snapshot.books.into_iter().map(|book| book.id).collect();
                    Ok(())
                },
            )
            .unwrap();
        let total = started.elapsed();
        assert!(first.get().unwrap() < total);
        assert!(snapshots.get() > 1);
        assert_eq!(
            *last_ids.borrow(),
            page.books
                .into_iter()
                .map(|book| book.id)
                .collect::<Vec<_>>()
        );
        assert_eq!(std::fs::read(root.join("library.json")).unwrap(), before);
        println!(
            "first_visible_ms={} complete_ms={} snapshots={}",
            first.get().unwrap().as_millis(),
            total.as_millis(),
            snapshots.get()
        );
    }
    #[test]
    fn rejected_progress_abandons_its_generation_before_returning_to_the_caller() {
        use hongguo_reader_demo::worker::{WorkerRequest, WorkerResult};
        use std::{sync::mpsc, thread};
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        let mut worker = OnlineWorker::from_worker(WorkerHandle::from_channels(commands, events));
        let query = BrowseQuery::default();
        let server = thread::spawn(move || {
            let request = requests.recv_timeout(Duration::from_secs(2)).unwrap();
            results
                .send(WorkerResult {
                    generation: request.generation,
                    event: WorkerEvent::BrowsePartial {
                        query,
                        books: vec![],
                        completed: 1,
                        total: 11,
                    },
                })
                .unwrap();
        });
        assert_eq!(
            worker
                .request_stream(
                    WorkerCommand::Browse {
                        query: BrowseQuery::default()
                    },
                    Duration::from_secs(1),
                    &|_| Err("consumer closed".into())
                )
                .err()
                .as_deref(),
            Some("consumer closed")
        );
        assert_eq!(
            worker.generation, 2,
            "a failed consumer must abandon the old request generation"
        );
        server.join().unwrap();
    }
    #[test]
    fn rejected_slow_consumer_releases_an_already_blocked_event_sender() {
        use hongguo_reader_demo::worker::{WorkerRequest, WorkerResult};
        use std::{sync::mpsc, thread};
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(8);
        let (filled, ready) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let mut worker = OnlineWorker::from_worker(WorkerHandle::from_channels(commands, events));
        let server = thread::spawn(move || {
            let request = requests.recv_timeout(Duration::from_secs(2)).unwrap();
            results
                .send(WorkerResult {
                    generation: request.generation,
                    event: WorkerEvent::BrowsePartial {
                        query: BrowseQuery::default(),
                        books: vec![],
                        completed: 1,
                        total: 11,
                    },
                })
                .unwrap();
            for _ in 0..8 {
                results
                    .send(WorkerResult {
                        generation: request.generation,
                        event: WorkerEvent::Progress {
                            stage: Stage::Browse,
                        },
                    })
                    .unwrap();
            }
            filled.send(()).unwrap();
            // This send has already passed the worker generation check and is
            // blocked behind eight queued events when the consumer rejects.
            if results
                .send(WorkerResult {
                    generation: request.generation,
                    event: WorkerEvent::Progress {
                        stage: Stage::Browse,
                    },
                })
                .is_ok()
            {
                finished.send(()).unwrap();
            }
        });
        let failure = worker.request_stream(
            WorkerCommand::Browse {
                query: BrowseQuery::default(),
            },
            Duration::from_secs(2),
            &|_| {
                ready.recv_timeout(Duration::from_secs(1)).unwrap();
                Err("slow consumer rejected".into())
            },
        );
        assert!(failure.is_err());
        done.recv_timeout(Duration::from_millis(500))
            .expect("blocked send must finish without another request or worker teardown");
        server.join().unwrap();
    }
    #[test]
    fn browse_progress_reaches_consumer_before_completion_without_saving_a_cursor() {
        use hongguo_reader_demo::worker::{WorkerRequest, WorkerResult};
        use std::{cell::RefCell, sync::mpsc, thread};
        let dir = tempfile::tempdir().unwrap();
        let library = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        *library.online.worker.lock().unwrap() = Some(OnlineWorker::from_worker(
            WorkerHandle::from_channels(commands, events),
        ));
        let (release, released) = mpsc::channel();
        let server = thread::spawn(move || {
            let req = requests.recv_timeout(Duration::from_secs(3)).unwrap();
            let WorkerCommand::Browse { query } = req.command else {
                panic!("browse")
            };
            let item = serde_json::from_value(
                json!({"book_id":"101","book_name":"首批","author":"作者","genre_type":"0"}),
            )
            .unwrap();
            results
                .send(WorkerResult {
                    generation: req.generation,
                    event: WorkerEvent::BrowsePartial {
                        query: query.clone(),
                        books: vec![item],
                        completed: 1,
                        total: 11,
                    },
                })
                .unwrap();
            released
                .recv_timeout(Duration::from_secs(2))
                .expect("UI must receive partial before final event");
            results
                .send(WorkerResult {
                    generation: req.generation,
                    event: WorkerEvent::BrowseLoaded {
                        query,
                        page: BrowsePage {
                            books: vec![],
                            offset: 1,
                            has_more: false,
                            sub_categories: vec![],
                        },
                    },
                })
                .unwrap();
        });
        let seen = RefCell::new(Vec::new());
        let page = library
            .online_browse_progress(
                DiscoveryQuery {
                    category_id: 0,
                    sub_category_id: 0,
                    completed: false,
                    hot: true,
                    offset: 0,
                    ..Default::default()
                },
                &|progress| {
                    assert_eq!((progress.completed, progress.total), (1, 11));
                    assert_eq!(progress.books[0].id, "101");
                    assert!(
                        library
                            .online
                            .memory
                            .lock()
                            .unwrap()
                            .listings
                            .contains_key("101")
                    );
                    assert!(!dir.path().join("library.json").exists());
                    seen.borrow_mut().push(progress.books.len());
                    release.send(()).unwrap();
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(seen.into_inner(), [1]);
        assert!(page.books.is_empty());
        server.join().unwrap();
    }
    use hongguo_reader_demo::{
        bookstore::BrowsePage,
        worker::{Stage, WorkerError, WorkerResult},
    };
    use std::{sync::mpsc, thread};

    fn query(offset: u64) -> DiscoveryQuery {
        DiscoveryQuery {
            category_id: 10,
            sub_category_id: 538,
            completed: true,
            hot: false,
            offset,
            ..Default::default()
        }
    }

    fn listing(id: &str) -> ListingBook {
        serde_json::from_value(json!({"book_id":id,"book_name":"雾中渡口","author":"林舟","genre_type":"0","abstract":"分类介绍"})).unwrap()
    }

    #[test]
    fn browse_keeps_filters_and_server_tokens_deduplicates_and_does_not_write_library() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let original = br#"{"books":[],"custom":{"keep":true}}"#;
        std::fs::write(&path, original).unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        let server = thread::spawn(move || {
            while let Ok(request) = requests.recv_timeout(Duration::from_secs(3)) {
                let WorkerCommand::Browse { query } = request.command else {
                    panic!("expected browse")
                };
                assert_eq!(
                    (query.category_id, query.sub_category_id, query.completed, query.hot),
                    (10, 538, true, false)
                );
                let event = match query.offset {
                    0 => WorkerEvent::BrowseLoaded {
                        query,
                        page: BrowsePage {
                            books: vec![listing("100"), listing("100")],
                            offset: 8,
                            has_more: true,
                            sub_categories: vec![hongguo_reader_demo::bookstore::SubCategory { id: 538, label: "同人".into() }],
                        },
                    },
                    8 => WorkerEvent::BrowseLoaded {
                        query,
                        page: BrowsePage {
                            books: vec![listing("200")],
                            offset: 16,
                            has_more: false,
                            sub_categories: vec![],
                        },
                    },
                    16 => WorkerEvent::Failed {
                        stage: Stage::Browse,
                        message: WorkerError::Unavailable,
                    },
                    _ => panic!("unexpected offset"),
                };
                results
                    .send(WorkerResult {
                        generation: request.generation,
                        event,
                    })
                    .unwrap();
            }
        });
        let library = PreviewLibrary::with_online_worker(
            dir.path(),
            WorkerHandle::from_channels(commands, events),
        )
        .unwrap();
        let selected = query(0);
        let first = library.online_browse(selected.clone()).unwrap();
        assert_eq!(first.sub_categories[0].label, "同人");
        assert_eq!(first.books.len(), 1);
        assert_eq!((first.next_offset, first.has_more), (8, true));
        assert_eq!(first.query, query(0));
        assert_eq!(first.books[0].description, "分类介绍");
        assert_eq!(
            library.online.memory.lock().unwrap().listings["100"].description,
            "分类介绍"
        );
        let second = library.online_browse(query(8)).unwrap();
        assert_eq!(second.books[0].id, "200");
        assert!(!second.has_more);
        assert!(library.online_browse(query(16)).is_err());
        assert_eq!(std::fs::read(path).unwrap(), original);
        assert!(!dir.path().join("preview-backups").exists());
        drop(library);
        server.join().unwrap();
    }

    #[test]
    fn discovery_rejects_bad_queries_and_invalid_response_without_remembering_cards() {
        let dir = tempfile::tempdir().unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        let library = PreviewLibrary::with_online_worker(
            dir.path(),
            WorkerHandle::from_channels(commands, events),
        )
        .unwrap();
        assert!(
            library
                .online_browse(DiscoveryQuery {
                    category_id: 999,
                    ..query(0)
                })
                .is_err()
        );
        assert!(
            library
                .online_browse(DiscoveryQuery {
                    offset: u64::MAX,
                    ..query(0)
                })
                .is_err()
        );
        assert!(matches!(
            requests.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        let server = thread::spawn(move || {
            for bad_query in [false, true] {
                let request = requests.recv_timeout(Duration::from_secs(3)).unwrap();
                let WorkerCommand::Browse { mut query } = request.command else {
                    panic!("browse")
                };
                if bad_query {
                    query.hot = !query.hot;
                }
                results
                    .send(WorkerResult {
                        generation: request.generation,
                        event: WorkerEvent::BrowseLoaded {
                            query,
                            page: BrowsePage {
                                books: vec![listing("100")],
                                offset: 0,
                                has_more: true,
                                sub_categories: vec![],
                            },
                        },
                    })
                    .unwrap();
            }
        });
        assert!(library.online_browse(query(0)).is_err());
        assert!(library.online_browse(query(0)).is_err());
        assert!(library.online.memory.lock().unwrap().listings.is_empty());
        let absent = PreviewLibrary::open(None, &[]).unwrap();
        assert!(absent.online_browse(query(0)).is_err());
        assert!(absent.online_trends().is_err());
        server.join().unwrap();
    }

    #[test]
    fn discovery_query_roundtrips_and_validates_extended_filters_with_serde_defaults() {
        let legacy: DiscoveryQuery = serde_json::from_value(json!({
            "category_id": 10,
            "completed": true,
            "hot": false,
            "offset": 0
        }))
        .unwrap();
        assert_eq!(
            (legacy.sub_category_id, legacy.book_status, legacy.sort_by, legacy.word_type),
            (0, None, None, 0)
        );
        assert_eq!(DiscoveryQuery::from_browse(&legacy.clone().into_browse()), legacy);

        let dir = tempfile::tempdir().unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        let server = thread::spawn(move || {
            let request = requests.recv_timeout(Duration::from_secs(3)).unwrap();
            let WorkerCommand::Browse { query } = request.command else {
                panic!("expected browse")
            };
            assert_eq!(
                (
                    query.category_id,
                    query.book_status,
                    query.sort_by,
                    query.word_type,
                    query.effective_book_status(),
                    query.effective_sort_by(),
                ),
                (10, Some(3), Some(12), 2, 3, 12)
            );
            results
                .send(WorkerResult {
                    generation: request.generation,
                    event: WorkerEvent::BrowseLoaded {
                        query,
                        page: BrowsePage {
                            books: vec![listing("100")],
                            offset: 8,
                            has_more: false,
                            sub_categories: vec![],
                        },
                    },
                })
                .unwrap();
        });
        let library = PreviewLibrary::with_online_worker(
            dir.path(),
            WorkerHandle::from_channels(commands, events),
        )
        .unwrap();
        for invalid in [
            json!({ "category_id": 10, "completed": false, "hot": true, "offset": 0, "book_status": 9 }),
            json!({ "category_id": 10, "completed": false, "hot": true, "offset": 0, "sort_by": 99 }),
            json!({ "category_id": 10, "completed": false, "hot": true, "offset": 0, "word_type": 4 }),
        ] {
            let bad: DiscoveryQuery = serde_json::from_value(invalid).unwrap();
            assert!(library.online_browse(bad).is_err());
        }
        let enriched: DiscoveryQuery = serde_json::from_value(json!({
            "category_id": 10,
            "sub_category_id": 538,
            "completed": false,
            "hot": false,
            "offset": 0,
            "book_status": 3,
            "sort_by": 12,
            "word_type": 2
        }))
        .unwrap();
        let page = library.online_browse(enriched.clone()).unwrap();
        assert_eq!(page.query, enriched);
        drop(library);
        server.join().unwrap();
    }

    #[test]
    fn trends_preserve_group_and_keyword_order_heat_and_empty_response() {
        let dir = tempfile::tempdir().unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        let server = thread::spawn(move || {
            for first in [true, false] {
                let request = requests.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(matches!(request.command, WorkerCommand::LoadTrends));
                let cells = if first {
                    serde_json::from_value(json!([
                    {"cell_name":"男生热搜","search_tag_data":[{"tag_title":"修仙","tag_attached":"9万"},{"tag_title":"渡江","tag_attached":"8万"}]},
                    {"cell_name":"女生热搜","search_tag_data":[]}
                ])).unwrap()
                } else {
                    Vec::new()
                };
                results
                    .send(WorkerResult {
                        generation: request.generation,
                        event: WorkerEvent::TrendsLoaded { cells },
                    })
                    .unwrap();
            }
        });
        let library = PreviewLibrary::with_online_worker(
            dir.path(),
            WorkerHandle::from_channels(commands, events),
        )
        .unwrap();
        let groups = library.online_trends().unwrap();
        assert_eq!(groups[0].title, "男生热搜");
        assert_eq!(groups[0].entries[0].keyword, "修仙");
        assert_eq!(groups[0].entries[1].heat, "8万");
        assert_eq!(groups[1].title, "女生热搜");
        assert!(library.online_trends().unwrap().is_empty());
        assert!(!dir.path().join("library.json").exists());
        drop(library);
        server.join().unwrap();
    }

    #[test]
    fn timed_out_aggregate_continuation_can_retry_the_same_token_after_backend_commit() {
        use hongguo_reader_demo::bookstore::AllBrowse;
        let initial = BrowseQuery::default();
        let mut all = AllBrowse::default();
        let pages = all
            .requests(&initial)
            .unwrap()
            .iter()
            .map(|_| BrowsePage {
                books: vec![listing("100")],
                offset: 8,
                has_more: true,
                sub_categories: vec![],
            })
            .collect();
        all.apply(&initial, pages).unwrap();
        let query = BrowseQuery {
            offset: 1,
            ..initial
        };
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        let (release, wait) = mpsc::channel();
        let server = thread::spawn(move || {
            let first = requests.recv_timeout(Duration::from_secs(3)).unwrap();
            let WorkerCommand::Browse { query: first_query } = first.command else {
                panic!("browse")
            };
            wait.recv_timeout(Duration::from_secs(3)).unwrap();
            let pages = all
                .requests(&first_query)
                .unwrap()
                .iter()
                .map(|_| BrowsePage {
                    books: vec![listing("200")],
                    offset: 16,
                    has_more: true,
                    sub_categories: vec![],
                })
                .collect();
            let _discarded = all.apply(&first_query, pages).unwrap();
            // Emulate production's invalidated-generation drop after successful work.
            let retry = requests.recv_timeout(Duration::from_secs(3)).unwrap();
            let WorkerCommand::Browse { query } = retry.command else {
                panic!("browse")
            };
            let page = all
                .replay(&query)
                .expect("must replay before issuing more category requests");
            results
                .send(WorkerResult {
                    generation: retry.generation,
                    event: WorkerEvent::BrowseLoaded { query, page },
                })
                .unwrap();
        });
        let mut worker = OnlineWorker::from_worker(WorkerHandle::from_channels(commands, events));
        assert!(
            matches!(worker.request_with_timeout(WorkerCommand::Browse { query: query.clone() }, Duration::from_millis(5)), Err(error) if error.contains("超时"))
        );
        release.send(()).unwrap();
        let event = worker
            .request_with_timeout(WorkerCommand::Browse { query }, Duration::from_secs(3))
            .unwrap();
        let WorkerEvent::BrowseLoaded { page, .. } = event else {
            panic!("browse response")
        };
        assert_eq!(page.books[0].book.book_id, "200");
        assert_eq!(page.offset, 2);
        server.join().unwrap();
    }

    #[test]
    #[ignore = "requires copied runtime assets and performs live Hongguo discovery requests"]
    fn live_discovery_browses_pages_and_trends_without_writing_library() {
        let root = std::path::PathBuf::from(
            std::env::var_os("QIDU_PREVIEW_LIBRARY_DIR").expect("copied preview directory"),
        );
        let mut active: Vec<_> = hongguo_reader_demo::library::data_root()
            .into_iter()
            .collect();
        if let Some(home) = std::env::var_os("HOME") {
            active.push(
                std::path::PathBuf::from(home)
                    .join("Library/Application Support/hongguo-reader-demo"),
            );
        }
        let library = PreviewLibrary::open(Some(&root), &active).unwrap();
        let before = std::fs::read(root.join("library.json")).ok();
        let first = library
            .online_browse(DiscoveryQuery {
                category_id: 10,
                sub_category_id: 0,
                completed: false,
                hot: true,
                offset: 0,
                ..Default::default()
            })
            .unwrap();
        assert!(!first.books.is_empty());
        if first.has_more {
            let second = library
                .online_browse(DiscoveryQuery {
                    category_id: 10,
                    sub_category_id: 0,
                    completed: false,
                    hot: true,
                    offset: first.next_offset,
                    ..Default::default()
                })
                .unwrap();
            assert!(second.next_offset >= first.next_offset);
        }
        let trends = library.online_trends().unwrap();
        assert!(trends.iter().any(|group| !group.entries.is_empty()));
        assert_eq!(std::fs::read(root.join("library.json")).ok(), before);
        assert!(!root.join("preview-backups").exists());
    }
}

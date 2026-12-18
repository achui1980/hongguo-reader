use super::*;
use std::sync::Arc;

#[derive(Serialize)]
pub struct UpdateReport {
    pub book_id: String,
    pub unread: usize,
    pub unread_ids: Vec<String>,
    pub baseline: bool,
}

impl PreviewLibrary {
    pub fn check_online_updates(&self, id: &str) -> Result<UpdateReport, String> {
        let _catalog_transaction = self
            .online
            .catalog_transaction
            .lock()
            .map_err(|_| "无法访问目录事务")?;
        let saved = self
            .library()?
            .books
            .into_iter()
            .find(|entry| entry.book.book_id == id && matches!(entry.origin, BookOrigin::Hongguo))
            .ok_or("书库中没有找到这本红果书籍")?;
        if !positive_id(id) {
            return Err("无效的书籍编号".into());
        }
        let store = self.store.as_ref().ok_or("尚未连接书库")?;
        let epoch_before = self.online.state_epoch.load(Ordering::Acquire);
        let (book, chapters) = self.with_online_worker_lock(|worker| {
            worker.active_book_id = None;
            match worker.request(WorkerCommand::RefreshBook { book_id: id.into() })? {
                WorkerEvent::BookLoaded { book, chapters, .. } if book.book_id == id => {
                    Ok((book, chapters))
                }
                _ => Err("目录检查响应异常".into()),
            }
        })?;
        validate_catalog(id, &book, &chapters)?;
        let ids: Vec<_> = chapters.iter().map(|item| item.item_id.clone()).collect();
        let mut report = UpdateReport {
            book_id: id.into(),
            unread: 0,
            unread_ids: vec![],
            baseline: false,
        };
        store.update(|raw| {
            if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
                return Err("书库状态已变更，请重试".into());
            }
            let entry = ensure_array(raw, "books")?
                .iter_mut()
                .find(|entry| entry["book"]["book_id"].as_str() == Some(id))
                .ok_or("书籍已从书库移除")?;
            if entry["origin"]["kind"].as_str().unwrap_or("hongguo") != "hongguo" {
                return Err("书籍来源冲突".into());
            }
            report.baseline = !entry["catalog_ids"].is_array();
            update_catalog(entry, &ids)?;
            report.unread = entry["unread_updates"].as_array().map_or(0, Vec::len);
            report.unread_ids = entry["unread_updates"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect();
            Ok(())
        })?;
        self.online
            .memory
            .lock()
            .map_err(|_| "无法访问在线阅读会话")?
            .books
            .insert(saved.book.book_id, (book, chapters));
        Ok(report)
    }
}

#[tauri::command]
pub async fn check_online_updates(
    library: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
) -> Result<UpdateReport, String> {
    let library = library.inner().as_ref().map_err(Clone::clone)?.clone();
    tauri::async_runtime::spawn_blocking(move || library.check_online_updates(&book_id))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::worker::{WorkerError, WorkerResult};
    use std::{sync::mpsc, thread};

    #[test]
    fn rejected_disk_catalog_cannot_be_readmitted_by_details_or_reading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let raw = json!({"books":[{"book":{"book_id":"100","book_name":"原书","author":"作者"},"pinned":true,"catalog_ids":["10"],"unread_updates":["10"]}]});
        let bytes = serde_json::to_vec(&raw).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let db = rusqlite::Connection::open(dir.path().join("reader-cache.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE reading_v1(book TEXT,item TEXT,payload BLOB,touched INTEGER,PRIMARY KEY(book,item));").unwrap();
        let payload = serde_json::to_vec(
            &json!([raw["books"][0]["book"], [{"item_id":"abc","title":"坏章","chapter_index":0}]]),
        )
        .unwrap();
        db.execute("INSERT INTO reading_v1 VALUES ('100','',?1,1)", [payload])
            .unwrap();
        db.execute(
            "INSERT INTO reading_v1 VALUES ('100','abc',?1,1)",
            [b"cached text".to_vec()],
        )
        .unwrap();
        drop(db);
        let reader = PreviewLibrary::with_online_worker(
            dir.path(),
            WorkerHandle::start_in_directory(dir.path().into()),
        )
        .unwrap();
        assert!(
            reader.online_book("100").is_err(),
            "invalid cached catalog must not enter details or the library"
        );
        assert!(reader.online_chapter("100", None).is_err());
        for (title, author, chapter_title) in
            [(" ", "作者", "章"), ("书", " ", "章"), ("书", "作者", " ")]
        {
            let payload=serde_json::to_vec(&json!([{"book_id":"100","book_name":title,"author":author},[{"item_id":"10","title":chapter_title,"chapter_index":0}]])).unwrap();
            let db = rusqlite::Connection::open(dir.path().join("reader-cache.sqlite")).unwrap();
            db.execute("UPDATE reading_v1 SET payload=?1 WHERE item=''", [payload])
                .unwrap();
            drop(db);
            assert!(
                reader.online_book("100").is_err(),
                "blank cached metadata must not overwrite saved metadata"
            );
            assert!(reader.online_chapter("100", None).is_err());
        }
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        assert!(!dir.path().join("preview-backups").exists());
    }

    #[test]
    fn refresh_waits_for_older_catalog_publication_before_fetching() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        std::fs::write(&path,serde_json::to_vec(&json!({"books":[{"book":{"book_id":"100","book_name":"原书","author":"作者"},"pinned":true,"catalog_ids":["10"],"unread_updates":[]}]})).unwrap()).unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(8);
        let (results, events) = mpsc::sync_channel(8);
        let reader = Arc::new(
            PreviewLibrary::with_online_worker(
                dir.path(),
                WorkerHandle::from_channels(commands, events),
            )
            .unwrap(),
        );
        let (old_sent, old_received) = mpsc::channel();
        let (observation, observed) = mpsc::channel();
        let server = thread::spawn(move || {
            let old = requests.recv_timeout(Duration::from_secs(3)).unwrap();
            assert!(matches!(old.command, WorkerCommand::LoadBook { .. }));
            let book = serde_json::from_value::<Book>(
                json!({"book_id":"100","book_name":"原书","author":"作者"}),
            )
            .unwrap();
            let chapter = |id: &str| ChapterItem {
                item_id: id.into(),
                title: id.into(),
                chapter_index: 0,
            };
            results
                .send(WorkerResult {
                    generation: old.generation,
                    event: WorkerEvent::BookLoaded {
                        word_number: None,
                        book: book.clone(),
                        chapters: vec![chapter("10")],
                    },
                })
                .unwrap();
            old_sent.send(()).unwrap();
            let early = requests.recv_timeout(Duration::from_millis(150)).ok();
            observation.send(early.is_some()).unwrap();
            let refresh =
                early.unwrap_or_else(|| requests.recv_timeout(Duration::from_secs(3)).unwrap());
            assert!(matches!(refresh.command, WorkerCommand::RefreshBook { .. }));
            results
                .send(WorkerResult {
                    generation: refresh.generation,
                    event: WorkerEvent::BookLoaded {
                        word_number: None,
                        book,
                        chapters: vec![chapter("10"), chapter("11")],
                    },
                })
                .unwrap();
        });
        // Hold publication after the old worker response, rather than relying on network timing.
        let publication = reader.online.memory.lock().unwrap();
        let old = {
            let reader = reader.clone();
            thread::spawn(move || reader.online_book("100"))
        };
        old_received.recv_timeout(Duration::from_secs(3)).unwrap();
        let refresh = {
            let reader = reader.clone();
            thread::spawn(move || reader.check_online_updates("100"))
        };
        let started_early = observed.recv_timeout(Duration::from_secs(3)).unwrap();
        drop(publication);
        old.join().unwrap().unwrap();
        refresh.join().unwrap().unwrap();
        server.join().unwrap();
        assert!(
            !started_early,
            "refresh must wait until the old catalog has been published"
        );
        let raw: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(raw["books"][0]["catalog_ids"], json!(["10", "11"]));
        assert_eq!(raw["books"][0]["unread_updates"], json!(["11"]));
    }

    #[test]
    fn refresh_uses_network_catalog_preserves_progress_and_retries_without_false_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let mut raw = json!({"books":[{"book":{"book_id":"100","book_name":"旧书名","author":"作者"},"pinned":true,"position":{"item_id":"10","chapter_title":"旧章","scroll":20,"text_anchor":[3,0.5],"extra":7},"catalog_ids":null,"unread_updates":[],"bookmarks":[],"group":"待读"},{"book":{"book_id":"local:abc","book_name":"本地","author":"作者"},"origin":{"kind":"local","format":"txt"}}],"reading_stats":{"2026-11-30":{"100":{"title":"旧书名","totals":{"reading_ms":1000,"listening_ms":0}}}},"future_extension":{"keep":true}});
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        raw["books"][1]["pinned"] = json!(false);
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(8);
        let (results, events) = mpsc::sync_channel(8);
        let reader = PreviewLibrary::with_online_worker(
            dir.path(),
            WorkerHandle::from_channels(commands, events),
        )
        .unwrap();
        let server = thread::spawn(move || {
            for index in 0..9 {
                let request = requests.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(
                    matches!(request.command, WorkerCommand::RefreshBook { ref book_id } if book_id == "100")
                );
                let event = if index == 1 {
                    WorkerEvent::Failed {
                        stage: hongguo_reader_demo::worker::Stage::Catalog,
                        message: WorkerError::Unavailable,
                    }
                } else {
                    WorkerEvent::BookLoaded {
                        word_number: None,
                    book: serde_json::from_value(json!({"book_id": if index == 6 { "200" } else { "100" },"book_name":"新书名","author":"作者"})).unwrap(),
                    chapters: (match index { 0 => vec!["10","11"], 5 => vec!["10"], 7 => vec!["10","10"], 8 => vec!["invalid"], _ => vec!["10","11","12"] }).into_iter().map(|id| ChapterItem { item_id:id.into(),title:id.into(),chapter_index:0 }).collect(),
                }
                };
                results
                    .send(WorkerResult {
                        generation: request.generation,
                        event,
                    })
                    .unwrap();
            }
        });
        assert!(reader.check_online_updates("local:abc").is_err());
        assert!(reader.check_online_updates("200").is_err());
        let baseline = reader
            .check_online_updates("100")
            .expect("first refresh must establish baseline");
        assert!(baseline.baseline);
        assert_eq!(baseline.unread, 0);
        let before = std::fs::read(&path).unwrap();
        assert!(reader.check_online_updates("100").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let backups = dir.path().join("preview-backups");
        let held = dir.path().join("held-backups");
        std::fs::rename(&backups, &held).unwrap();
        std::fs::write(&backups, "not a directory").unwrap();
        assert!(reader.check_online_updates("100").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_file(&backups).unwrap();
        std::fs::rename(&held, &backups).unwrap();
        let changed = reader.check_online_updates("100").unwrap();
        assert!(!changed.baseline);
        assert_eq!(changed.unread, 1);
        assert_eq!(reader.check_online_updates("100").unwrap().unread, 1);
        let latest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(latest["books"][0]["unread_updates"], json!(["12"]));
        for key in ["book", "position", "bookmarks", "pinned", "group"] {
            assert_eq!(latest["books"][0][key], raw["books"][0][key]);
        }
        assert_eq!(latest["reading_stats"], raw["reading_stats"]);
        assert_eq!(reader.shelf().unwrap().books[0].unread_updates, ["12"]);
        assert_eq!(reader.check_online_updates("100").unwrap().unread, 0);
        raw = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for _ in 0..3 {
            assert!(reader.check_online_updates("100").is_err());
        }
        assert_eq!(
            serde_json::from_slice::<Value>(&std::fs::read(path).unwrap()).unwrap(),
            raw
        );
        server.join().unwrap();
    }
}

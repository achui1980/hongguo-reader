use super::*;
use hongguo_reader_demo::{bookstore::CATEGORIES, rankings::RankKind};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RankingKind {
    HighScore,
    NewBook,
    Completed,
    Chase,
    Read,
    Popular,
    Recommend,
    DarkHorse,
    HotComment,
}
impl RankingKind {
    fn backend(self) -> RankKind {
        match self {
            Self::HighScore => RankKind::HighScore,
            Self::NewBook => RankKind::NewBook,
            Self::Completed => RankKind::Completed,
            Self::Chase => RankKind::Chase,
            Self::Read => RankKind::Read,
            Self::Popular => RankKind::Popular,
            Self::Recommend => RankKind::Recommend,
            Self::DarkHorse => RankKind::DarkHorse,
            Self::HotComment => RankKind::HotComment,
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RankingQuery {
    category_id: u64,
    kind: RankingKind,
}
#[derive(Serialize)]
pub struct RankingView {
    query: RankingQuery,
    title: String,
    description: String,
    total: usize,
    books: Vec<OnlineCard>,
}

impl PreviewLibrary {
    pub fn online_rankings(&self, query: RankingQuery) -> Result<RankingView, String> {
        if !CATEGORIES.iter().any(|(id, _)| *id == query.category_id) {
            return Err("请选择具体小说分类".into());
        }
        let event = self.with_online_worker_lock(|worker| {
            worker.request(WorkerCommand::LoadRank {
                category_id: query.category_id,
                kind: query.kind.backend(),
            })
        })?;
        let WorkerEvent::RankLoaded { cell } = event else {
            return Err("排行榜响应异常".into());
        };
        if cell.category_id != query.category_id || cell.kind != query.kind.backend() {
            return Err("排行榜分类或榜种不匹配".into());
        }
        if cell
            .books
            .iter()
            .any(|listing| !positive_id(&listing.book.book_id))
        {
            return Err("排行榜包含无效书籍 ID".into());
        }
        let mut memory = self
            .online
            .memory
            .lock()
            .map_err(|_| "无法访问在线阅读会话")?;
        let mut seen = HashSet::new();
        let mut books = Vec::new();
        for listing in cell.books {
            if seen.insert(listing.book.book_id.clone()) {
                books.push(card(&listing));
                memory
                    .listings
                    .insert(listing.book.book_id.clone(), listing);
            }
        }
        Ok(RankingView {
            query,
            title: cell.title,
            description: cell.description,
            total: cell.total,
            books,
        })
    }
}

#[tauri::command]
pub async fn online_rankings(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    query: RankingQuery,
) -> Result<RankingView, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.online_rankings(query))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{
        rankings::RankCell,
        worker::{WorkerRequest, WorkerResult},
    };
    use std::{sync::mpsc, thread};

    #[test]
    fn ranking_validates_scope_and_response_preserves_order_without_library_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let raw = br#"{"books":[],"custom":{"keep":true}}"#;
        std::fs::write(&path, raw).unwrap();
        let library = PreviewLibrary::open(Some(dir.path().into()), &[]).unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        *library.online.worker.lock().unwrap() = Some(OnlineWorker {
            word_number: None,
            worker: WorkerHandle::from_channels(commands, events),
            generation: 0,
            active_book_id: None,
        });
        let server = thread::spawn(move || {
            for attempt in 0..4 {
                let request = requests.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(matches!(
                    request.command,
                    WorkerCommand::LoadRank {
                        category_id: 7,
                        kind: RankKind::HighScore
                    }
                ));
                let cell = RankCell {
                    category_id: if attempt == 1 { 1 } else { 7 },
                    kind: RankKind::HighScore,
                    title: "红果分类高分榜".into(),
                    description: "服务端说明".into(),
                    total: 30,
                    books: if attempt == 2 {
                        vec![]
                    } else {
                        (if attempt == 3 { ["303", "invalid", "0"] } else { ["202", "101", "202"] }).iter().map(|id| serde_json::from_value(json!({"book_id":id,"book_name":id,"author":"作者","genre_type":"0"})).unwrap()).collect()
                    },
                };
                results
                    .send(WorkerResult {
                        generation: request.generation,
                        event: WorkerEvent::RankLoaded { cell },
                    })
                    .unwrap();
            }
        });
        let query = RankingQuery {
            category_id: 7,
            kind: RankingKind::HighScore,
        };
        assert!(
            library
                .online_rankings(RankingQuery {
                    category_id: 0,
                    ..query.clone()
                })
                .is_err()
        );
        assert!(
            library
                .online_rankings(RankingQuery {
                    category_id: 999,
                    ..query.clone()
                })
                .is_err()
        );
        assert!(
            serde_json::from_value::<RankingQuery>(json!({"category_id":7,"kind":"global"}))
                .is_err()
        );
        let page = library
            .online_rankings(query.clone())
            .expect("ranking must load");
        assert_eq!(
            page.books.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            ["202", "101"]
        );
        assert_eq!(
            (page.title.as_str(), page.description.as_str(), page.total),
            ("红果分类高分榜", "服务端说明", 30)
        );
        assert!(
            library
                .online
                .memory
                .lock()
                .unwrap()
                .listings
                .contains_key("202")
        );
        assert!(library.online_rankings(query.clone()).is_err());
        assert!(
            library
                .online_rankings(query.clone())
                .unwrap()
                .books
                .is_empty()
        );
        assert!(
            library.online_rankings(query).is_err(),
            "malformed IDs must reject the entire response"
        );
        assert_eq!(
            library.online.memory.lock().unwrap().listings.len(),
            2,
            "do not partly cache a rejected response"
        );
        server.join().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), raw);
        assert!(!dir.path().join("preview-backups").exists());
    }

    #[test]
    fn all_nine_frontend_ranking_keys_roundtrip_to_verified_backend_rank_kinds() {
        let keys = [
            ("high_score", RankKind::HighScore),
            ("new_book", RankKind::NewBook),
            ("completed", RankKind::Completed),
            ("chase", RankKind::Chase),
            ("read", RankKind::Read),
            ("popular", RankKind::Popular),
            ("recommend", RankKind::Recommend),
            ("dark_horse", RankKind::DarkHorse),
            ("hot_comment", RankKind::HotComment),
        ];
        assert_eq!(keys.len(), RankKind::ALL.len());
        for ((wire_key, expected_backend), canonical) in keys.into_iter().zip(RankKind::ALL) {
            assert_eq!(expected_backend, canonical);
            let parsed: RankingQuery =
                serde_json::from_value(json!({ "category_id": 7, "kind": wire_key })).unwrap();
            assert_eq!(parsed.kind.backend(), expected_backend);
            assert_eq!(
                serde_json::to_value(&parsed).unwrap(),
                json!({ "category_id": 7, "kind": wire_key })
            );
        }
        for rejected in ["global", "hot", "188", "200", "209"] {
            assert!(
                serde_json::from_value::<RankingQuery>(
                    json!({ "category_id": 7, "kind": rejected })
                )
                .is_err()
            );
        }
    }
}

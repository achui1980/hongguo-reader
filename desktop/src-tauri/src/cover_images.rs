use serde::Serialize;
use std::{collections::HashMap, sync::Mutex};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CoverReply {
    Ready { data_url: String },
    Pending,
    Missing,
}
#[derive(Default)]
pub struct CoverImages {
    entries: Mutex<HashMap<String, CoverReply>>,
}
impl CoverImages {
    fn load(&self, url: &str, fetch: impl FnOnce() -> Option<String>) -> CoverReply {
        let Ok(parsed) = tauri::Url::parse(url) else {
            return CoverReply::Missing;
        };
        if parsed.scheme() != "https"
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return CoverReply::Missing;
        }
        {
            let Ok(mut entries) = self.entries.lock() else {
                return CoverReply::Missing;
            };
            if let Some(reply) = entries.get(url) {
                return reply.clone();
            }
            if entries
                .values()
                .filter(|reply| matches!(reply, CoverReply::Pending))
                .count()
                >= 4
            {
                return CoverReply::Pending;
            }
            if entries.len() >= 64 {
                if let Some(key) = entries
                    .iter()
                    .find(|(_, value)| !matches!(value, CoverReply::Pending))
                    .map(|(key, _)| key.clone())
                {
                    entries.remove(&key);
                }
            }
            entries.insert(url.into(), CoverReply::Pending);
        }
        let reply = fetch()
            .map(|data_url| CoverReply::Ready { data_url })
            .unwrap_or(CoverReply::Missing);
        if let Ok(mut entries) = self.entries.lock() {
            entries.insert(url.into(), reply.clone());
        }
        reply
    }
}

fn download(root: &std::path::Path, url: &str) -> Option<String> {
    use base64::Engine;
    let client = hongguo_reader_demo::covers::client_in_directory(root)?;
    let decoded = hongguo_reader_demo::covers::fetch(&client, url)?;
    let png = hongguo_reader_demo::covers::thumbnail_png(decoded)?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

impl crate::local_reader::PreviewLibrary {
    pub fn cover_image(&self, id: &str) -> Result<CoverReply, String> {
        let url = self.known_cover_url(id)?;
        let url = match url {
            Some(url) => url,
            None => self
                .library()?
                .books
                .into_iter()
                .find(|saved| saved.book.book_id == id)
                .and_then(|saved| saved.listing.map(|listing| listing.thumb_url))
                .unwrap_or_default(),
        };
        let Some(root) = self.root.as_deref() else {
            return Ok(CoverReply::Missing);
        };
        Ok(self.covers.load(&url, || download(root, &url)))
    }
}

#[tauri::command]
pub async fn cover_image(
    state: tauri::State<'_, Result<std::sync::Arc<crate::local_reader::PreviewLibrary>, String>>,
    book_id: String,
) -> Result<CoverReply, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.cover_image(&book_id))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_downloads_are_limited_to_four_in_flight() {
        let cache = std::sync::Arc::new(CoverImages::default());
        let started = std::sync::Arc::new(std::sync::Barrier::new(5));
        let finish = std::sync::Arc::new(std::sync::Barrier::new(5));
        let workers: Vec<_> = (0..4)
            .map(|index| {
                let (cache, started, finish) = (cache.clone(), started.clone(), finish.clone());
                std::thread::spawn(move || {
                    cache.load(&format!("https://example.com/{index}"), || {
                        started.wait();
                        finish.wait();
                        None
                    })
                })
            })
            .collect();
        started.wait();
        assert_eq!(
            cache.load("https://example.com/fifth", || panic!(
                "fifth simultaneous fetch"
            )),
            CoverReply::Pending
        );
        finish.wait();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(
            cache.load("https://example.com/fifth", || None),
            CoverReply::Missing
        );
    }

    #[test]
    fn cover_images_only_use_known_listing_metadata_without_writing_library() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let raw = r#"{"books":[{"book":{"book_id":"100","book_name":"封面验收","author":"作者"},"pinned":true,"position":null,"listing":{"book_id":"100","book_name":"封面验收","author":"作者","genre_type":"0","thumb_url":"https://example.com/saved.png"}}],"unknown":42}"#.as_bytes();
        std::fs::write(&path, raw).unwrap();
        let library = crate::local_reader::PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        library.covers.entries.lock().unwrap().insert(
            "https://example.com/saved.png".into(),
            CoverReply::Ready {
                data_url: "data:image/png;base64,test".into(),
            },
        );
        assert!(matches!(
            library.cover_image("100").unwrap(),
            CoverReply::Ready { .. }
        ));
        assert_eq!(
            library
                .cover_image("https://example.com/untrusted.png")
                .unwrap(),
            CoverReply::Missing
        );
        assert_eq!(
            library.shelf().unwrap().books[0].cover_url,
            "https://example.com/saved.png"
        );
        assert_eq!(std::fs::read(path).unwrap(), raw);
        assert!(!dir.path().join("preview-backups").exists());
    }
    #[test]
    fn covers_deduplicate_bound_memory_and_do_not_hold_lock_while_downloading() {
        let cache = std::sync::Arc::new(CoverImages::default());
        let (started, start) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let other = cache.clone();
        let worker = std::thread::spawn(move || {
            other.load("https://example.com/first", || {
                started.send(()).unwrap();
                wait.recv_timeout(std::time::Duration::from_secs(3))
                    .unwrap();
                Some("data:image/png;base64,test".into())
            })
        });
        start
            .recv_timeout(std::time::Duration::from_secs(3))
            .expect("download must begin");
        assert_eq!(
            cache.load("https://example.com/first", || panic!("duplicate download")),
            CoverReply::Pending
        );
        assert_eq!(
            cache.load("https://example.com/second", || None),
            CoverReply::Missing
        );
        release.send(()).unwrap();
        assert!(matches!(worker.join().unwrap(), CoverReply::Ready { .. }));
        assert!(matches!(
            cache.load("https://example.com/first", || panic!("cached download")),
            CoverReply::Ready { .. }
        ));
        for index in 0..80 {
            cache.load(&format!("https://example.com/{index}"), || None);
        }
        assert!(cache.entries.lock().unwrap().len() <= 64);
        for invalid in [
            "http://example.com/a",
            "file:///etc/passwd",
            "https://user:secret@example.com/a",
            "",
        ] {
            assert_eq!(
                cache.load(invalid, || panic!("unsafe URL")),
                CoverReply::Missing
            );
        }
    }
}

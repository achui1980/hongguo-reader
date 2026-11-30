use crate::{
    model::{Book, ChapterItem},
    read_aloud::{Voice, export_mp3},
    reader_cache::ReaderCache,
    worker::DownloadChapter,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("任务已取消，已完成的章节已保留。".into());
    }
    Ok(())
}

fn download_text(
    db: &mut ReaderCache,
    book: &Book,
    chapters: &[ChapterItem],
    cancelled: &AtomicBool,
    mut load: impl FnMut(&ChapterItem) -> Result<String, String>,
    mut progress: impl FnMut(usize, usize),
) -> Result<(), String> {
    check_cancelled(cancelled)?;
    db.save_offline_catalog(book, chapters)
        .map_err(|err| err.to_string())?;
    for (index, chapter) in chapters.iter().enumerate() {
        check_cancelled(cancelled)?;
        if !db
            .has_offline_chapter(&book.book_id, &chapter.item_id)
            .map_err(|err| err.to_string())?
        {
            let text = load(chapter).map_err(|err| format!("{}：{err}", chapter.title))?;
            check_cancelled(cancelled)?;
            if text.trim().is_empty() {
                return Err(format!("{}：正文为空", chapter.title));
            }
            db.save_offline_body(&book.book_id, &chapter.item_id, &text)
                .map_err(|err| format!("{}：无法保存正文：{err}", chapter.title))?;
        }
        progress(index + 1, chapters.len());
    }
    Ok(())
}

fn safe_name(name: &str) -> String {
    name.trim()
        .chars()
        .take(50)
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn name_key(id: &str, bytes: usize) -> String {
    Sha256::digest(id.as_bytes())[..bytes]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn download_audio(
    folder: &Path,
    book: &Book,
    chapters: &[ChapterItem],
    voice: Voice,
    cancelled: &AtomicBool,
    mut render: impl FnMut(&Path, &ChapterItem) -> Result<(), String>,
    mut progress: impl FnMut(usize, usize),
) -> Result<PathBuf, String> {
    check_cancelled(cancelled)?;
    let book_key = name_key(&book.book_id, 8);
    let folder = folder.join(format!(
        "栖读 - {} - {book_key} - {}",
        safe_name(&book.title),
        voice.provider_id()
    ));
    std::fs::create_dir_all(&folder).map_err(|err| format!("无法创建目标文件夹：{err}"))?;
    for (index, chapter) in chapters.iter().enumerate() {
        check_cancelled(cancelled)?;
        let item_key = name_key(&chapter.item_id, 6);
        let path = folder.join(format!(
            "{:04} - {} - {item_key}.mp3",
            index + 1,
            safe_name(&chapter.title)
        ));
        match path.symlink_metadata() {
            Ok(info) if info.is_file() && info.len() > 0 => {}
            Ok(_) => {
                return Err(format!(
                    "目标路径已有空文件或不是普通文件：{}",
                    path.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                render(&path, chapter).map_err(|err| format!("{}：{err}", chapter.title))?;
            }
            Err(error) => return Err(format!("无法检查目标文件：{error}")),
        }
        progress(index + 1, chapters.len());
    }
    Ok(folder)
}

pub(crate) enum ChapterSource {
    Online(mpsc::SyncSender<DownloadChapter>),
    Local(HashMap<String, String>),
}

impl ChapterSource {
    fn load(
        &mut self,
        book: &Book,
        chapter: &ChapterItem,
        stop: &Arc<AtomicBool>,
    ) -> Result<String, String> {
        check_cancelled(stop)?;
        match self {
            Self::Local(chapters) => chapters
                .remove(&chapter.item_id)
                .ok_or_else(|| "找不到本地正文".into()),
            Self::Online(worker) => {
                let (reply, result) = mpsc::channel();
                let mut request = DownloadChapter {
                    book: book.book_id.clone(),
                    item: chapter.item_id.clone(),
                    cancelled: stop.clone(),
                    reply,
                };
                loop {
                    check_cancelled(stop)?;
                    match worker.try_send(request) {
                        Ok(()) => break,
                        Err(mpsc::TrySendError::Full(pending)) => {
                            request = pending;
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        Err(mpsc::TrySendError::Disconnected(_)) => {
                            return Err("正文服务不可用".into());
                        }
                    }
                }
                loop {
                    check_cancelled(stop)?;
                    match result.recv_timeout(Duration::from_millis(100)) {
                        Ok(text) => return text,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return Err("正文服务已关闭".into());
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    }
                }
            }
        }
    }
}

pub(crate) struct BookDownload {
    pub book: Book,
    pub chapters: Vec<ChapterItem>,
    pub source: ChapterSource,
}

pub(crate) enum Destination {
    Text(PathBuf),
    Audio(PathBuf, Voice),
}

pub(crate) enum Event {
    Progress(usize),
    Finished(Result<Option<PathBuf>, String>),
}

pub(crate) struct Job {
    pub events: mpsc::Receiver<Event>,
    cancelled: Arc<AtomicBool>,
}

impl Job {
    pub fn start(input: BookDownload, destination: Destination) -> Result<Self, String> {
        let BookDownload {
            book,
            chapters,
            mut source,
        } = input;
        let (tx, events) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::Builder::new()
            .name("book-download".into())
            .spawn(move || {
                let load = |chapter: &ChapterItem| source.load(&book, chapter, &stop);
                let progress = |done, _| {
                    let _ = tx.send(Event::Progress(done));
                };
                let result = match destination {
                    Destination::Text(path) => ReaderCache::open(&path)
                        .ok_or_else(|| "无法打开离线存储".into())
                        .and_then(|mut db| {
                            download_text(&mut db, &book, &chapters, &stop, load, progress)
                                .map(|()| None)
                        }),
                    Destination::Audio(path, voice) => {
                        let mut load = load;
                        download_audio(
                            &path,
                            &book,
                            &chapters,
                            voice,
                            &stop,
                            |path, chapter| {
                                let text = load(chapter)?;
                                export_mp3(path, &text, voice, &stop, |_, _| {})
                            },
                            progress,
                        )
                        .map(Some)
                    }
                };
                let result = if result.is_err() && stop.load(Ordering::Relaxed) {
                    check_cancelled(&stop).map(|()| None)
                } else {
                    result
                };
                let _ = tx.send(Event::Finished(result));
            })
            .map_err(|err| format!("无法启动下载：{err}"))?;
        Ok(Self { events, cancelled })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::{download_audio, download_text};
    use crate::{
        model::{Book, ChapterItem},
        read_aloud::Voice,
        reader_cache::ReaderCache,
    };
    use std::{
        path::Path,
        sync::atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn interrupted_text_download_resumes_from_pinned_chapters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reader.sqlite");
        let book = Book {
            book_id: "book".into(),
            title: "示例".into(),
            author: "作者".into(),
        };
        let chapters = (0..3)
            .map(|i| ChapterItem {
                item_id: i.to_string(),
                title: format!("第{i}章"),
                chapter_index: i,
            })
            .collect::<Vec<_>>();
        let cancelled = AtomicBool::new(false);
        {
            let mut db = ReaderCache::open(&path).unwrap();
            assert!(
                download_text(
                    &mut db,
                    &book,
                    &chapters,
                    &cancelled,
                    |chapter| {
                        assert_eq!(chapter.item_id, "0");
                        Ok("第一章正文".into())
                    },
                    |done, _| if done == 1 {
                        cancelled.store(true, Ordering::Relaxed)
                    }
                )
                .is_err()
            );
            db.clear().unwrap();
        }
        cancelled.store(false, Ordering::Relaxed);
        let mut db = ReaderCache::open(&path).unwrap();
        download_text(
            &mut db,
            &book,
            &chapters,
            &cancelled,
            |chapter| {
                assert_ne!(chapter.item_id, "0");
                Ok(format!("{}正文", chapter.title))
            },
            |_, _| {},
        )
        .unwrap();
        db.clear().unwrap();
        assert_eq!(db.book("book").unwrap().1.len(), 3);
        assert_eq!(db.chapter("book", "0").unwrap(), "第一章正文");
        assert_eq!(db.chapter("book", "2").unwrap(), "第2章正文");
    }

    #[test]
    fn audio_resume_keeps_existing_chapter_and_separates_voices() {
        let dir = tempfile::tempdir().unwrap();
        let book = Book {
            book_id: "book".into(),
            title: "示例".into(),
            author: "".into(),
        };
        let chapters = [ChapterItem {
            item_id: "12".into(),
            title: "章/节".into(),
            chapter_index: 0,
        }];
        let cancelled = AtomicBool::new(false);
        let run = |voice, render: &mut dyn FnMut(&Path, &ChapterItem) -> Result<(), String>| {
            download_audio(
                dir.path(),
                &book,
                &chapters,
                voice,
                &cancelled,
                render,
                |_, _| {},
            )
        };
        let mut created = Vec::new();
        run(Voice::Xiaoxiao, &mut |path, _| {
            std::fs::write(path, b"complete").unwrap();
            created.push(path.to_owned());
            Ok(())
        })
        .unwrap();
        run(Voice::Xiaoxiao, &mut |_, _| {
            panic!("completed chapter was repeated")
        })
        .unwrap();
        run(Voice::Yunxi, &mut |path, _| {
            assert_ne!(path, created[0]);
            assert!(
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("0001")
            );
            Ok(())
        })
        .unwrap();
    }
}

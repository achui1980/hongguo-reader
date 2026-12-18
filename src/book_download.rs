use crate::{
    model::{Book, ChapterItem},
    read_aloud::{Mp3Synthesizer, Voice, export_mp3, export_mp3_with},
    reader_cache::ReaderCache,
    worker::DownloadChapter,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

fn export_text(
    path: &Path,
    book: &Book,
    chapters: &[ChapterItem],
    mut cache: Option<&mut ReaderCache>,
    cancelled: &AtomicBool,
    mut load: impl FnMut(&ChapterItem) -> Result<String, String>,
    mut progress: impl FnMut(usize, usize),
) -> Result<PathBuf, String> {
    check_cancelled(cancelled)?;
    if let Some(db) = cache.as_deref_mut() {
        db.save_offline_catalog(book, chapters)
            .map_err(|e| format!("无法保存目录：{e}"))?;
    }
    let parent = path.parent().ok_or("无效的导出路径")?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("无法创建临时导出文件：{e}"))?;
    writeln!(temporary, "{}\n", book.title).map_err(|e| format!("无法写入导出文件：{e}"))?;
    for (index, chapter) in chapters.iter().enumerate() {
        check_cancelled(cancelled)?;
        let cached = cache
            .as_deref()
            .and_then(|db| db.chapter(&book.book_id, &chapter.item_id));
        let text = match cached {
            Some(text) => text,
            None => load(chapter).map_err(|e| format!("{}：{e}", chapter.title))?,
        };
        check_cancelled(cancelled)?;
        if text.trim().is_empty() {
            return Err(format!("{}：正文为空", chapter.title));
        }
        if let Some(db) = cache.as_deref_mut() {
            db.save_offline_body(&book.book_id, &chapter.item_id, &text)
                .map_err(|e| format!("{}：无法保存正文：{e}", chapter.title))?;
        }
        writeln!(temporary, "{}\n\n{}\n", chapter.title, text)
            .map_err(|e| format!("无法写入导出文件：{e}"))?;
        progress(index + 1, chapters.len());
    }
    temporary
        .as_file()
        .sync_all()
        .map_err(|e| format!("无法保存导出文件：{e}"))?;
    check_cancelled(cancelled)?;
    temporary
        .persist_noclobber(path)
        .map_err(|e| format!("无法保存导出文件（可能已存在）：{}", e.error))?;
    Ok(path.to_path_buf())
}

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
    match folder.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!("目标文件夹不能是符号链接：{}", folder.display()));
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(format!("目标路径不是文件夹：{}", folder.display()));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(&folder).map_err(|err| format!("无法创建目标文件夹：{err}"))?;
            let meta = folder
                .symlink_metadata()
                .map_err(|err| format!("无法检查目标文件夹：{err}"))?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!("目标文件夹不能是符号链接：{}", folder.display()));
            }
        }
        Err(err) => return Err(format!("无法检查目标文件夹：{err}")),
    }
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

pub fn save_offline_chapter(
    cache_path: &Path,
    book: &Book,
    chapters: &[ChapterItem],
    item_id: &str,
    text: &str,
) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("本章没有可离线保存的正文".into());
    }
    let mut cache = ReaderCache::open(cache_path).ok_or_else(|| "无法打开离线存储".to_owned())?;
    cache
        .save_offline(book, chapters, item_id, text)
        .map_err(|err| format!("无法下载正文：{err}"))
}

pub enum ChapterSource {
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

pub struct BookDownload {
    pub book: Book,
    pub chapters: Vec<ChapterItem>,
    pub source: ChapterSource,
}

pub enum Destination {
    Text(PathBuf),
    Audio(PathBuf, Voice),
    ExportText {
        path: PathBuf,
        cache: Option<PathBuf>,
    },
}

pub enum Event {
    Progress(usize),
    Finished(Result<Option<PathBuf>, String>),
}

pub struct Job {
    pub events: mpsc::Receiver<Event>,
    cancelled: Arc<AtomicBool>,
}

impl Job {
    pub fn start(input: BookDownload, destination: Destination) -> Result<Self, String> {
        Self::start_with_synthesizer(input, destination, None)
    }

    pub fn start_with_synthesizer(
        input: BookDownload,
        destination: Destination,
        synthesizer: Option<Mp3Synthesizer>,
    ) -> Result<Self, String> {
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
                                match &synthesizer {
                                    Some(synth) => {
                                        export_mp3_with(path, &text, voice, &stop, |_, _| {}, synth)
                                    }
                                    None => export_mp3(path, &text, voice, &stop, |_, _| {}),
                                }
                            },
                            progress,
                        )
                        .map(Some)
                    }
                    Destination::ExportText { path, cache } => cache
                        .map(|path| {
                            ReaderCache::open(&path).ok_or_else(|| "无法打开离线存储".to_owned())
                        })
                        .transpose()
                        .and_then(|mut db| {
                            export_text(&path, &book, &chapters, db.as_mut(), &stop, load, progress)
                                .map(Some)
                        }),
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
    fn txt_export_is_atomic_and_keeps_fetched_chapters_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("book.txt");
        let mut cache = ReaderCache::open(&dir.path().join("cache.sqlite")).unwrap();
        let book = Book {
            book_id: "book".into(),
            title: "示例".into(),
            author: "作者".into(),
        };
        let chapters = (0..2)
            .map(|i| ChapterItem {
                item_id: i.to_string(),
                title: format!("第{i}章"),
                chapter_index: i,
            })
            .collect::<Vec<_>>();
        let cancelled = AtomicBool::new(false);
        let result = super::export_text(
            &file,
            &book,
            &chapters,
            Some(&mut cache),
            &cancelled,
            |chapter| {
                if chapter.item_id == "1" {
                    Err("网络错误".into())
                } else {
                    Ok("正文".into())
                }
            },
            |_, _| {},
        );
        assert!(result.is_err());
        assert!(!file.exists());
        assert_eq!(cache.chapter("book", "0").as_deref(), Some("正文"));
        let result = super::export_text(
            &file,
            &book,
            &chapters,
            Some(&mut cache),
            &cancelled,
            |chapter| {
                assert_eq!(chapter.item_id, "1");
                Ok("末章".into())
            },
            |_, _| {},
        );
        assert!(result.is_ok());
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("第0章\n\n正文"));
        assert!(text.contains("第1章\n\n末章"));
        assert!(
            super::export_text(
                &file,
                &book,
                &chapters,
                Some(&mut cache),
                &cancelled,
                |_| unreachable!(),
                |_, _| {}
            )
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    }

    #[test]
    fn cancelled_txt_export_does_not_leave_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.txt");
        let book = Book {
            book_id: "b".into(),
            title: "书".into(),
            author: "".into(),
        };
        let chapters = vec![ChapterItem {
            item_id: "1".into(),
            title: "一".into(),
            chapter_index: 0,
        }];
        let cancelled = AtomicBool::new(false);
        let result = super::export_text(
            &path,
            &book,
            &chapters,
            None,
            &cancelled,
            |_| {
                cancelled.store(true, Ordering::Relaxed);
                Ok("正文".into())
            },
            |_, _| {},
        );
        assert!(result.is_err());
        assert!(!path.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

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

    #[test]
    fn save_offline_chapter_persists_catalog_and_body_across_cache_clear() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("reader-cache.sqlite");
        let book = Book {
            book_id: "100".into(),
            title: "测试书".into(),
            author: "作者".into(),
        };
        let chapters = vec![
            ChapterItem {
                item_id: "10".into(),
                title: "第一章".into(),
                chapter_index: 0,
            },
            ChapterItem {
                item_id: "11".into(),
                title: "第二章".into(),
                chapter_index: 1,
            },
        ];
        assert!(super::save_offline_chapter(&cache, &book, &chapters, "10", "   ").is_err());
        super::save_offline_chapter(&cache, &book, &chapters, "10", "第一章离线正文").unwrap();
        let db = ReaderCache::open(&cache).unwrap();
        db.clear().unwrap();
        assert_eq!(db.book("100").unwrap().1.len(), 2);
        assert_eq!(db.chapter("100", "10").as_deref(), Some("第一章离线正文"));
    }

    #[test]
    fn book_download_job_supports_injected_synthesizer_and_worker_downloads_channel() {
        let dir = tempfile::tempdir().unwrap();
        let book = Book {
            book_id: "900".into(),
            title: "山海卷".into(),
            author: "作者".into(),
        };
        let chapters = vec![
            ChapterItem {
                item_id: "1".into(),
                title: "第一章".into(),
                chapter_index: 0,
            },
            ChapterItem {
                item_id: "2".into(),
                title: "第二章".into(),
                chapter_index: 1,
            },
        ];
        let (cmd_tx, _cmd_rx) = std::sync::mpsc::sync_channel(1);
        let (_evt_tx, evt_rx) = std::sync::mpsc::sync_channel(1);
        let (dl_tx, dl_rx) = std::sync::mpsc::sync_channel::<crate::worker::DownloadChapter>(1);
        let worker = crate::worker::WorkerHandle::from_channels_with_downloads(
            cmd_tx,
            None,
            Some(dl_tx),
            evt_rx,
        );
        let server = std::thread::spawn(move || {
            for expected in ["1", "2"] {
                let req = dl_rx
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .unwrap();
                assert_eq!(req.item, expected);
                req.reply.send(Ok(format!("章节{expected}正文。"))).unwrap();
            }
        });
        let synth: crate::read_aloud::Mp3Synthesizer = std::sync::Arc::new(|part, voice, _| {
            Ok(format!("<{}:{part}>", voice.id()).into_bytes())
        });
        let job = super::Job::start_with_synthesizer(
            super::BookDownload {
                book,
                chapters,
                source: super::ChapterSource::Online(worker.downloads_sender().unwrap()),
            },
            super::Destination::Audio(dir.path().to_path_buf(), Voice::Xiaoxiao),
            Some(synth),
        )
        .unwrap();
        let mut steps = Vec::new();
        let folder = loop {
            match job
                .events
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap()
            {
                super::Event::Progress(done) => steps.push(done),
                super::Event::Finished(res) => break res.unwrap().unwrap(),
            }
        };
        server.join().unwrap();
        assert_eq!(steps, vec![1, 2]);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn download_audio_rejects_symlink_book_subfolder() {
        let out_dir = tempfile::tempdir().unwrap();
        let protected_dir = tempfile::tempdir().unwrap();
        let book = Book {
            book_id: "900".into(),
            title: "山海卷".into(),
            author: "作者".into(),
        };
        let chapters = vec![ChapterItem {
            item_id: "1".into(),
            title: "第一章".into(),
            chapter_index: 0,
        }];
        let symlink_folder = out_dir.path().join(format!(
            "栖读 - {} - {} - {}",
            super::safe_name(&book.title),
            super::name_key(&book.book_id, 8),
            Voice::Xiaoxiao.provider_id()
        ));
        std::os::unix::fs::symlink(protected_dir.path(), &symlink_folder).unwrap();

        let mut map = std::collections::HashMap::new();
        map.insert("1".into(), "第一章正文。".into());
        let synth: crate::read_aloud::Mp3Synthesizer =
            std::sync::Arc::new(|part, _, _| Ok(part.as_bytes().to_vec()));

        let job = super::Job::start_with_synthesizer(
            super::BookDownload {
                book,
                chapters,
                source: super::ChapterSource::Local(map),
            },
            super::Destination::Audio(out_dir.path().to_path_buf(), Voice::Xiaoxiao),
            Some(synth),
        )
        .unwrap();

        let result = loop {
            match job
                .events
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap()
            {
                super::Event::Progress(_) => {}
                super::Event::Finished(res) => break res,
            }
        };
        assert!(
            result.is_err(),
            "whole-book audio export must reject a symlinked book subfolder"
        );
        assert_eq!(
            std::fs::read_dir(protected_dir.path()).unwrap().count(),
            0,
            "must never write MP3 files through a symlinked book subfolder"
        );
    }
}

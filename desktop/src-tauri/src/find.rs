use crate::local_reader::PreviewLibrary;
use hongguo_reader_demo::local_books::ParsedBook;
use serde::Serialize;
use std::sync::atomic::Ordering;

pub(super) fn scan_cached(
    path: &std::path::Path,
    id: &str,
    catalog: &[hongguo_reader_demo::model::ChapterItem],
    query: &str,
    cancelled: impl Fn() -> bool,
) -> Result<FindReport, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("请输入要查找的文字".into());
    }
    let mut report = FindReport {
        total: catalog.len(),
        scanned: 0,
        hits: Vec::new(),
        truncated: false,
    };
    if cancelled() {
        return Err("搜索已取消".into());
    }
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(report);
    }
    // Never use ReaderCache::open/get here: those create tables and update LRU timestamps.
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
    let _ = db.busy_timeout(std::time::Duration::from_secs(5));
    let mut body = db.prepare_cached("SELECT COALESCE((SELECT payload FROM offline_v1 WHERE book=?1 AND item=?2), (SELECT payload FROM reading_v1 WHERE book=?1 AND item=?2))").map_err(|e| e.to_string())?;
    for chapter in catalog {
        if cancelled() {
            return Err("搜索已取消".into());
        }
        let payload: Option<Vec<u8>> = body
            .query_row((id, &chapter.item_id), |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if let Some(payload) = payload {
            let text = String::from_utf8(payload).map_err(|e| e.to_string())?;
            report.scanned += 1;
            append_matches(
                &mut report,
                &chapter.item_id,
                &chapter.title,
                &text,
                query,
                &cancelled,
            )?;
        }
    }
    if cancelled() {
        return Err("搜索已取消".into());
    }
    Ok(report)
}

#[derive(Serialize)]
pub struct FindHit {
    chapter_id: String,
    chapter_title: String,
    start: usize,
    end: usize,
    excerpt: String,
}

#[derive(Serialize)]
pub struct FindReport {
    total: usize,
    scanned: usize,
    hits: Vec<FindHit>,
    truncated: bool,
}

fn scan(
    book: &ParsedBook,
    query: &str,
    cancelled: impl Fn() -> bool,
) -> Result<FindReport, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("请输入要查找的文字".into());
    }
    let mut report = FindReport {
        total: book.chapters.len(),
        scanned: 0,
        hits: Vec::new(),
        truncated: false,
    };
    for chapter in &book.chapters {
        if cancelled() {
            return Err("搜索已取消".into());
        }
        report.scanned += 1;
        append_matches(
            &mut report,
            &chapter.item_id,
            &chapter.title,
            &chapter.text,
            query,
            &cancelled,
        )?;
    }
    if cancelled() {
        return Err("搜索已取消".into());
    }
    Ok(report)
}

fn append_matches(
    report: &mut FindReport,
    id: &str,
    title: &str,
    text: &str,
    query: &str,
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    for (start, matched) in text.match_indices(query) {
        if cancelled() {
            return Err("搜索已取消".into());
        }
        if report.hits.len() == 200 {
            report.truncated = true;
            break;
        }
        let end = start + matched.len();
        let left = text[..start]
            .char_indices()
            .rev()
            .nth(23)
            .map_or(0, |(i, _)| i);
        let right = text[end..]
            .char_indices()
            .nth(24)
            .map_or(text.len(), |(i, _)| end + i);
        let excerpt = format!(
            "{}{}{}",
            if left > 0 { "…" } else { "" },
            text[left..right]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            if right < text.len() { "…" } else { "" }
        );
        report.hits.push(FindHit {
            chapter_id: id.to_owned(),
            chapter_title: title.to_owned(),
            start,
            end,
            excerpt,
        });
    }
    Ok(())
}

impl PreviewLibrary {
    fn find_cached(&self, id: &str, query: &str, generation: u64) -> Result<FindReport, String> {
        let catalog = self.online_find_catalog(id)?;
        let root = self.root.as_ref().ok_or("未连接书库")?;
        scan_cached(
            &root.join("reader-cache.sqlite"),
            id,
            &catalog,
            query,
            || self.find_generation.load(Ordering::Relaxed) != generation,
        )
    }

    pub(super) fn find(
        &self,
        id: &str,
        query: &str,
        generation: u64,
    ) -> Result<FindReport, String> {
        let library = self.library()?;
        let saved = library
            .books
            .iter()
            .find(|saved| saved.book.book_id == id)
            .ok_or("书籍不在书库中")?;
        if matches!(
            saved.origin,
            hongguo_reader_demo::library::BookOrigin::Hongguo
        ) {
            return self.find_cached(id, query, generation);
        }
        self.with_local_book(id, |_, book| {
            scan(book, query, || {
                self.find_generation.load(Ordering::Relaxed) != generation
            })
        })
    }
}

#[tauri::command]
pub async fn local_find(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
    query: String,
) -> Result<FindReport, String> {
    let library = state.inner().clone()?;
    let generation = library
        .find_generation
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1);
    tauri::async_runtime::spawn_blocking(move || library.find(&book_id, &query, generation))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_local_find(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
) -> Result<(), String> {
    state
        .inner()
        .as_ref()
        .map_err(Clone::clone)?
        .find_generation
        .fetch_add(1, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{library::LocalFormat, local_books::LocalChapter};

    #[test]
    fn cached_find_reads_offline_first_in_catalog_order_without_writes_or_network() {
        use hongguo_reader_demo::model::ChapterItem;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reader-cache.sqlite");
        let catalog: Vec<_> = (0..4)
            .map(|i| ChapterItem {
                item_id: i.to_string(),
                title: format!("第{i}章"),
                chapter_index: i,
            })
            .collect();
        assert_eq!(
            scan_cached(&path, "book", &catalog, "星光", || false)
                .unwrap()
                .scanned,
            0
        );
        assert!(!path.exists());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE reading_v1(book TEXT,item TEXT,payload BLOB,touched INTEGER); CREATE TABLE offline_v1(book TEXT,item TEXT,payload BLOB);
            INSERT INTO reading_v1 VALUES ('book','0',CAST('过期星光' AS BLOB),7),('book','1',CAST('甲😀星光' AS BLOB),8),('other','2',CAST('星光' AS BLOB),9),('book','orphan',CAST('星光' AS BLOB),10);
            INSERT INTO offline_v1 VALUES ('book','0',CAST('下载星光' AS BLOB)),('book','3',CAST('星光星光' AS BLOB));").unwrap();
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        let report = scan_cached(&path, "book", &catalog, " 星光 ", || false).unwrap();
        assert_eq!(
            (report.total, report.scanned, report.truncated),
            (4, 3, false)
        );
        assert_eq!(
            report
                .hits
                .iter()
                .map(|h| (h.chapter_id.as_str(), h.start, h.end))
                .collect::<Vec<_>>(),
            vec![("0", 6, 12), ("1", 7, 13), ("3", 0, 6), ("3", 6, 12)]
        );
        assert_eq!(report.hits[0].excerpt, "下载星光");
        assert!(scan_cached(&path, "book", &catalog, "星光", || true).is_err());
        assert!(scan_cached(&path, "book", &catalog, " ", || false).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute(
            "UPDATE offline_v1 SET payload=?1 WHERE item='3'",
            ["星光".repeat(205).as_bytes()],
        )
        .unwrap();
        drop(db);
        let report = scan_cached(&path, "book", &catalog, "星光", || false).unwrap();
        assert_eq!(report.hits.len(), 200);
        assert!(report.truncated);
        std::fs::write(&path, b"not sqlite").unwrap();
        assert!(scan_cached(&path, "book", &catalog, "星光", || false).is_err());
    }

    fn book() -> ParsedBook {
        ParsedBook {
            format: LocalFormat::Txt,
            title: "手记".into(),
            author: "".into(),
            chapters: vec![
                LocalChapter {
                    item_id: "0".into(),
                    title: "第一章".into(),
                    text: "甲😀星光。\n星光.*星光".into(),
                },
                LocalChapter {
                    item_id: "1".into(),
                    title: "第二章".into(),
                    text: "后来星光。".into(),
                },
            ],
        }
    }

    #[test]
    fn scan_preserves_utf8_offsets_and_catalog_order_with_literal_matching() {
        let report = scan(&book(), " 星光 ", || false).unwrap();
        assert_eq!(
            (report.scanned, report.total, report.truncated),
            (2, 2, false)
        );
        assert_eq!(
            report
                .hits
                .iter()
                .map(|h| (h.chapter_id.as_str(), h.start, h.end))
                .collect::<Vec<_>>(),
            vec![("0", 7, 13), ("0", 17, 23), ("0", 25, 31), ("1", 6, 12)]
        );
        assert_eq!(report.hits[0].chapter_title, "第一章");
        assert_eq!(report.hits[0].excerpt, "甲😀星光。 星光.*星光");
        assert_eq!(scan(&book(), ".*", || false).unwrap().hits.len(), 1);
        assert!(scan(&book(), "missing", || false).unwrap().hits.is_empty());
        assert!(scan(&book(), " \n ", || false).is_err());
    }

    #[test]
    fn searches_only_connected_local_books_without_writing_library_or_progress() {
        use hongguo_reader_demo::{
            library::Library,
            local_books::{ImportInput, commit_book, prepare_book},
        };
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.txt");
        std::fs::write(
            &source,
            "第一章 起点\n\n甲😀星光。\n\n第二章 渡口\n\n后来星光。\n",
        )
        .unwrap();
        let book = commit_book(
            directory.path(),
            prepare_book(ImportInput::File(source)).unwrap(),
            "手记".into(),
        )
        .unwrap();
        let id = book.book.book_id.clone();
        let path = directory.path().join("library.json");
        let mut library = Library::open(path.clone()).unwrap();
        library.register_local(book.book, book.format);
        library.save().unwrap();
        let original = std::fs::read(&path).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let result = reader.find(&id, "星光", 0).unwrap();
        assert_eq!((result.scanned, result.total, result.hits.len()), (2, 2, 2));
        reader
            .with_local_book(&id, |_, book| {
                for hit in &result.hits {
                    let chapter = book
                        .chapters
                        .iter()
                        .find(|c| c.item_id == hit.chapter_id)
                        .unwrap();
                    assert_eq!(&chapter.text[hit.start..hit.end], "星光");
                }
                Ok(())
            })
            .unwrap();
        assert!(reader.find("unknown", "星光", 0).is_err());
        reader.find_generation.store(1, Ordering::Relaxed);
        assert_eq!(reader.find(&id, "星光", 0).err().unwrap(), "搜索已取消");
        assert!(reader.find(&id, "星光", 1).is_ok());
        assert!(
            PreviewLibrary::open(None, &[])
                .unwrap()
                .find(&id, "星光", 0)
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(!directory.path().join("preview-backups").exists());
    }

    #[test]
    fn scan_caps_results_and_can_cancel_before_or_during_a_chapter() {
        let mut book = book();
        book.chapters[0].text = "星光".repeat(200);
        let report = scan(&book, "星光", || false).unwrap();
        assert_eq!(report.hits.len(), 200);
        assert!(report.truncated);
        assert_eq!(report.scanned, 2);
        assert!(scan(&book, "星光", || true).is_err());
        let checked = std::cell::Cell::new(0);
        assert!(
            scan(&book, "星光", || {
                checked.set(checked.get() + 1);
                checked.get() > 5
            })
            .is_err()
        );
    }
}

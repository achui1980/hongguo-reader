//! Online reading cache and explicitly downloaded chapters.
use crate::model::{Book, ChapterItem};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

const MAX_PAYLOAD_BYTES: i64 = 64 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloaded_chapter_and_catalog_survive_cache_clear_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reader.sqlite");
        let book = Book {
            book_id: "100".into(),
            title: "示例".into(),
            author: "作者".into(),
        };
        let chapter = ChapterItem {
            item_id: "200".into(),
            title: "第一章".into(),
            chapter_index: 0,
        };
        let mut cache = ReaderCache::open(&path).unwrap();
        cache.put_chapter("100", "201", "临时正文");
        cache
            .save_offline(&book, &[chapter], "200", "已下载正文")
            .unwrap();
        cache.clear().unwrap();
        drop(cache);

        let cache = ReaderCache::open(&path).unwrap();
        assert_eq!(cache.book("100").unwrap().1[0].item_id, "200");
        assert!(cache.has_chapter("100", "200"));
        assert_eq!(cache.chapter("100", "200").as_deref(), Some("已下载正文"));
        assert!(cache.chapter("100", "201").is_none());
    }
}

pub(crate) struct ReaderCache(Connection);

impl ReaderCache {
    pub(crate) fn open(path: &Path) -> Option<Self> {
        std::fs::create_dir_all(path.parent()?).ok()?;
        let db = Connection::open(path).ok()?;
        let _ = db.busy_timeout(std::time::Duration::from_secs(5));
        db.execute_batch(
            "PRAGMA auto_vacuum = FULL;
             CREATE TABLE IF NOT EXISTS reading_v1 (
                book TEXT NOT NULL, item TEXT NOT NULL, payload BLOB NOT NULL,
                touched INTEGER NOT NULL, PRIMARY KEY (book, item)
             );
             CREATE INDEX IF NOT EXISTS reading_v1_recency ON reading_v1(touched);
             CREATE TABLE IF NOT EXISTS offline_v1 (
                book TEXT NOT NULL, item TEXT NOT NULL, payload BLOB NOT NULL,
                PRIMARY KEY (book, item)
             );",
        )
        .ok()?;
        Some(Self(db))
    }

    pub(crate) fn book(&self, id: &str) -> Option<(Book, Vec<ChapterItem>)> {
        let data = self.get(id, "").or_else(|| self.offline(id, ""))?;
        let (book, chapters): (Book, Vec<ChapterItem>) = serde_json::from_slice(&data).ok()?;
        (book.book_id == id).then_some((book, chapters))
    }

    pub(crate) fn put_book(&mut self, book: &Book, chapters: &[ChapterItem]) -> bool {
        if let Ok(data) = serde_json::to_vec(&(book, chapters)) {
            return self.put(&book.book_id, "", &data).is_ok();
        }
        false
    }

    pub(crate) fn chapter(&self, book: &str, item: &str) -> Option<String> {
        String::from_utf8(self.offline(book, item).or_else(|| self.get(book, item))?).ok()
    }

    pub(crate) fn has_chapter(&self, book: &str, item: &str) -> bool {
        self.0
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM reading_v1 WHERE book = ?1 AND item = ?2
                               UNION ALL SELECT 1 FROM offline_v1 WHERE book = ?1 AND item = ?2)",
                params![book, item],
                |row| row.get(0),
            )
            .unwrap_or(false)
    }

    pub(crate) fn put_chapter(&mut self, book: &str, item: &str, text: &str) {
        let _ = self.put(book, item, text.as_bytes());
    }

    pub(crate) fn save_offline(
        &mut self,
        book: &Book,
        chapters: &[ChapterItem],
        item: &str,
        text: &str,
    ) -> rusqlite::Result<()> {
        let metadata = serde_json::to_vec(&(book, chapters))
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO offline_v1 (book, item, payload) VALUES (?1, '', ?2), (?1, ?3, ?4)",
            params![book.book_id, metadata, item, text.as_bytes()],
        )?;
        tx.commit()
    }

    fn offline(&self, book: &str, item: &str) -> Option<Vec<u8>> {
        self.0
            .query_row(
                "SELECT payload FROM offline_v1 WHERE book = ?1 AND item = ?2",
                params![book, item],
                |row| row.get(0),
            )
            .ok()
    }

    pub(crate) fn has_offline_chapter(&self, book: &str, item: &str) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM offline_v1 WHERE book = ?1 AND item = ?2)",
            params![book, item],
            |row| row.get(0),
        )
    }

    pub(crate) fn save_offline_catalog(
        &self,
        book: &Book,
        chapters: &[ChapterItem],
    ) -> rusqlite::Result<()> {
        let data = serde_json::to_vec(&(book, chapters))
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        self.pin(&book.book_id, "", &data)
    }

    pub(crate) fn save_offline_body(
        &self,
        book: &str,
        item: &str,
        text: &str,
    ) -> rusqlite::Result<()> {
        self.pin(book, item, text.as_bytes())
    }

    fn pin(&self, book: &str, item: &str, data: &[u8]) -> rusqlite::Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO offline_v1 (book, item, payload) VALUES (?1, ?2, ?3)",
            params![book, item, data],
        )?;
        Ok(())
    }

    pub(crate) fn clear(&self) -> rusqlite::Result<()> {
        self.0.execute("DELETE FROM reading_v1", [])?;
        Ok(())
    }

    fn get(&self, book: &str, item: &str) -> Option<Vec<u8>> {
        let data = self
            .0
            .query_row(
                "SELECT payload FROM reading_v1 WHERE book = ?1 AND item = ?2",
                params![book, item],
                |row| row.get(0),
            )
            .optional()
            .ok()??;
        let _ = self.0.execute(
            "UPDATE reading_v1 SET touched = (SELECT COALESCE(MAX(touched), 0) + 1 FROM reading_v1)
             WHERE book = ?1 AND item = ?2",
            params![book, item],
        );
        Some(data)
    }

    fn put(&mut self, book: &str, item: &str, payload: &[u8]) -> rusqlite::Result<()> {
        if payload.len() > MAX_PAYLOAD_BYTES as usize {
            return Ok(());
        }
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO reading_v1 (book, item, payload, touched)
             VALUES (?1, ?2, ?3, (SELECT COALESCE(MAX(touched), 0) + 1 FROM reading_v1))",
            params![book, item, payload],
        )?;
        tx.execute(
            "DELETE FROM reading_v1 WHERE rowid IN (
                SELECT rowid FROM (
                    SELECT rowid, SUM(LENGTH(payload)) OVER (ORDER BY touched DESC) AS bytes
                    FROM reading_v1
                ) WHERE bytes > ?1
             )",
            [MAX_PAYLOAD_BYTES],
        )?;
        tx.commit()
    }
}

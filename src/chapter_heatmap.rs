use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::path::Path;

pub struct CachedBodies(Connection);

impl CachedBodies {
    pub fn open(path: &Path) -> Result<Option<Self>, String> {
        if !path.try_exists().map_err(|error| error.to_string())? {
            return Ok(None);
        }
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| error.to_string())?;
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| error.to_string())?;
        Ok(Some(Self(connection)))
    }

    pub fn body(&self, book: &str, item: &str) -> Result<Option<String>, String> {
        let body: Option<Vec<u8>> = self
            .0
            .prepare_cached(
                "SELECT COALESCE((SELECT payload FROM offline_v1 WHERE book=?1 AND item=?2),
                             (SELECT payload FROM reading_v1 WHERE book=?1 AND item=?2))",
            )
            .and_then(|mut statement| statement.query_row((book, item), |row| row.get(0)))
            .map_err(|error| error.to_string())?;
        body.map(String::from_utf8)
            .transpose()
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ScoreScope {
    pub book_id: String,
    pub item_id: String,
    pub base_url: String,
    pub model: String,
    pub rubric_version: u32,
}

pub struct ScoreKey {
    pub scope: ScoreScope,
    pub body_sha256: [u8; 32],
}

impl ScoreKey {
    pub fn new(scope: ScoreScope, body: &str) -> Self {
        Self {
            scope,
            body_sha256: Sha256::digest(body.as_bytes()).into(),
        }
    }
}

pub struct ScoreCache(Connection);

impl ScoreCache {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let connection = Connection::open(path)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS chapter_scores (
            id INTEGER PRIMARY KEY AUTOINCREMENT, book TEXT NOT NULL, item TEXT NOT NULL,
            base TEXT NOT NULL, model TEXT NOT NULL, rubric INTEGER NOT NULL, hash BLOB NOT NULL,
            score INTEGER NOT NULL CHECK(score BETWEEN 1 AND 5),
            UNIQUE(book,item,base,model,rubric,hash));",
        )?;
        Ok(Self(connection))
    }

    pub fn lookup(&self, key: &ScoreKey) -> rusqlite::Result<Option<u8>> {
        let scope = &key.scope;
        self.0
            .query_row(
                "SELECT score FROM chapter_scores
                 WHERE book=?1 AND item=?2 AND base=?3 AND model=?4 AND rubric=?5 AND hash=?6",
                params![
                    scope.book_id,
                    scope.item_id,
                    scope.base_url,
                    scope.model,
                    scope.rubric_version,
                    &key.body_sha256[..]
                ],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn latest(&self, scope: &ScoreScope) -> rusqlite::Result<Option<u8>> {
        self.0
            .query_row(
                "SELECT score FROM chapter_scores
                 WHERE book=?1 AND item=?2 AND base=?3 AND model=?4 AND rubric=?5
                 ORDER BY id DESC LIMIT 1",
                params![
                    scope.book_id,
                    scope.item_id,
                    scope.base_url,
                    scope.model,
                    scope.rubric_version
                ],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn store(&self, key: &ScoreKey, score: u8) -> rusqlite::Result<()> {
        let scope = &key.scope;
        self.0.execute(
            "INSERT OR REPLACE INTO chapter_scores(book,item,base,model,rubric,hash,score)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                scope.book_id,
                scope.item_id,
                scope.base_url,
                scope.model,
                scope.rubric_version,
                &key.body_sha256[..],
                score
            ],
        )?;
        Ok(())
    }
}

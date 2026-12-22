use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ai_model::AiError;

pub const SUMMARY_PROMPT_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChapterPacing {
    Climax,
    Plot,
    Setup,
    Filler,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterBeat {
    pub name: String,
    pub action: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterSummary {
    pub pacing: ChapterPacing,
    pub headline: String,
    pub events: Vec<String>,
    pub characters: Vec<CharacterBeat>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryScope {
    pub book_id: String,
    pub item_id: String,
    pub base_url: String,
    pub model: String,
    pub prompt_version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryKey {
    pub scope: SummaryScope,
    pub body_sha256: String,
}

impl SummaryKey {
    pub fn new(scope: SummaryScope, body: &str) -> Self {
        use std::fmt::Write;
        let mut body_sha256 = String::with_capacity(64);
        for byte in Sha256::digest(body.as_bytes()) {
            write!(&mut body_sha256, "{byte:02x}").expect("writing to String cannot fail");
        }
        Self { scope, body_sha256 }
    }
}

pub struct SummaryCache {
    db: Connection,
}

const MAX_HEADLINE_CHARS: usize = 80;
const MAX_EVENT_CHARS: usize = 120;
const MAX_EVENTS: usize = 4;
const MAX_CHARACTER_NAME_CHARS: usize = 40;
const MAX_CHARACTER_ACTION_CHARS: usize = 80;
const MAX_CHARACTERS: usize = 8;

#[derive(Deserialize)]
struct RawSummary {
    pacing: ChapterPacing,
    headline: String,
    events: Vec<String>,
    #[serde(default)]
    characters: Vec<CharacterBeat>,
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    input.chars().take(max_chars).collect()
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

fn strip_think_blocks(input: &str) -> String {
    const OPEN: &str = "<think>";
    const CLOSE: &str = "</think>";
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = find_ascii_case_insensitive(rest, OPEN) {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + OPEN.len()..];
        if let Some(end) = find_ascii_case_insensitive(after_open, CLOSE) {
            rest = &after_open[end + CLOSE.len()..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn balanced_json_object_at(input: &str) -> Option<&str> {
    debug_assert!(input.starts_with('{'));
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, ch) in input.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&input[..offset + ch.len_utf8()]);
                }
            }
            _ => {}
        }
    }
    None
}

fn decode_raw_summary(trimmed: &str) -> Result<RawSummary, AiError> {
    if let Ok(raw) = serde_json::from_str::<RawSummary>(trimmed) {
        return Ok(raw);
    }
    let mut cursor = trimmed;
    while let Some(start) = cursor.find('{') {
        let from_brace = &cursor[start..];
        if let Some(slice) = balanced_json_object_at(from_brace)
            && let Ok(raw) = serde_json::from_str::<RawSummary>(slice)
        {
            return Ok(raw);
        }
        cursor = &from_brace[1..];
    }
    Err(AiError::Response)
}

pub fn parse_summary(text: &str) -> Result<ChapterSummary, AiError> {
    let stripped;
    let trimmed = if find_ascii_case_insensitive(text, "<think>").is_some() {
        stripped = strip_think_blocks(text);
        stripped.trim()
    } else {
        text.trim()
    };
    if trimmed.is_empty() {
        return Err(AiError::Response);
    }
    let raw = decode_raw_summary(trimmed)?;

    let headline = truncate_chars(raw.headline.trim(), MAX_HEADLINE_CHARS);
    if headline.is_empty() {
        return Err(AiError::Response);
    }

    let events: Vec<String> = raw
        .events
        .into_iter()
        .filter_map(|item| {
            let trimmed_item = item.trim();
            (!trimmed_item.is_empty()).then(|| truncate_chars(trimmed_item, MAX_EVENT_CHARS))
        })
        .take(MAX_EVENTS)
        .collect();
    if events.is_empty() {
        return Err(AiError::Response);
    }

    let characters: Vec<CharacterBeat> = raw
        .characters
        .into_iter()
        .filter_map(|beat| {
            let name = beat.name.trim();
            let action = beat.action.trim();
            if name.is_empty() || action.is_empty() {
                return None;
            }
            Some(CharacterBeat {
                name: truncate_chars(name, MAX_CHARACTER_NAME_CHARS),
                action: truncate_chars(action, MAX_CHARACTER_ACTION_CHARS),
            })
        })
        .take(MAX_CHARACTERS)
        .collect();

    Ok(ChapterSummary {
        pacing: raw.pacing,
        headline,
        events,
        characters,
    })
}

impl SummaryCache {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS chapter_summaries (
                book_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                body_sha256 TEXT NOT NULL,
                base_url TEXT NOT NULL,
                model TEXT NOT NULL,
                prompt_version INTEGER NOT NULL,
                summary_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (book_id, item_id, body_sha256, base_url, model, prompt_version)
            );
            CREATE INDEX IF NOT EXISTS idx_chapter_summaries_book
                ON chapter_summaries (book_id);",
        )?;
        Ok(Self { db })
    }

    pub fn lookup(&self, key: &SummaryKey) -> rusqlite::Result<Option<ChapterSummary>> {
        let raw: Option<String> = self
            .db
            .query_row(
                "SELECT summary_json FROM chapter_summaries
                 WHERE book_id = ?1
                   AND item_id = ?2
                   AND body_sha256 = ?3
                   AND base_url = ?4
                   AND model = ?5
                   AND prompt_version = ?6",
                params![
                    key.scope.book_id,
                    key.scope.item_id,
                    key.body_sha256,
                    key.scope.base_url,
                    key.scope.model,
                    key.scope.prompt_version,
                ],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|json| parse_summary(&json).ok()))
    }

    pub fn latest(&self, scope: &SummaryScope) -> rusqlite::Result<Option<ChapterSummary>> {
        let raw: Option<String> = self
            .db
            .query_row(
                "SELECT summary_json FROM chapter_summaries
                 WHERE book_id = ?1
                   AND item_id = ?2
                   AND base_url = ?3
                   AND model = ?4
                   AND prompt_version = ?5
                 ORDER BY updated_at DESC, rowid DESC
                 LIMIT 1",
                params![
                    scope.book_id,
                    scope.item_id,
                    scope.base_url,
                    scope.model,
                    scope.prompt_version,
                ],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|json| parse_summary(&json).ok()))
    }

    pub fn store(&self, key: &SummaryKey, summary: &ChapterSummary) -> rusqlite::Result<()> {
        let summary_json = serde_json::to_string(summary)
            .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        self.db.execute(
            "INSERT INTO chapter_summaries
             (book_id, item_id, body_sha256, base_url, model, prompt_version, summary_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(book_id, item_id, body_sha256, base_url, model, prompt_version)
             DO UPDATE SET summary_json = excluded.summary_json, updated_at = excluded.updated_at",
            params![
                key.scope.book_id,
                key.scope.item_id,
                key.body_sha256,
                key.scope.base_url,
                key.scope.model,
                key.scope.prompt_version,
                summary_json,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn delete_book(&self, book_id: &str) -> rusqlite::Result<()> {
        self.db.execute(
            "DELETE FROM chapter_summaries WHERE book_id = ?1",
            params![book_id],
        )?;
        Ok(())
    }

    pub fn retain_books<'a>(
        &self,
        keep_book_ids: impl IntoIterator<Item = &'a str>,
    ) -> rusqlite::Result<()> {
        let keep: std::collections::HashSet<&str> = keep_book_ids.into_iter().collect();
        let mut stmt = self
            .db
            .prepare("SELECT DISTINCT book_id FROM chapter_summaries")?;
        let existing: Vec<String> = stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for book_id in existing {
            if !keep.contains(book_id.as_str()) {
                self.delete_book(&book_id)?;
            }
        }
        Ok(())
    }

    pub fn clear_all(&self) -> rusqlite::Result<()> {
        self.db.execute("DELETE FROM chapter_summaries", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chapter_heatmap::{ScoreCache, ScoreKey, ScoreScope};

    fn sample_scope(book_id: &str, item_id: &str) -> SummaryScope {
        SummaryScope {
            book_id: book_id.into(),
            item_id: item_id.into(),
            base_url: "https://api.example.com/v1".into(),
            model: "deepseek-chat".into(),
            prompt_version: SUMMARY_PROMPT_VERSION,
        }
    }

    #[test]
    fn parses_fenced_think_or_embedded_summary_json_and_normalizes_bounds() {
        let long_headline = format!("  {}  ", "纲".repeat(95));
        let long_event = format!("  {}  ", "事".repeat(140));
        let long_name = format!(" {} ", "名".repeat(50));
        let long_action = format!(" {} ", "动".repeat(100));
        let mut raw_characters = vec![
            serde_json::json!({ "name": " 沈砚 ", "action": " 借空书箱诱出暗桩 " }),
            serde_json::json!({ "name": "   ", "action": "无效空名应被过滤" }),
            serde_json::json!({ "name": "青竹伞客", "action": "   " }),
            serde_json::json!({ "name": long_name, "action": long_action }),
        ];
        for idx in 0..8 {
            raw_characters.push(serde_json::json!({
                "name": format!("配角{idx}"),
                "action": format!("动向{idx}"),
            }));
        }
        let body_json = serde_json::json!({
            "pacing": "climax",
            "headline": long_headline,
            "events": [
                "  沈砚携空书箱在雨夜渡口候船  ",
                "",
                "   ",
                long_event,
                "两人于江心交手并揭开旧案信物",
                "第四件关键推进",
                "第五件超出上限应被截断"
            ],
            "characters": raw_characters,
        });
        let raw = format!(
            "<think>先思考：{{\"pacing\":\"filler\",\"headline\":\"干扰项\",\"events\":[\"不应读取\"]}}</think>\n下面是本章总结：\n```json\n{}\n```\n以上完毕。",
            serde_json::to_string_pretty(&body_json).unwrap()
        );

        let parsed = parse_summary(&raw).unwrap();
        assert_eq!(parsed.pacing, ChapterPacing::Climax);
        assert_eq!(parsed.headline.chars().count(), 80);
        assert_eq!(parsed.headline, "纲".repeat(80));
        assert_eq!(parsed.events.len(), 4);
        assert_eq!(parsed.events[0], "沈砚携空书箱在雨夜渡口候船");
        assert_eq!(parsed.events[1].chars().count(), 120);
        assert_eq!(parsed.events[1], "事".repeat(120));
        assert_eq!(parsed.events[2], "两人于江心交手并揭开旧案信物");
        assert_eq!(parsed.events[3], "第四件关键推进");

        assert_eq!(parsed.characters.len(), 8);
        assert_eq!(
            parsed.characters[0],
            CharacterBeat {
                name: "沈砚".into(),
                action: "借空书箱诱出暗桩".into(),
            }
        );
        assert_eq!(parsed.characters[1].name.chars().count(), 40);
        assert_eq!(parsed.characters[1].name, "名".repeat(40));
        assert_eq!(parsed.characters[1].action.chars().count(), 80);
        assert_eq!(parsed.characters[1].action, "动".repeat(80));

        for (raw_pacing, expected) in [
            ("climax", ChapterPacing::Climax),
            ("plot", ChapterPacing::Plot),
            ("setup", ChapterPacing::Setup),
            ("filler", ChapterPacing::Filler),
        ] {
            let item = parse_summary(&format!(
                r#"{{"pacing":"{raw_pacing}","headline":"简短梗概","events":["事件一"]}}"#
            ))
            .unwrap();
            assert_eq!(item.pacing, expected);
            assert!(item.characters.is_empty());
        }
    }

    #[test]
    fn rejects_invalid_pacing_empty_headline_or_empty_events() {
        assert_eq!(parse_summary("   "), Err(AiError::Response));
        assert_eq!(
            parse_summary(
                "<think>{\"pacing\":\"plot\",\"headline\":\"未闭合\",\"events\":[\"a\"]}"
            ),
            Err(AiError::Response)
        );
        assert_eq!(
            parse_summary(
                r#"{"pacing":"unknown","headline":"标题","events":["事件"],"characters":[]}"#
            ),
            Err(AiError::Response)
        );
        assert_eq!(
            parse_summary(
                r#"{"pacing":"plot","headline":"   ","events":["事件"],"characters":[]}"#
            ),
            Err(AiError::Response)
        );
        assert_eq!(
            parse_summary(
                r#"{"pacing":"setup","headline":"标题","events":["  ",""],"characters":[]}"#
            ),
            Err(AiError::Response)
        );
        assert_eq!(
            parse_summary(r#"{"pacing":"filler","headline":"标题","events":[],"characters":[]}"#),
            Err(AiError::Response)
        );
    }

    #[test]
    fn coexists_with_heatmap_scores_and_supports_lookup_latest_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("ai-chapter-scores.sqlite");

        let scores = ScoreCache::open(&db_path).unwrap();
        let summaries = SummaryCache::open(&db_path).unwrap();

        let score_key = ScoreKey::new(
            ScoreScope {
                book_id: "book-a".into(),
                item_id: "ch-1".into(),
                base_url: "https://api.example.com/v1".into(),
                model: "deepseek-chat".into(),
                rubric_version: 1,
            },
            "正文 v1",
        );
        scores.store(&score_key, 4).unwrap();

        let scope_a = sample_scope("book-a", "ch-1");
        let key_v1 = SummaryKey::new(scope_a.clone(), "正文 v1");
        let summary_v1 = ChapterSummary {
            pacing: ChapterPacing::Setup,
            headline: "旧版梗概".into(),
            events: vec!["事件一".into()],
            characters: vec![],
        };
        summaries.store(&key_v1, &summary_v1).unwrap();
        assert_eq!(summaries.lookup(&key_v1).unwrap(), Some(summary_v1.clone()));

        let key_v2 = SummaryKey::new(scope_a.clone(), "正文 v2");
        assert_eq!(summaries.lookup(&key_v2).unwrap(), None);
        assert_eq!(summaries.latest(&scope_a).unwrap(), Some(summary_v1));

        let summary_v2 = ChapterSummary {
            pacing: ChapterPacing::Plot,
            headline: "新版梗概".into(),
            events: vec!["新版事件".into()],
            characters: vec![CharacterBeat {
                name: "沈砚".into(),
                action: "登船".into(),
            }],
        };
        summaries.store(&key_v2, &summary_v2).unwrap();
        assert_eq!(
            summaries.latest(&scope_a).unwrap(),
            Some(summary_v2.clone())
        );

        let scope_b = sample_scope("book-b", "ch-1");
        summaries
            .store(&SummaryKey::new(scope_b.clone(), "另一本书"), &summary_v2)
            .unwrap();
        let scope_c = sample_scope("book-c", "ch-1");
        summaries
            .store(&SummaryKey::new(scope_c.clone(), "第三本书"), &summary_v2)
            .unwrap();

        summaries.delete_book("book-b").unwrap();
        assert_eq!(summaries.latest(&scope_b).unwrap(), None);
        assert!(summaries.latest(&scope_a).unwrap().is_some());

        summaries.retain_books(["book-a"]).unwrap();
        assert_eq!(summaries.latest(&scope_c).unwrap(), None);
        assert_eq!(summaries.lookup(&key_v2).unwrap(), Some(summary_v2));
        assert_eq!(scores.lookup(&score_key).unwrap(), Some(4));

        summaries.clear_all().unwrap();
        assert_eq!(summaries.lookup(&key_v2).unwrap(), None);
        assert_eq!(summaries.latest(&scope_a).unwrap(), None);
        assert_eq!(scores.lookup(&score_key).unwrap(), Some(4));
    }

    #[test]
    fn tampered_or_invalid_cached_summary_json_returns_none_on_lookup_and_latest() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("ai-chapter-scores.sqlite");
        let summaries = SummaryCache::open(&db_path).unwrap();

        let scope_corrupt = sample_scope("book-tamper", "ch-corrupt");
        let key_corrupt = SummaryKey::new(scope_corrupt.clone(), "正文A");

        let scope_empty_events = sample_scope("book-tamper", "ch-empty-events");
        let key_empty_events = SummaryKey::new(scope_empty_events.clone(), "正文B");

        let scope_unnormalized = sample_scope("book-tamper", "ch-unnormalized");
        let key_unnormalized = SummaryKey::new(scope_unnormalized.clone(), "正文C");

        let raw_conn = Connection::open(&db_path).unwrap();
        raw_conn
            .execute(
                "INSERT INTO chapter_summaries
                 (book_id, item_id, body_sha256, base_url, model, prompt_version, summary_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 100)",
                params![
                    key_corrupt.scope.book_id,
                    key_corrupt.scope.item_id,
                    key_corrupt.body_sha256,
                    key_corrupt.scope.base_url,
                    key_corrupt.scope.model,
                    key_corrupt.scope.prompt_version,
                    "{not-valid-json",
                ],
            )
            .unwrap();

        raw_conn
            .execute(
                "INSERT INTO chapter_summaries
                 (book_id, item_id, body_sha256, base_url, model, prompt_version, summary_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 101)",
                params![
                    key_empty_events.scope.book_id,
                    key_empty_events.scope.item_id,
                    key_empty_events.body_sha256,
                    key_empty_events.scope.base_url,
                    key_empty_events.scope.model,
                    key_empty_events.scope.prompt_version,
                    r#"{"pacing":"plot","headline":"合法标题但无事件","events":[],"characters":[]}"#,
                ],
            )
            .unwrap();

        raw_conn
            .execute(
                "INSERT INTO chapter_summaries
                 (book_id, item_id, body_sha256, base_url, model, prompt_version, summary_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 102)",
                params![
                    key_unnormalized.scope.book_id,
                    key_unnormalized.scope.item_id,
                    key_unnormalized.body_sha256,
                    key_unnormalized.scope.base_url,
                    key_unnormalized.scope.model,
                    key_unnormalized.scope.prompt_version,
                    r#"{"pacing":"setup","headline":"  需裁剪标题  ","events":["  事件一  ",""],"characters":[{"name":"  ","action":"x"}]}"#,
                ],
            )
            .unwrap();

        assert_eq!(summaries.lookup(&key_corrupt).unwrap(), None);
        assert_eq!(summaries.latest(&scope_corrupt).unwrap(), None);

        assert_eq!(summaries.lookup(&key_empty_events).unwrap(), None);
        assert_eq!(summaries.latest(&scope_empty_events).unwrap(), None);

        let normalized = ChapterSummary {
            pacing: ChapterPacing::Setup,
            headline: "需裁剪标题".into(),
            events: vec!["事件一".into()],
            characters: vec![],
        };
        assert_eq!(
            summaries.lookup(&key_unnormalized).unwrap(),
            Some(normalized.clone())
        );
        assert_eq!(
            summaries.latest(&scope_unnormalized).unwrap(),
            Some(normalized)
        );
    }
}

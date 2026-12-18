use chrono::NaiveDate;
use hongguo_reader_demo::library::{Library, ReadingPosition};
use hongguo_reader_demo::reading_stats::ReadingDelta;

#[test]
fn heatmap_cache_tracks_text_and_profile() {
    use hongguo_reader_demo::chapter_heatmap::{ScoreCache, ScoreKey, ScoreScope};
    let dir = tempfile::tempdir().unwrap();
    let cache = ScoreCache::open(&dir.path().join("scores.sqlite")).unwrap();
    let scope = ScoreScope {
        book_id: "book".into(),
        item_id: "item".into(),
        base_url: "http://localhost/v1".into(),
        model: "local".into(),
        rubric_version: 1,
    };
    let original = ScoreKey::new(scope.clone(), "旧正文");
    cache.store(&original, 4).unwrap();
    assert_eq!(cache.lookup(&original).unwrap(), Some(4));
    assert_eq!(
        cache
            .lookup(&ScoreKey::new(scope.clone(), "新正文"))
            .unwrap(),
        None
    );
    assert_eq!(cache.latest(&scope).unwrap(), Some(4));
    assert_eq!(
        cache
            .latest(&ScoreScope {
                model: "other".into(),
                ..scope
            })
            .unwrap(),
        None
    );
}

#[test]
fn heatmap_prefers_offline_body_over_reading_cache() {
    use hongguo_reader_demo::chapter_heatmap::CachedBodies;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reader-cache.sqlite");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE offline_v1 (book TEXT, item TEXT, payload BLOB);
             CREATE TABLE reading_v1 (book TEXT, item TEXT, payload BLOB, touched INTEGER);
             INSERT INTO reading_v1 VALUES ('book', 'chapter', X'72656164696E67', 1);
             INSERT INTO offline_v1 VALUES ('book', 'chapter', X'6F66666C696E65');",
        )
        .unwrap();
    drop(connection);

    let cached = CachedBodies::open(&path).unwrap().unwrap();
    assert_eq!(
        cached.body("book", "chapter").unwrap().as_deref(),
        Some("offline")
    );
}

#[test]
fn heatmap_model_rejects_non_integer_or_extra_fields_and_saves_0600() {
    use hongguo_reader_demo::ai_model::{AiClient, AiConfig, AiError, parse_score};
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("ai-settings.json");
    assert!(AiConfig::load(&settings_path).unwrap() == AiConfig::default());

    let config = AiConfig {
        base_url: "http://localhost:11434/v1/".into(),
        model: " local ".into(),
        api_key: String::new(),
    };
    let profile = config.validate().unwrap();
    assert_eq!(profile.base_url(), "http://localhost:11434/v1");
    assert_eq!(profile.model(), "local");
    assert_eq!(
        profile.endpoint(),
        "http://localhost:11434/v1/chat/completions"
    );

    config.save(&settings_path).unwrap();
    assert!(AiConfig::load(&settings_path).unwrap() == config);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&settings_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    for invalid in [
        AiConfig {
            base_url: "ftp://localhost:11434/v1".into(),
            model: "m".into(),
            api_key: String::new(),
        },
        AiConfig {
            base_url: "http://user:pass@localhost:11434/v1".into(),
            model: "m".into(),
            api_key: String::new(),
        },
        AiConfig {
            base_url: "http://localhost:11434/v1?x=1".into(),
            model: "m".into(),
            api_key: String::new(),
        },
        AiConfig {
            base_url: "http://localhost:11434/v1#frag".into(),
            model: "m".into(),
            api_key: String::new(),
        },
        AiConfig {
            base_url: "http://localhost:11434/v1".into(),
            model: "   ".into(),
            api_key: String::new(),
        },
        AiConfig {
            base_url: "http://localhost:11434/v1".into(),
            model: "m".into(),
            api_key: "bad\nheader".into(),
        },
    ] {
        assert_eq!(invalid.validate().err(), Some(AiError::Configuration));
    }

    assert_eq!(parse_score(r#"{"score":4}"#).unwrap(), 4);
    for bad in [
        r#"{"score":0}"#,
        r#"{"score":6}"#,
        r#"{"score":4.0}"#,
        r#"{"score":"4"}"#,
        r#"{"score":4,"score":3}"#,
        r#"{"score":4,"text":"private"}"#,
        r#"```json {"score":4} ```"#,
    ] {
        assert_eq!(parse_score(bad).err(), Some(AiError::Response));
    }

    let client = AiClient::new(&config).unwrap();
    let oversized = "甲".repeat(20_000);
    assert!(oversized.len() > 48 * 1024);
    assert_eq!(client.score(&oversized), Err(AiError::TooLong));
}

#[test]
fn heatmap_read_flags_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let backup = dir.path().join("backup.json");
    let mut library = Library::open(path.clone()).unwrap();
    assert!(library.set_chapter_read("A", "7", true));
    assert!(!library.set_chapter_read("A", "7", true));
    assert!(!library.chapter_is_read("B", "7"));
    assert!(library.set_chapter_read("A", "8", true));
    assert!(library.set_chapter_read("A", "8", false));
    assert!(!library.set_chapter_read("A", "8", false));
    library.save().unwrap();

    let reopened = Library::open(path).unwrap();
    assert!(reopened.chapter_is_read("A", "7"));
    assert!(!reopened.chapter_is_read("A", "8"));

    reopened.export_backup(&backup).unwrap();
    let mut restored = Library::default();
    restored.import_backup(&backup).unwrap();
    assert!(restored.chapter_is_read("A", "7"));
    assert!(!restored.chapter_is_read("A", "8"));

    assert!(restored.set_chapter_read("A", "7", false));
    let json = serde_json::to_value(&restored).unwrap();
    assert!(json.get("read_chapters").is_none());
}

fn november(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, day).unwrap()
}

fn record(library: &mut Library, day: u32, book: &str, reading_ms: u64, listening_ms: u64) {
    library.add_reading_delta(ReadingDelta {
        date: november(day),
        book_id: book.into(),
        title: format!("Book {book}"),
        reading_ms,
        listening_ms,
    });
}

#[test]
fn weekly_report_aggregates_by_book_across_dates() {
    let mut library = Library::default();
    record(&mut library, 23, "A", 1000, 0);
    record(&mut library, 23, "B", 500, 0);
    record(&mut library, 29, "A", 0, 2000);
    record(&mut library, 30, "A", 9000, 0);
    let report = library.weekly_report(november(29));
    assert_eq!(report.start, november(23));
    assert_eq!(report.days.len(), 7);
    assert_eq!(report.active_days, 2);
    assert_eq!(
        (
            report.totals.reading_ms,
            report.totals.listening_ms,
            report.totals.total_ms()
        ),
        (1500, 2000, 3500)
    );
    assert_eq!(
        report
            .books
            .iter()
            .map(|b| b.book_id.as_str())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
}

#[test]
fn weekly_report_survives_reopen_backup_and_book_removal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let backup = dir.path().join("export.json");
    let mut library = Library::open(path.clone()).unwrap();
    library.remember(
        serde_json::from_value(
            serde_json::json!({"book_id":"A","book_name":"Book A","author":"Author"}),
        )
        .unwrap(),
        None,
    );
    record(&mut library, 23, "A", 1000, 0);
    library.remove("A");
    library.save().unwrap();
    let library = Library::open(path).unwrap();
    assert!(library.books.is_empty());
    assert_eq!(library.weekly_report(november(23)).books[0].title, "Book A");
    library.export_backup(&backup).unwrap();
    let mut restored = Library::default();
    restored.import_backup(&backup).unwrap();
    assert_eq!(
        restored.weekly_report(november(23)).books[0].title,
        "Book A"
    );
    record(&mut restored, 23, "A", 1000, 0);
    assert_eq!(restored.weekly_report(november(23)).totals.total_ms(), 2000);
}

#[test]
fn weekly_report_is_empty_for_legacy_backup() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("legacy.json");
    std::fs::write(
        &backup,
        br#"{"format":"qidu-library","version":1,"library":{"settings":{},"books":[]}}"#,
    )
    .unwrap();
    let mut library = Library::default();
    library.import_backup(&backup).unwrap();
    let report = library.weekly_report(november(23));
    assert_eq!(report.totals.total_ms(), 0);
    assert!(report.books.is_empty());
}

#[test]
fn backup_restore_bookmarks_and_history_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let mut library = Library::open(path.clone()).unwrap();
    let book = serde_json::from_value(
        serde_json::json!({"book_id":"100","book_name":"合成测试","author":"测试"}),
    )
    .unwrap();
    library.remember(book, None);
    let position = ReadingPosition {
        item_id: "10".into(),
        chapter_title: "第一章".into(),
        scroll: 90.0,
        text_anchor: Some((30, 0.5)),
    };
    library.add_bookmark("100", position.clone());
    library.add_bookmark("100", position);
    assert_eq!(library.books[0].bookmarks.len(), 1);
    for query in ["修仙", "测试", "修仙"] {
        library.record_search(query);
    }
    assert_eq!(library.search_history, ["修仙", "测试"]);
    library.save().unwrap();
    library.settings.night = true;
    library.save().unwrap();
    assert!(dir.path().join("backups").read_dir().unwrap().count() > 0);
    let backup = dir.path().join("export.json");
    library.export_backup(&backup).unwrap();
    library.remove("100");
    library.import_backup(&backup).unwrap();
    assert_eq!(library.books[0].bookmarks.len(), 1);
    assert!(Library::open(path).unwrap().settings.night);
    std::fs::write(&backup, br#"{"format":"unknown","version":99}"#).unwrap();
    assert!(library.import_backup(&backup).is_err());
    assert_eq!(library.books.len(), 1);
}

#[test]
fn automatic_backup_can_be_restored_and_unknown_json_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(dir.path().join("library.json")).unwrap();
    library.record_search("原来的搜索");
    library.save().unwrap();
    library.record_search("新的搜索");
    library.save().unwrap();
    library
        .import_backup(&dir.path().join("backups/library-1.json"))
        .unwrap();
    assert_eq!(library.search_history, ["原来的搜索"]);
    let bad = dir.path().join("unknown.json");
    std::fs::write(&bad, br#"{"unrelated":true}"#).unwrap();
    assert!(library.import_backup(&bad).is_err());
    assert_eq!(library.search_history, ["原来的搜索"]);
    std::fs::write(
        &bad,
        br#"{"format":"qidu-library","version":1,"library":{}}"#,
    )
    .unwrap();
    assert!(library.import_backup(&bad).is_err());
    assert_eq!(library.search_history, ["原来的搜索"]);
}

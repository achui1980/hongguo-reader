use chrono::NaiveDate;
use hongguo_reader_demo::library::{Library, ReadingPosition};
use hongguo_reader_demo::reading_stats::ReadingDelta;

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
    let mut library = Library::open(path).unwrap();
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
    assert_eq!(
        restored.weekly_report(november(23)).totals.total_ms(),
        2000
    );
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

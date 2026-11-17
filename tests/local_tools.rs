use hongguo_reader_demo::library::{Library, ReadingPosition};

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

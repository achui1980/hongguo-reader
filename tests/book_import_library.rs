use hongguo_reader_demo::{
    library::{BookOrigin, Library, LocalFormat, ReadingPosition, data_root_from_env},
    model::Book,
};
use std::{ffi::OsString, path::PathBuf};

fn book(id: &str, title: &str) -> Book {
    Book {
        book_id: id.into(),
        title: title.into(),
        author: "作者".into(),
    }
}

#[test]
fn legacy_entries_default_to_hongguo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    std::fs::write(&path, r#"{"books":[{"book":{"book_id":"123","book_name":"旧书","author":"作者"},"pinned":true,"position":{"item_id":"456","chapter_title":"第一章","scroll":12},"bookmarks":[{"item_id":"456","chapter_title":"第一章","scroll":12}]}],"settings":{"font_size":24}}"#).unwrap();
    let library = Library::open(path).unwrap();
    let entry = &library.books[0];
    assert_eq!(entry.origin, BookOrigin::Hongguo);
    assert_eq!(entry.book.book_id, "123");
    assert!(entry.pinned);
    assert_eq!(entry.position.as_ref().unwrap().scroll, 12.0);
    assert_eq!(entry.bookmarks.len(), 1);
    assert_eq!(library.settings.font_size, 24.0);
    assert_eq!(library.hongguo_name(), "红果");
}

#[test]
fn same_local_id_preserves_saved_metadata() {
    let mut library = Library::default();
    let id = format!("local:{}", "a".repeat(64));
    assert!(library.register_local(book(&id, "原书名"), LocalFormat::Txt));
    let position = ReadingPosition {
        item_id: "local-chapter:0".into(),
        chapter_title: "正文".into(),
        scroll: 50.0,
        text_anchor: None,
    };
    library.set_position(&id, position.clone());
    library.add_bookmark(&id, position);
    library.pin(&id, false);
    assert!(!library.register_local(book(&id, "新书名"), LocalFormat::Txt));
    let entry = &library.books[0];
    assert_eq!(entry.book.title, "原书名");
    assert!(entry.pinned);
    assert_eq!(entry.position.as_ref().unwrap().scroll, 50.0);
    assert_eq!(entry.bookmarks.len(), 1);
}

#[test]
fn renaming_hongguo_keeps_saved_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let mut library = Library::open(path.clone()).unwrap();
    library.remember(book("123", "旧书"), None);
    library.pin("123", true);
    library.set_hongguo_name("我的书源".into());
    library.save().unwrap();
    let library = Library::open(path).unwrap();
    assert_eq!(library.hongguo_name(), "我的书源");
    assert_eq!(library.books[0].book.book_id, "123");
    assert!(library.books[0].pinned);
}

#[test]
fn groups_and_book_group_survive_library_open_save_and_backup_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    std::fs::write(
        &path,
        r#"{
            "books": [
                {"book": {"book_id": "101", "book_name": "在读书籍", "author": "甲"}, "pinned": true, "group": "在读"},
                {"book": {"book_id": "102", "book_name": "未分组书", "author": "乙"}, "pinned": false}
            ],
            "groups": ["在读", "稍后读"],
            "settings": {"font_size": 22}
        }"#,
    )
    .unwrap();

    let library = Library::open(path.clone()).unwrap();
    assert_eq!(library.groups, vec!["在读", "稍后读"]);
    assert_eq!(library.books[0].group.as_deref(), Some("在读"));
    assert_eq!(library.books[1].group, None);

    library.save().unwrap();
    let raw_saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(raw_saved["groups"], serde_json::json!(["在读", "稍后读"]));
    assert_eq!(raw_saved["books"][0]["group"], serde_json::json!("在读"));
    assert!(raw_saved["books"][1].get("group").is_none());

    let backup_path = dir.path().join("backup.json");
    library.export_backup(&backup_path).unwrap();
    let restored_path = dir.path().join("restored.json");
    let mut restored = Library::open(restored_path).unwrap();
    restored.import_backup(&backup_path).unwrap();
    assert_eq!(restored.groups, vec!["在读", "稍后读"]);
    assert_eq!(restored.books[0].group.as_deref(), Some("在读"));
    assert_eq!(restored.books[1].group, None);

    let empty_path = dir.path().join("empty-groups.json");
    let empty_lib = Library::open(empty_path.clone()).unwrap();
    empty_lib.save().unwrap();
    let raw_empty: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&empty_path).unwrap()).unwrap();
    assert!(raw_empty.get("groups").is_none());
}

#[test]
fn register_local_with_words_sanitizes_and_backfills_missing_word_number() {
    let mut library = Library::default();
    let id = format!("local:{}", "b".repeat(64));

    assert!(library.register_local_with_words(
        book(&id, "本地书"),
        LocalFormat::Epub,
        Some("invalid-count".into()),
    ));
    assert_eq!(library.books[0].word_number, None);

    library.books[0].group = Some("精选".into());
    library.pin(&id, false);

    assert!(!library.register_local_with_words(
        book(&id, "被忽略的新名"),
        LocalFormat::Epub,
        Some("  2048 ".into()),
    ));
    let entry = &library.books[0];
    assert_eq!(entry.book.title, "本地书");
    assert!(entry.pinned);
    assert_eq!(entry.group.as_deref(), Some("精选"));
    assert_eq!(entry.word_number.as_deref(), Some("2048"));

    assert!(!library.register_local(book(&id, "第三次"), LocalFormat::Epub));
    assert_eq!(library.books[0].word_number.as_deref(), Some("2048"));

    assert!(!library.register_local_with_words(
        book(&id, "第四次"),
        LocalFormat::Epub,
        Some("9999".into()),
    ));
    assert_eq!(library.books[0].word_number.as_deref(), Some("2048"));
}

#[test]
fn data_root_from_env_prefers_override_then_home_then_windows_fallbacks() {
    let lookup = |pairs: &[(&str, &str)]| {
        let map: std::collections::HashMap<&str, &str> = pairs.iter().copied().collect();
        data_root_from_env(move |key| map.get(key).map(|v| OsString::from(*v)))
    };

    assert_eq!(
        lookup(&[
            ("HG_READER_DATA_DIR", "/custom/data"),
            ("HOME", "/Users/alice"),
            ("APPDATA", r"C:\Users\Alice\AppData\Roaming"),
        ]),
        Some(PathBuf::from("/custom/data"))
    );

    assert_eq!(
        lookup(&[
            ("HOME", "/Users/alice"),
            ("APPDATA", r"C:\Users\Alice\AppData\Roaming"),
        ]),
        Some(PathBuf::from("/Users/alice").join("Library/Application Support/hongguo-reader-demo"))
    );

    assert_eq!(
        lookup(&[
            ("APPDATA", r"C:\Users\Alice\AppData\Roaming"),
            ("LOCALAPPDATA", r"C:\Users\Alice\AppData\Local"),
            ("USERPROFILE", r"C:\Users\Alice"),
        ]),
        Some(PathBuf::from(r"C:\Users\Alice\AppData\Roaming").join("hongguo-reader-demo"))
    );

    assert_eq!(
        lookup(&[
            ("HOME", ""),
            ("APPDATA", ""),
            ("LOCALAPPDATA", r"C:\Users\Alice\AppData\Local"),
            ("USERPROFILE", r"C:\Users\Alice"),
        ]),
        Some(PathBuf::from(r"C:\Users\Alice\AppData\Local").join("hongguo-reader-demo"))
    );

    assert_eq!(
        lookup(&[("USERPROFILE", r"C:\Users\Alice")]),
        Some(PathBuf::from(r"C:\Users\Alice").join("hongguo-reader-demo"))
    );

    assert_eq!(lookup(&[]), None);
}

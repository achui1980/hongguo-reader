use hongguo_reader_demo::{
    library::{Library, ReadingPosition},
    model::Book,
};

#[test]
fn catalog_updates_preserve_position_and_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let mut library = Library::open(path.clone()).unwrap();
    library.remember(
        Book {
            book_id: "100".into(),
            title: "故事".into(),
            author: "作者".into(),
        },
        None,
    );
    library.set_position(
        "100",
        ReadingPosition {
            item_id: "1".into(),
            chapter_title: "第一章".into(),
            scroll: 80.0,
            text_anchor: None,
        },
    );
    library.update_catalog("100", vec!["1".into(), "2".into()]);
    assert!(library.books[0].unread_updates.is_empty());
    library.update_catalog("100", vec!["1".into(), "2".into(), "3".into()]);
    library.update_catalog("100", vec!["1".into(), "2".into(), "3".into()]);
    assert_eq!(library.books[0].unread_updates, vec!["3"]);
    assert_eq!(library.books[0].position.as_ref().unwrap().scroll, 80.0);
    library.save().unwrap();
    let mut library = Library::open(path).unwrap();
    assert_eq!(library.books[0].unread_updates, vec!["3"]);
    library.set_position(
        "100",
        ReadingPosition {
            item_id: "3".into(),
            chapter_title: "第三章".into(),
            scroll: 0.0,
            text_anchor: None,
        },
    );
    assert!(library.books[0].unread_updates.is_empty());
    library.remove("100");
    assert!(library.books.is_empty());
}

#[test]
fn shelf_and_position_survive_restart_without_chapter_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let mut library = Library::open(path.clone()).unwrap();
    let book = Book {
        book_id: "100".into(),
        title: "测试书".into(),
        author: "作者".into(),
    };
    library.remember(book, None);
    library.pin("100", true);
    library.set_position(
        "100",
        ReadingPosition {
            item_id: "11".into(),
            chapter_title: "第二章".into(),
            scroll: 345.0,
            text_anchor: None,
        },
    );
    library.settings.font_size = 25.0;
    library.settings.night = true;
    library.save().unwrap();
    let loaded = Library::open(path.clone()).unwrap();
    assert!(loaded.books[0].pinned);
    assert_eq!(loaded.books[0].position.as_ref().unwrap().item_id, "11");
    assert_eq!(loaded.books[0].position.as_ref().unwrap().scroll, 345.0);
    assert_eq!(loaded.settings.font_size, 25.0);
    assert!(loaded.settings.night);
    let json = std::fs::read_to_string(path).unwrap();
    assert!(!json.contains("plaintext"));
    assert!(!json.contains("device_id"));
}

#[test]
fn corrupt_library_is_preserved_instead_of_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    std::fs::write(&path, "{broken").unwrap();
    assert!(Library::open(path.clone()).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "{broken");
}

#[test]
fn oversized_save_preserves_previous_readable_library() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let mut library = Library::open(path.clone()).unwrap();
    library.save().unwrap();
    let before = std::fs::read(&path).unwrap();
    library.remember(
        Book {
            book_id: "100".into(),
            title: "x".repeat(4 * 1024 * 1024),
            author: "test".into(),
        },
        None,
    );
    assert!(library.save().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(Library::open(path).is_ok());
}

use hongguo_reader_demo::{
    library::{BookOrigin, Library, LocalFormat, ReadingPosition},
    model::Book,
};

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

use hongguo_reader_demo::reading_layout::ReadingLayout;

#[test]
fn saved_text_anchor_survives_restart_and_old_positions_remain_readable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let mut library = hongguo_reader_demo::library::Library::open(path.clone()).unwrap();
    let book = serde_json::from_value(
        serde_json::json!({"book_id":"100","book_name":"合成书籍","author":"作者"}),
    )
    .unwrap();
    library.remember(book, None);
    let position = serde_json::from_value(serde_json::json!({
        "item_id":"1","chapter_title":"第一章","scroll":400.0,"text_anchor":[30,0.25]
    }))
    .unwrap();
    library.set_position("100", position);
    library.save().unwrap();
    let reopened = hongguo_reader_demo::library::Library::open(path).unwrap();
    let stored = serde_json::to_value(reopened.books[0].position.as_ref().unwrap()).unwrap();
    assert_eq!(stored["text_anchor"], serde_json::json!([30, 0.25]));
    let old: hongguo_reader_demo::library::ReadingPosition =
        serde_json::from_value(serde_json::json!({
            "item_id":"1","chapter_title":"第一章","scroll":400.0
        }))
        .unwrap();
    assert_eq!(old.scroll, 400.0);
}

#[test]
fn reflow_keeps_the_same_unicode_text_anchor_and_paragraph_spacing() {
    let text = "甲乙丙丁戊己庚辛壬癸\n第二段文字继续阅读";
    let old = ReadingLayout::new(text, 5, 30.0, 12.0);
    assert_eq!(old.rows[2].top, 72.0);
    let anchor = old.anchor(35.0);
    let new = ReadingLayout::new(text, 3, 42.0, 24.0);
    let offset = new.offset(anchor);
    let relocated = new.anchor(offset);
    assert_eq!(relocated.0, 9); // first new row containing old top-line text
    assert!(text.is_char_boundary(relocated.0));
    assert!((relocated.1 - anchor.1).abs() < 0.01);
}

#[test]
fn typography_settings_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let mut library = hongguo_reader_demo::library::Library::open(path.clone()).unwrap();
    library.settings.line_height = 2.0;
    library.settings.text_width = 680.0;
    library.settings.paragraph_gap = 18.0;
    library.save().unwrap();
    let restored = hongguo_reader_demo::library::Library::open(path).unwrap();
    assert_eq!(restored.settings.line_height, 2.0);
    assert_eq!(restored.settings.text_width, 680.0);
    assert_eq!(restored.settings.paragraph_gap, 18.0);
}

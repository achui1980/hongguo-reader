use hongguo_reader_demo::read_aloud::speech_chunks;

#[test]
fn starts_at_the_paragraph_containing_the_reader_anchor() {
    let text = "不要读这一段。\r\n\r\n从这里开始。继续！\n最后一段。";
    let start = text.find("这里").unwrap() + 1;
    let chunks = speech_chunks(text, start, 8);
    assert_eq!(chunks.concat(), "从这里开始。继续！\n最后一段。");
    assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 8));
    assert_eq!(chunks[0], "从这里开始。");
}

#[test]
fn does_not_schedule_whitespace_only_audio() {
    assert!(speech_chunks(" \n\t ", 0, 8).is_empty());
}
#[test]
fn remembers_voice_and_defaults_for_existing_libraries() {
    use hongguo_reader_demo::{library::Library, read_aloud::Voice};

    for json in ["{}", r#"{"settings":{"read_aloud_voice":"retired"}}"#] {
        let mut library: Library = serde_json::from_str(json).unwrap();
        assert_eq!(library.settings.read_aloud_voice, Voice::Xiaoxiao);
        library.settings.read_aloud_voice = Voice::Yunxi;
        let saved = serde_json::to_string(&library).unwrap();
        let loaded: Library = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.settings.read_aloud_voice, Voice::Yunxi);
    }
}
#[test]
fn follow_scroll_keeps_the_spoken_rows_visible() {
    use hongguo_reader_demo::reading_layout::ReadingLayout;
    let text = "开头\n正在朗读\n结尾";
    let start = text.find('正').unwrap();
    let end = text.find("\n结尾").unwrap();
    let layout = ReadingLayout::new(text, 3, 10.0, 5.0);
    assert_eq!(layout.follow_offset(start..end, 0.0..20.0), Some(15.0));
    assert_eq!(layout.follow_offset(start..end, 10.0..40.0), None);
    assert_eq!(layout.follow_offset(start..end, 35.0..55.0), Some(15.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{
        library::{Library, ReadingPosition},
        local_books::{ImportInput, commit_book, prepare_book},
    };

    #[test]
    fn opens_a_copied_shelf_at_its_saved_chapter_without_writing() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let source = root.join("sample.txt");
        std::fs::write(
            &source,
            "第一章 起点\n\n第一段。\n\n第二章 渡口\n\n第二段。\n",
        )
        .unwrap();
        let draft = prepare_book(ImportInput::File(source)).unwrap();
        assert_eq!(draft.parsed.chapters.len(), 2);
        let first = draft.parsed.chapters[0].item_id.clone();
        let selected = draft.parsed.chapters[1].item_id.clone();
        let imported = commit_book(root, draft, "渡口手记".into()).unwrap();
        let id = imported.book.book_id.clone();
        let file = root.join("library.json");
        let mut library = Library::open(file.clone()).unwrap();
        library.register_local(imported.book, imported.format);
        library.set_position(
            &id,
            ReadingPosition {
                item_id: selected.clone(),
                chapter_title: "第二章 渡口".into(),
                scroll: 20.0,
                text_anchor: Some((0, 0.5)),
            },
        );
        library.save().unwrap();
        let original = std::fs::read(&file).unwrap();

        let reader = PreviewLibrary::open(Some(root), &[]).unwrap();
        assert_eq!(reader.shelf().unwrap().books[0].title, "渡口手记");
        let resumed = reader.read(&id, None).unwrap();
        assert_eq!(resumed.catalog.len(), 2);
        assert_eq!(resumed.catalog[0].id, first);
        assert_eq!(resumed.chapter_id, selected);
        assert_eq!(resumed.chapter_text.trim(), "第二段。");
        assert_eq!(resumed.position.unwrap().text_anchor, Some((0, 0.5)));
        assert!(reader.read(&id, Some(&first)).unwrap().position.is_none());
        assert!(reader.read(&id, Some("unknown")).is_err());
        assert_eq!(std::fs::read(file).unwrap(), original);
    }

    #[test]
    fn empty_preview_has_no_books_and_rejects_an_active_directory() {
        let directory = tempfile::tempdir().unwrap();
        assert!(
            PreviewLibrary::open(None, &[])
                .unwrap()
                .shelf()
                .unwrap()
                .books
                .is_empty()
        );
        assert!(PreviewLibrary::open(Some(directory.path()), &[directory.path().into()]).is_err());
    }

    fn fixture() -> (tempfile::TempDir, String) {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("sample.txt");
        std::fs::write(
            &source,
            "第一章 起点\n\n甲😀乙。\n\n第二章 渡口\n\n后来。\n",
        )
        .unwrap();
        let imported = commit_book(
            directory.path(),
            prepare_book(ImportInput::File(source)).unwrap(),
            "手记".into(),
        )
        .unwrap();
        let id = imported.book.book_id.clone();
        let mut library = Library::open(directory.path().join("library.json")).unwrap();
        library.register_local(imported.book, imported.format);
        library.save().unwrap();
        (directory, id)
    }

    #[test]
    fn reader_chapter_exposes_persisted_read_state() {
        let (directory, id) = fixture();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert!(
            reader
                .set_chapter_read(&id, "local-chapter:0", true)
                .unwrap()
        );
        assert!(
            reader
                .read_chapter_for_test(&id, "local-chapter:0")
                .unwrap()
                .is_read
        );
        assert!(
            reader
                .set_chapter_read(&id, "local-chapter:0", false)
                .unwrap()
        );
        assert!(
            !reader
                .read_chapter_for_test(&id, "local-chapter:0")
                .unwrap()
                .is_read
        );
    }

    #[test]
    fn progress_and_preferences_survive_reopening_without_losing_newer_data() {
        use serde_json::{Value, json};
        let (directory, id) = fixture();
        let path = directory.path().join("library.json");
        let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let seeded_stats = json!({
            "2026-11-30": {
                (&id): {
                    "title": "手记",
                    "totals": { "reading_ms": 42_000, "listening_ms": 0 }
                }
            }
        });
        raw["reading_stats"] = seeded_stats.clone();
        raw["future_extension"] = json!({"minutes":42});
        raw["settings"]["ai"] = json!({"enabled":false});
        raw["books"][0]["group"] = json!("稍后读");
        raw["books"][0]["read_chapters"] = json!(["older"]);
        raw["books"][0]["unread_updates"] = json!(["local-chapter:0", "local-chapter:1"]);
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        reader
            .save_position(
                &id,
                ReadingPosition {
                    item_id: "local-chapter:0".into(),
                    chapter_title: "not trusted".into(),
                    scroll: 15.0,
                    text_anchor: Some((3, 0.5)),
                },
            )
            .unwrap();
        reader.save_settings(preferences()).unwrap();
        drop(reader);
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let shelf = reader.shelf().unwrap();
        assert_eq!(shelf.settings.font_size, 24.0);
        assert!(shelf.settings.night);
        assert!(!shelf.settings.auto_next_chapter);
        assert_eq!(
            shelf.settings.read_aloud_voice,
            hongguo_reader_demo::read_aloud::Voice::Yunxi
        );
        assert!(!shelf.settings.read_aloud_follow);
        let position = reader.read(&id, None).unwrap().position.unwrap();
        assert_eq!(position.chapter_title, "第一章 起点");
        assert_eq!(position.text_anchor, Some((3, 0.5)));
        let raw: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(raw["reading_stats"], seeded_stats);
        assert_eq!(raw["future_extension"], json!({"minutes":42}));
        assert_eq!(raw["settings"]["ai"], json!({"enabled":false}));
        assert_eq!(raw["books"][0]["group"], "稍后读");
        assert_eq!(raw["books"][0]["read_chapters"], json!(["older"]));
        assert_eq!(
            raw["books"][0]["unread_updates"],
            json!(["local-chapter:1"])
        );
    }

    fn preferences() -> ReadingPreferences {
        ReadingPreferences {
            font_size: 24.0,
            line_height: 2.0,
            text_width: 800.0,
            paragraph_gap: 16.0,
            night: true,
            preload: None,
            auto_next_chapter: Some(false),
            auto_scroll_speed: None,
            shelf_sort: Some(2),
            read_aloud_voice: Some("yunxi".into()),
            read_aloud_speed: None,
            prevent_sleep: None,
            read_aloud_follow: Some(false),
            reading_theme: None,
            reading_font: None,
            reading_align: None,
            reading_indent: None,
            reading_brightness: None,
        }
    }

    #[test]
    fn reading_appearance_persists_and_rejects_invalid_values() {
        let (directory, _) = fixture();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let mut data = serde_json::to_value(preferences()).unwrap();
        data["reading_theme"] = serde_json::json!("green");
        data["reading_font"] = serde_json::json!("sans");
        data["reading_align"] = serde_json::json!("justify");
        data["reading_indent"] = serde_json::json!(true);
        data["reading_brightness"] = serde_json::json!(70);
        reader
            .save_settings(serde_json::from_value(data.clone()).unwrap())
            .unwrap();
        drop(reader);
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let restored = serde_json::to_value(reader.shelf().unwrap().settings).unwrap();
        for key in [
            "reading_theme",
            "reading_font",
            "reading_align",
            "reading_indent",
            "reading_brightness",
        ] {
            assert_eq!(restored[key], data[key]);
        }

        data["reading_theme"] = serde_json::json!("invalid");
        assert!(
            reader
                .save_settings(serde_json::from_value(data.clone()).unwrap())
                .is_err()
        );
        data["reading_theme"] = serde_json::json!("green");
        data["reading_brightness"] = serde_json::json!(20);
        assert!(
            reader
                .save_settings(serde_json::from_value(data).unwrap())
                .is_err()
        );
    }

    #[test]
    fn auto_scroll_speed_persists_and_rejects_out_of_range() {
        let (directory, _) = fixture();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let mut settings = preferences();
        settings.auto_scroll_speed = Some(75);
        reader.save_settings(settings).unwrap();
        assert_eq!(reader.shelf().unwrap().settings.auto_scroll_speed, 75);
        let mut invalid = preferences();
        invalid.auto_scroll_speed = Some(101);
        assert!(reader.save_settings(invalid).is_err());
        assert_eq!(reader.shelf().unwrap().settings.auto_scroll_speed, 75);
    }

    #[test]
    fn read_aloud_speed_defaults_for_old_libraries_and_validates_persisted_range() {
        let (directory, _) = fixture();
        let path = directory.path().join("library.json");
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert_eq!(
            serde_json::to_value(reader.shelf().unwrap().settings).unwrap()["read_aloud_speed"],
            1.0
        );

        let mut settings = serde_json::to_value(preferences()).unwrap();
        settings["read_aloud_speed"] = serde_json::json!(0.5);
        reader
            .save_settings(serde_json::from_value(settings.clone()).unwrap())
            .unwrap();
        assert_eq!(
            serde_json::to_value(reader.shelf().unwrap().settings).unwrap()["read_aloud_speed"],
            0.5
        );

        settings["read_aloud_speed"] = serde_json::json!(2.0);
        reader
            .save_settings(serde_json::from_value(settings.clone()).unwrap())
            .unwrap();
        settings["read_aloud_speed"] = serde_json::json!(2.1);
        assert!(reader
            .save_settings(serde_json::from_value(settings.clone()).unwrap())
            .is_err());
        settings["read_aloud_speed"] = serde_json::json!(0.0);
        assert!(reader
            .save_settings(serde_json::from_value(settings).unwrap())
            .is_err());

        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["settings"].as_object_mut().unwrap().remove("read_aloud_speed");
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        drop(reader);
        let old_reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert_eq!(
            serde_json::to_value(old_reader.shelf().unwrap().settings).unwrap()["read_aloud_speed"],
            1.0
        );
    }

    #[test]
    fn prevent_sleep_defaults_off_for_old_libraries_and_persists_when_enabled() {
        let (directory, _) = fixture();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let mut settings = serde_json::to_value(preferences()).unwrap();
        settings["prevent_sleep"] = serde_json::json!(true);
        reader
            .save_settings(serde_json::from_value(settings).unwrap())
            .unwrap();
        assert_eq!(
            serde_json::to_value(reader.shelf().unwrap().settings).unwrap()["prevent_sleep"],
            true
        );

        let path = directory.path().join("library.json");
        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        raw["settings"].as_object_mut().unwrap().remove("prevent_sleep");
        std::fs::write(
            directory.path().join("library.json"),
            serde_json::to_vec(&raw).unwrap(),
        )
        .unwrap();
        drop(reader);
        let old_reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert_eq!(
            serde_json::to_value(old_reader.shelf().unwrap().settings).unwrap()["prevent_sleep"],
            false
        );
    }

    #[test]
    fn invalid_stored_appearance_is_normalized_when_opening_library() {
        let (directory, _) = fixture();
        let path = directory.path().join("library.json");
        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["settings"]["reading_theme"] = serde_json::json!("unknown");
        raw["settings"]["reading_font"] = serde_json::json!("unknown");
        raw["settings"]["reading_align"] = serde_json::json!("unknown");
        raw["settings"]["reading_brightness"] = serde_json::json!(0);
        std::fs::write(path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let settings = serde_json::to_value(reader.shelf().unwrap().settings).unwrap();
        assert_eq!(settings["reading_theme"], "paper");
        assert_eq!(settings["reading_font"], "serif");
        assert_eq!(settings["reading_align"], "left");
        assert_eq!(settings["reading_brightness"], 50);
    }

    #[test]
    fn export_directory_persists_and_rejects_internal_or_missing_paths() {
        let (directory, _) = fixture();
        let export = tempfile::tempdir().unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        reader
            .save_export_directory(export.path().to_str().unwrap())
            .unwrap();
        drop(reader);
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let settings = serde_json::to_value(reader.shelf().unwrap().settings).unwrap();
        assert_eq!(
            settings["export_directory"],
            export.path().canonicalize().unwrap().to_str().unwrap()
        );
        assert!(
            reader
                .save_export_directory(directory.path().to_str().unwrap())
                .is_err()
        );
        assert!(
            reader
                .save_export_directory(export.path().join("missing").to_str().unwrap())
                .is_err()
        );
    }

    #[test]
    fn invalid_progress_and_preferences_never_change_the_library() {
        let (directory, id) = fixture();
        let file = directory.path().join("library.json");
        let original = std::fs::read(&file).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        for (book, chapter, anchor) in [
            (&id[..], "unknown", Some((0, 0.0))),
            ("unknown", "local-chapter:1", None),
            (&id, "local-chapter:1", Some((4, 0.0))),
            (&id, "local-chapter:1", Some((9999, 0.0))),
            (&id, "local-chapter:1", Some((0, 2.0))),
        ] {
            assert!(
                reader
                    .save_position(
                        book,
                        ReadingPosition {
                            item_id: chapter.into(),
                            chapter_title: "".into(),
                            scroll: 0.0,
                            text_anchor: anchor
                        }
                    )
                    .is_err()
            );
        }
        let mut invalid = preferences();
        invalid.font_size = 100.0;
        assert!(reader.save_settings(invalid).is_err());
        let mut invalid_voice = preferences();
        invalid_voice.read_aloud_voice = Some("invalid-voice".into());
        assert!(reader.save_settings(invalid_voice).is_err());
        assert_eq!(std::fs::read(file).unwrap(), original);
        assert!(
            PreviewLibrary::open(None, &[])
                .unwrap()
                .save_settings(preferences())
                .is_err()
        );
    }

    #[test]
    fn malformed_library_error_reports_underlying_json_cause() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("library.json"),
            br#"{"books":[{"book":{"book_id":"100","book_name":"","author":"x"},"pinned":true}]}"#,
        )
        .unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let err = reader.shelf().err().expect("malformed book must fail");
        assert!(
            !err.contains("invalid data"),
            "error should report specific serde location/cause rather than generic invalid data: {err}"
        );
        assert!(err.contains("line") && err.contains("column"), "got: {err}");
    }

    #[test]
    fn shelf_exposes_saved_or_lazy_local_word_count_without_writing_library_json() {
        let (directory, id) = fixture();
        let path = directory.path().join("library.json");
        let original = std::fs::read(&path).unwrap();

        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let shelf = reader.shelf().unwrap();
        let entry = shelf.books.iter().find(|b| b.id == id).unwrap();
        assert_eq!(entry.words.as_deref(), Some("7"));
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let mut raw: serde_json::Value = serde_json::from_slice(&original).unwrap();
        raw["books"][0]["word_number"] = serde_json::json!("1234");
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        assert_eq!(
            reader.shelf().unwrap().books[0].words.as_deref(),
            Some("1234")
        );

        raw["books"][0]["word_number"] = serde_json::json!("invalid");
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        assert_eq!(
            reader.shelf().unwrap().books[0].words.as_deref(),
            Some("7")
        );
    }
}
use hongguo_reader_demo::{
    library::{BookOrigin, Library, ReadingPosition, Settings},
    local_books::{ParsedBook, open_local_book},
};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_LIBRARY_BYTES: usize = 4 * 1024 * 1024;

fn describe_invalid_library(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_LIBRARY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_LIBRARY_BYTES {
        return Some("文件超过 4 MiB 限制".into());
    }
    serde_json::from_slice::<Library>(&bytes)
        .err()
        .map(|error| error.to_string())
}

pub struct PreviewLibrary {
    pub(super) root: Option<PathBuf>,
    parsed: Mutex<Option<(String, ParsedBook)>>,
    pub(super) store: Option<crate::preview_store::PreviewStore>,
    pub(super) find_generation: std::sync::atomic::AtomicU64,
    pub(super) online: crate::online_reader::OnlineSession,
    pub(super) covers: crate::cover_images::CoverImages,
    pub(super) imports: crate::shelf_tools::ImportSession,
    pub(super) read_aloud: crate::read_aloud_bridge::ReadAloudSession,
    pub(super) downloads: crate::downloads_bridge::DownloadSession,
    pub(super) reading_stats: crate::reading_stats_bridge::ReadingStatsSession,
    pub(super) heatmap: crate::heatmap_bridge::HeatmapSession,
    pub(super) summary: crate::summary_bridge::SummarySession,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingPreferences {
    pub(super) font_size: f32,
    pub(super) line_height: f32,
    pub(super) text_width: f32,
    pub(super) paragraph_gap: f32,
    pub(super) night: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reading_theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reading_font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reading_align: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reading_indent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reading_brightness: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) preload: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) auto_next_chapter: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) auto_scroll_speed: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) shelf_sort: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) read_aloud_voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) read_aloud_speed: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) prevent_sleep: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) read_aloud_follow: Option<bool>,
}

#[derive(Serialize)]
pub struct ShelfBook {
    pub(super) unread_updates: Vec<String>,
    pub(super) cover_url: String,
    pub(super) id: String,
    pub(super) title: String,
    pub(super) author: String,
    pub(super) pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) group: Option<String>,
    pub(super) position: Option<ReadingPosition>,
    pub(super) origin: &'static str,
    pub(super) words: Option<String>,
}

#[derive(Serialize)]
pub struct Shelf {
    pub(super) books: Vec<ShelfBook>,
    pub(super) groups: Vec<String>,
    pub(super) hongguo_name: String,
    pub(super) default_backup_path: String,
    pub(super) settings: Settings,
    pub(super) writable: bool,
}

#[derive(Clone, Serialize)]
pub struct ChapterEntry {
    pub(super) id: String,
    pub(super) title: String,
}

#[derive(Serialize)]
pub struct ReaderChapter {
    pub(super) book_id: String,
    pub(super) book_title: String,
    pub(super) chapter_id: String,
    pub(super) chapter_text: String,
    pub(super) catalog: Vec<ChapterEntry>,
    pub(super) position: Option<ReadingPosition>,
    pub(super) is_read: bool,
    pub(super) origin: &'static str,
}

impl PreviewLibrary {
    pub(super) fn save_export_directory(&self, directory: &str) -> Result<String, String> {
        let root = self.root.as_ref().ok_or("尚未连接书库")?;
        let value = if directory.is_empty() {
            String::new()
        } else {
            let path = Path::new(directory);
            if !path.is_absolute() {
                return Err("导出目录必须是绝对路径".into());
            }
            let path = path
                .canonicalize()
                .map_err(|e| format!("无法打开导出目录：{e}"))?;
            if !path.is_dir() {
                return Err("导出路径不是文件夹".into());
            }
            if path.starts_with(root) {
                return Err("导出目录不能位于阅读器内部数据目录中".into());
            }
            path.to_str().ok_or("导出目录无法表示为文本")?.to_owned()
        };
        self.store.as_ref().ok_or("尚未连接书库")?.update(|raw| {
            if raw["settings"].is_null() {
                raw["settings"] = serde_json::json!({});
            }
            raw["settings"]
                .as_object_mut()
                .ok_or("无效的设置")?
                .insert("export_directory".into(), serde_json::json!(value));
            Ok(())
        })?;
        Ok(value)
    }

    pub(super) fn validated_position(
        &self,
        id: &str,
        mut position: ReadingPosition,
    ) -> Result<ReadingPosition, String> {
        let chapter = self.read(id, Some(&position.item_id))?;
        if !position.scroll.is_finite() || position.scroll < 0.0 {
            return Err("无效的滚动位置".into());
        }
        if let Some((offset, fraction)) = position.text_anchor {
            if !chapter.chapter_text.is_char_boundary(offset)
                || !fraction.is_finite()
                || !(0.0..=1.0).contains(&fraction)
            {
                return Err("无效的正文位置".into());
            }
        }
        position.chapter_title = chapter
            .catalog
            .iter()
            .find(|c| c.id == position.item_id)
            .ok_or("找不到章节")?
            .title
            .clone();
        Ok(position)
    }

    fn save_position(&self, id: &str, position: ReadingPosition) -> Result<(), String> {
        let position = self.validated_position(id, position)?;
        let patch = serde_json::to_value(&position).map_err(|e| e.to_string())?;
        self.store
            .as_ref()
            .ok_or("尚未连接预览书库")?
            .update(|raw| {
                let books = raw["books"].as_array_mut().ok_or("书库中没有找到这本书")?;
                let index = books
                    .iter()
                    .position(|b| b["book"]["book_id"].as_str() == Some(id))
                    .ok_or("书库中没有找到这本书")?;
                let mut book = books.remove(index);
                if book["position"].is_null() {
                    book["position"] = serde_json::json!({});
                }
                book["position"]
                    .as_object_mut()
                    .ok_or("无效的阅读位置")?
                    .extend(patch.as_object().unwrap().clone());
                if let Some(unread) = book["unread_updates"].as_array_mut() {
                    unread.retain(|v| v.as_str() != Some(&position.item_id));
                }
                books.insert(0, book);
                Ok(())
            })
    }

    pub(super) fn save_settings(&self, settings: ReadingPreferences) -> Result<(), String> {
        if settings
            .reading_theme
            .as_deref()
            .is_some_and(|v| !["paper", "green", "sepia"].contains(&v))
            || settings
                .reading_font
                .as_deref()
                .is_some_and(|v| !["serif", "sans", "kai"].contains(&v))
            || settings
                .reading_align
                .as_deref()
                .is_some_and(|v| !["left", "justify"].contains(&v))
            || settings
                .reading_brightness
                .is_some_and(|v| !(50..=100).contains(&v))
        {
            return Err("无效的阅读外观设置".into());
        }
        for (value, min, max) in [
            (settings.font_size, 16.0, 28.0),
            (settings.line_height, 1.3, 2.4),
            (settings.text_width, 400.0, 1000.0),
            (settings.paragraph_gap, 0.0, 32.0),
        ] {
            if !value.is_finite() || !(min..=max).contains(&value) {
                return Err("排版设置超出允许范围".into());
            }
        }
        if settings.shelf_sort.is_some_and(|sort| sort > 2) {
            return Err("无效的书架排序选项".into());
        }
        if settings.auto_scroll_speed.is_some_and(|speed| !(10..=100).contains(&speed)) {
            return Err("无效的自动滚动速度".into());
        }
        if settings
            .read_aloud_speed
            .is_some_and(|speed| !speed.is_finite() || !(0.5..=2.0).contains(&speed))
        {
            return Err("朗读速度必须在 0.5 到 2.0 倍之间".into());
        }
        if let Some(voice_id) = &settings.read_aloud_voice
            && hongguo_reader_demo::read_aloud::Voice::parse_id(voice_id).is_none()
        {
            return Err("不支持的朗读音色".into());
        }
        let patch = serde_json::to_value(settings).map_err(|e| e.to_string())?;
        self.store
            .as_ref()
            .ok_or("尚未连接预览书库")?
            .update(|raw| {
                if raw["settings"].is_null() {
                    raw["settings"] = serde_json::json!({});
                }
                raw["settings"]
                    .as_object_mut()
                    .ok_or("无效的排版设置")?
                    .extend(patch.as_object().unwrap().clone());
                Ok(())
            })
    }

    pub fn open(root: Option<&Path>, active: &[PathBuf]) -> Result<Self, String> {
        let root = root
            .map(|path| {
                path.canonicalize()
                    .map_err(|error| format!("无法打开预览书库：{error}"))
            })
            .transpose()?;
        if let Some(root) = &root {
            if !root.is_dir() {
                return Err("预览书库路径必须是目录".into());
            }
            for path in active {
                let path = path.canonicalize().unwrap_or_else(|_| path.clone());
                if root.starts_with(&path) || path.starts_with(root) {
                    return Err("请使用独立的预览书库副本".into());
                }
            }
        }
        let store = root
            .as_deref()
            .map(crate::preview_store::PreviewStore::open)
            .transpose()?;
        Ok(Self {
            root,
            parsed: Mutex::default(),
            store,
            find_generation: std::sync::atomic::AtomicU64::new(0),
            online: crate::online_reader::OnlineSession::default(),
            covers: crate::cover_images::CoverImages::default(),
            imports: crate::shelf_tools::ImportSession::default(),
            read_aloud: crate::read_aloud_bridge::ReadAloudSession::default(),
            downloads: crate::downloads_bridge::DownloadSession::default(),
            reading_stats: crate::reading_stats_bridge::ReadingStatsSession::default(),
            heatmap: crate::heatmap_bridge::HeatmapSession::default(),
            summary: crate::summary_bridge::SummarySession::default(),
        })
    }

    pub(super) fn invalidate_local_cache(&self, id: Option<&str>) {
        if let Ok(mut cache) = self.parsed.lock() {
            if id.is_none_or(|target| cache.as_ref().is_some_and(|(cached, _)| cached == target)) {
                *cache = None;
            }
        }
    }

    pub(super) fn library(&self) -> Result<Library, String> {
        match &self.root {
            Some(root) => {
                let path = root.join("library.json");
                Library::open(path.clone()).map_err(|error| {
                    let detail = if error.kind() == std::io::ErrorKind::InvalidData {
                        describe_invalid_library(&path).unwrap_or_else(|| error.to_string())
                    } else {
                        error.to_string()
                    };
                    format!("无法读取预览书库（{}）：{detail}", path.display())
                })
            }
            None => Ok(Library::default()),
        }
    }

    pub(super) fn shelf(&self) -> Result<Shelf, String> {
        let (library, groups, book_groups) = match &self.store {
            Some(store) => {
                let (library, raw) = store.read_library_and_raw()?;
                let (groups, book_groups) = crate::shelf_tools::extract_groups(&raw);
                (library, groups, book_groups)
            }
            None => {
                let mut library = self.library()?;
                if library.settings.shelf_sort > 2 {
                    library.settings.shelf_sort = 0;
                }
                (library, Vec::new(), std::collections::HashMap::new())
            }
        };
        let hongguo_name = library.hongguo_name().to_owned();
        let default_backup_path = self
            .root
            .as_ref()
            .map(|root| root.join("qidu-backup.json").to_string_lossy().into_owned())
            .unwrap_or_default();
        let books = library
            .books
            .into_iter()
            .map(|saved| {
                let words = match saved.origin {
                    BookOrigin::Hongguo => saved
                        .word_number
                        .as_deref()
                        .and_then(hongguo_reader_demo::library::valid_word_number)
                        .or_else(|| {
                            saved.listing.as_ref().and_then(|item| {
                                hongguo_reader_demo::library::valid_word_number(&item.word_number)
                            })
                        })
                        .map(str::to_owned),
                    BookOrigin::Local { format } => saved
                        .word_number
                        .as_deref()
                        .and_then(hongguo_reader_demo::library::valid_word_number)
                        .map(str::to_owned)
                        .or_else(|| {
                            self.root
                                .as_deref()
                                .and_then(|root| {
                                    open_local_book(root, &saved.book.book_id, format).ok()
                                })
                                .map(|parsed| parsed.word_count().to_string())
                        }),
                };
                let id = saved.book.book_id;
                let group = book_groups.get(&id).cloned();
                ShelfBook {
                    unread_updates: saved.unread_updates,
                    cover_url: saved
                        .listing
                        .as_ref()
                        .map(|listing| listing.thumb_url.clone())
                        .unwrap_or_default(),
                    id,
                    title: saved.book.title,
                    author: saved.book.author,
                    pinned: saved.pinned,
                    group,
                    position: saved.position,
                    origin: match saved.origin {
                        BookOrigin::Hongguo => "hongguo",
                        BookOrigin::Local { .. } => "local",
                    },
                    words,
                }
            })
            .collect();
        Ok(Shelf {
            books,
            groups,
            hongguo_name,
            default_backup_path,
            settings: library.settings,
            writable: self.store.is_some(),
        })
    }

    pub(super) fn with_local_book<T>(
        &self,
        id: &str,
        operation: impl FnOnce(
            &hongguo_reader_demo::library::SavedBook,
            &ParsedBook,
        ) -> Result<T, String>,
    ) -> Result<T, String> {
        let root = self.root.as_ref().ok_or("尚未连接预览书库")?;
        let saved = self
            .library()?
            .books
            .into_iter()
            .find(|saved| saved.book.book_id == id)
            .ok_or("书库中没有找到这本书")?;
        let BookOrigin::Local { format } = &saved.origin else {
            return Err("这不是本地书籍".into());
        };
        let mut cache = self.parsed.lock().map_err(|_| "无法访问章节缓存")?;
        if cache.as_ref().is_none_or(|(cached_id, _)| cached_id != id) {
            let parsed = open_local_book(root, id, *format).map_err(|error| error.to_string())?;
            *cache = Some((id.into(), parsed));
        }
        operation(&saved, &cache.as_ref().expect("book was cached").1)
    }

    fn read(&self, id: &str, chapter_id: Option<&str>) -> Result<ReaderChapter, String> {
        self.with_local_book(id, |saved, parsed| {
            let chapters = &parsed.chapters;
            let saved_id = saved
                .position
                .as_ref()
                .map(|position| position.item_id.as_str());
            let chapter = match chapter_id {
                Some(id) => chapters.iter().find(|chapter| chapter.item_id == id),
                None => saved_id
                    .and_then(|id| chapters.iter().find(|chapter| chapter.item_id == id))
                    .or_else(|| chapters.first()),
            }
            .ok_or("找不到可阅读的章节")?;
            let position = saved
                .position
                .clone()
                .filter(|position| position.item_id == chapter.item_id);
            let is_read = self.library()?.chapter_is_read(id, &chapter.item_id);
            Ok(ReaderChapter {
                book_id: id.into(),
                book_title: saved.book.title.clone(),
                chapter_id: chapter.item_id.clone(),
                chapter_text: chapter.text.clone(),
                catalog: chapters
                    .iter()
                    .map(|entry| ChapterEntry {
                        id: entry.item_id.clone(),
                        title: entry.title.clone(),
                    })
                    .collect(),
                position,
                is_read,
                origin: "local",
            })
        })
    }

    fn open_local_chapter(
        &self,
        id: &str,
        chapter_id: Option<&str>,
    ) -> Result<ReaderChapter, String> {
        let chapter = self.read(id, chapter_id)?;
        self.stop_read_aloud_if_not_chapter(id, &chapter.chapter_id);
        Ok(chapter)
    }

    #[cfg(test)]
    pub(super) fn read_for_test(&self, id: &str) -> Result<ReaderChapter, String> {
        self.open_local_chapter(id, None)
    }

    #[cfg(test)]
    pub(super) fn read_chapter_for_test(
        &self,
        id: &str,
        chapter_id: &str,
    ) -> Result<ReaderChapter, String> {
        self.open_local_chapter(id, Some(chapter_id))
    }

    #[cfg(test)]
    pub(super) fn save_local_position_for_test(
        &self,
        id: &str,
        position: ReadingPosition,
    ) -> Result<(), String> {
        self.save_position(id, position)
    }
}

#[tauri::command]
pub async fn local_shelf(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
) -> Result<Shelf, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.shelf())
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn local_chapter(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
    chapter_id: Option<String>,
) -> Result<ReaderChapter, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.open_local_chapter(&book_id, chapter_id.as_deref())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn save_local_position(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
    position: ReadingPosition,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.save_position(&book_id, position))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn save_reading_settings(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    settings: ReadingPreferences,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.save_settings(settings))
        .await
        .map_err(|error| error.to_string())?
}

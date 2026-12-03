use crate::local_reader::PreviewLibrary;
use hongguo_reader_demo::library::ReadingPosition;

// Match Library::open's legacy normalization without rewriting opaque records.
fn normalized_anchor(anchor: Option<(usize, f32)>) -> Option<(usize, f32)> {
    anchor.map(|(offset, fraction)| {
        (
            offset,
            if fraction.is_finite() {
                fraction.clamp(0.0, 1.0)
            } else {
                0.0
            },
        )
    })
}

impl PreviewLibrary {
    pub(super) fn bookmarks(&self, id: &str) -> Result<Vec<ReadingPosition>, String> {
        self.library()?
            .books
            .into_iter()
            .find(|b| b.book.book_id == id)
            .map(|b| b.bookmarks)
            .ok_or_else(|| "书库中没有找到这本书".into())
    }

    pub(super) fn edit_bookmark(
        &self,
        id: &str,
        position: ReadingPosition,
        remove: bool,
    ) -> Result<Vec<ReadingPosition>, String> {
        self.bookmarks(id)?;
        let position = if remove {
            position
        } else {
            let origin = self
                .library()?
                .books
                .into_iter()
                .find(|b| b.book.book_id == id)
                .ok_or("书库中没有找到这本书")?
                .origin;
            match origin {
                hongguo_reader_demo::library::BookOrigin::Local { .. } => {
                    self.validated_position(id, position)?
                }
                hongguo_reader_demo::library::BookOrigin::Hongguo => {
                    self.validated_online_position(id, position)?
                }
            }
        };
        let mut result: Vec<ReadingPosition> = Vec::new();
        self.store
            .as_ref()
            .ok_or("尚未连接预览书库")?
            .update(|raw| {
                let book = raw["books"]
                    .as_array_mut()
                    .ok_or("无效的书库")?
                    .iter_mut()
                    .find(|b| b["book"]["book_id"].as_str() == Some(id))
                    .ok_or("书库中没有找到这本书")?;
                if book["bookmarks"].is_null() {
                    book["bookmarks"] = serde_json::json!([]);
                }
                let marks = book["bookmarks"].as_array_mut().ok_or("无效的书签列表")?;
                let same = |raw: &serde_json::Value| -> bool {
                    serde_json::from_value::<ReadingPosition>(raw.clone()).is_ok_and(|mark| {
                        mark.item_id == position.item_id
                            && normalized_anchor(mark.text_anchor)
                                == normalized_anchor(position.text_anchor)
                    })
                };
                if remove {
                    marks.retain(|mark| !same(mark));
                } else if !marks.iter().any(same) {
                    marks.push(serde_json::to_value(&position).map_err(|e| e.to_string())?);
                    if marks.len() > 200 {
                        marks.drain(..marks.len() - 200);
                    }
                }
                result =
                    serde_json::from_value(book["bookmarks"].clone()).map_err(|e| e.to_string())?;
                Ok(())
            })?;
        for mark in &mut result {
            mark.text_anchor = normalized_anchor(mark.text_anchor);
            if !mark.scroll.is_finite() || mark.scroll < 0.0 {
                mark.scroll = 0.0;
            }
        }
        result.truncate(200);
        Ok(result)
    }
}

#[tauri::command]
pub async fn local_bookmarks(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
) -> Result<Vec<ReadingPosition>, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.bookmarks(&book_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn edit_local_bookmark(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
    position: ReadingPosition,
    remove: bool,
) -> Result<Vec<ReadingPosition>, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.edit_bookmark(&book_id, position, remove))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{
        library::Library,
        local_books::{ImportInput, commit_book, prepare_book},
    };
    use serde_json::{Value, json};

    fn fixture() -> (tempfile::TempDir, String) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let source = root.join("book.txt");
        std::fs::write(
            &source,
            format!(
                "第一章 起点\n\n{}\n\n第二章 渡口\n\n后来。\n",
                "甲😀乙。".repeat(220)
            ),
        )
        .unwrap();
        let book = commit_book(
            root,
            prepare_book(ImportInput::File(source)).unwrap(),
            "手记".into(),
        )
        .unwrap();
        let id = book.book.book_id.clone();
        let mut library = Library::open(root.join("library.json")).unwrap();
        library.register_local(book.book, book.format);
        library.save().unwrap();
        (directory, id)
    }

    fn mark(offset: usize) -> ReadingPosition {
        ReadingPosition {
            item_id: "local-chapter:0".into(),
            chapter_title: "untrusted".into(),
            scroll: 42.0,
            text_anchor: Some((offset, 0.5)),
        }
    }

    #[test]
    fn bookmarks_round_trip_deduplicate_and_preserve_opaque_fields() {
        let (directory, id) = fixture();
        let path = directory.path().join("library.json");
        let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut old = serde_json::to_value(mark(0)).unwrap();
        old["note"] = json!("keep this metadata");
        raw["books"][0]["bookmarks"] = json!([old]);
        raw["books"][0]["group"] = json!("稍后读");
        raw["reading_stats"] =
            json!({"2026-11-30": {"100": {"title": "手记", "totals": {"reading_ms": 42000, "listening_ms": 0}}}});
        raw["future_extension"] = json!({"minutes":42});
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert_eq!(reader.bookmarks(&id).unwrap().len(), 1);
        let marks = reader.edit_bookmark(&id, mark(3), false).unwrap();
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[1].chapter_title, "第一章 起点");
        let mut duplicate = mark(3);
        duplicate.scroll = 500.0;
        assert_eq!(
            reader.edit_bookmark(&id, duplicate, false).unwrap().len(),
            2
        );
        assert_eq!(reader.edit_bookmark(&id, mark(3), true).unwrap().len(), 1);
        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            raw["books"][0]["bookmarks"][0]["note"],
            "keep this metadata"
        );
        assert_eq!(raw["books"][0]["group"], "稍后读");
        assert_eq!(
            raw["reading_stats"]["2026-11-30"]["100"]["totals"]["reading_ms"],
            42000
        );
        assert_eq!(raw["future_extension"]["minutes"], 42);
        drop(reader);
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert_eq!(
            reader.bookmarks(&id).unwrap()[0].text_anchor,
            Some((0, 0.5))
        );
        // A retried deletion must not delete its neighbour.
        assert_eq!(reader.edit_bookmark(&id, mark(3), true).unwrap().len(), 1);
    }

    #[test]
    fn bookmark_limit_keeps_latest_two_hundred_without_moving_reading_position() {
        let (directory, id) = fixture();
        let path = directory.path().join("library.json");
        let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["books"][0]["bookmarks"] = json!((0..200).map(|i| mark(i * 13)).collect::<Vec<_>>());
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let marks = reader.edit_bookmark(&id, mark(200 * 13), false).unwrap();
        assert_eq!(marks.len(), 200);
        assert_eq!(marks[0].text_anchor, Some((13, 0.5)));
        assert_eq!(marks[199].text_anchor, Some((2600, 0.5)));
        let raw: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert!(raw["books"][0]["position"].is_null());
    }

    #[test]
    fn legacy_clamped_bookmarks_use_the_same_identity_for_read_add_and_delete() {
        let (directory, id) = fixture();
        let path = directory.path().join("library.json");
        let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut old = mark(0);
        old.text_anchor = Some((0, 1.2));
        raw["books"][0]["bookmarks"] = json!([old]);
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let displayed = reader.bookmarks(&id).unwrap().remove(0);
        assert_eq!(displayed.text_anchor, Some((0, 1.0)));
        assert_eq!(
            reader
                .edit_bookmark(&id, displayed.clone(), false)
                .unwrap()
                .len(),
            1
        );
        assert!(
            reader
                .edit_bookmark(&id, displayed, true)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn invalid_additions_leave_bytes_unchanged_but_stale_bookmarks_can_be_removed() {
        let (directory, id) = fixture();
        let path = directory.path().join("library.json");
        let mut stale = mark(0);
        stale.item_id = "missing chapter".into();
        let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["books"][0]["bookmarks"] = json!([stale]);
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let original = std::fs::read(&path).unwrap();
        let reader = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert!(reader.edit_bookmark(&id, mark(4), false).is_err()); // splits emoji
        assert!(reader.edit_bookmark(&id, stale.clone(), false).is_err());
        assert!(reader.edit_bookmark("unknown", mark(0), false).is_err());
        assert!(reader.bookmarks("unknown").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(reader.edit_bookmark(&id, stale, true).unwrap().is_empty());
        assert!(
            PreviewLibrary::open(None, &[])
                .unwrap()
                .edit_bookmark(&id, mark(0), false)
                .is_err()
        );
    }
}

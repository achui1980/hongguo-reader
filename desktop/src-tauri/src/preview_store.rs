use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_BYTES: usize = 4 * 1024 * 1024;

pub struct PreviewStore {
    root: PathBuf,
    _lease: File,
    transaction: Mutex<()>,
}

impl PreviewStore {
    pub fn open(root: &Path) -> Result<Self, String> {
        let path = root.join(".qidu-preview.lock");
        reject_symlink(&path)?;
        let lease = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|error| error.to_string())?;
        lease
            .try_lock()
            .map_err(|_| "预览书库已由另一个窗口进程打开，请先关闭它".to_string())?;
        Ok(Self {
            root: root.into(),
            _lease: lease,
            transaction: Mutex::new(()),
        })
    }

    pub fn export_backup(&self, target: &Path) -> Result<(), String> {
        let _guard = self.transaction.lock().map_err(|_| "无法访问保存队列")?;
        let mut document = self.read_raw_unlocked()?;
        if !document.is_object() {
            document = serde_json::json!({});
        }
        let default_settings =
            serde_json::to_value(hongguo_reader_demo::library::Settings::default())
                .map_err(|e| e.to_string())?;
        if document.get("books").is_none() {
            document["books"] = serde_json::json!([]);
        }
        match document.get_mut("settings") {
            Some(Value::Object(settings)) => {
                if let Some(defaults) = default_settings.as_object() {
                    for (k, v) in defaults {
                        settings.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                }
            }
            None | Some(Value::Null) => {
                document["settings"] = default_settings;
            }
            _ => return Err("当前书库设置格式异常，无法导出备份".into()),
        }
        if document.get("search_history").is_none() {
            document["search_history"] = serde_json::json!([]);
        }
        reject_symlink(target)?;
        let file_name = target
            .file_name()
            .filter(|name| !name.is_empty())
            .ok_or("无效的备份保存路径")?;
        let parent = target.parent().ok_or("无效的备份保存路径")?;
        if parent.as_os_str().is_empty() {
            return Err("无效的备份保存路径".into());
        }
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let canonical_parent = parent.canonicalize().map_err(|e| e.to_string())?;
        let resolved_target = canonical_parent.join(file_name);
        reject_symlink(&resolved_target)?;
        if let Ok(canonical_root) = self.root.canonicalize() {
            for reserved in [
                canonical_root.join("library.json"),
                canonical_root.join(".qidu-preview.lock"),
                canonical_root.join("reader-cache.sqlite"),
                canonical_root.join("runtime.json"),
                canonical_root.join("identity.json"),
                canonical_root.join("ai-settings.json"),
                canonical_root.join("ai-chapter-scores.sqlite"),
            ] {
                if resolved_target == reserved {
                    return Err("备份保存路径不能覆盖正在使用的书库文件".into());
                }
            }
            for protected_dir in [
                canonical_root.join("preview-backups"),
                canonical_root.join("backups"),
                canonical_root.join("local-books"),
            ] {
                if resolved_target.starts_with(&protected_dir) {
                    return Err("备份保存路径不能位于内部自动备份或原文目录中".into());
                }
            }
        }
        let wrapped = serde_json::json!({
            "format": "qidu-library",
            "version": 1,
            "library": document
        });
        let bytes = serde_json::to_vec_pretty(&wrapped).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("备份文件超过 4 MiB，无法导出".into());
        }
        atomic_write(&resolved_target, &bytes)
    }

    pub fn import_backup(&self, source: &Path) -> Result<(), String> {
        reject_symlink(source)?;
        let mut bytes = Vec::new();
        File::open(source)
            .map_err(|e| format!("无法打开备份文件：{e}"))?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("备份文件超过 4 MiB，无法恢复".into());
        }
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("备份文件格式无效：{e}"))?;
        let mut payload = if value["format"] == "qidu-library" && value["version"] == 1 {
            value["library"].clone()
        } else if value.get("format").is_none()
            && value["books"].is_array()
            && value["settings"].is_object()
        {
            value
        } else {
            return Err("备份文件格式不受支持".into());
        };
        if !payload.is_object() || !payload["books"].is_array() || !payload["settings"].is_object()
        {
            return Err("备份文件缺少有效的书架或设置记录".into());
        }
        normalize_read_chapters(&mut payload)?;
        let valid_groups = validate_groups_schema(&mut payload)?;
        let raw_payload = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let temp_path = temp.path().join("library.json");
        std::fs::write(&temp_path, &raw_payload).map_err(|e| e.to_string())?;
        let normalized = hongguo_reader_demo::library::Library::open(temp_path)
            .map_err(|e| format!("备份校验失败：{e}"))?;
        // Apply Library::open's normalization to known fields while preserving unknown keys.
        payload["settings"]["font_size"] = serde_json::json!(normalized.settings.font_size);
        payload["settings"]["line_height"] = serde_json::json!(normalized.settings.line_height);
        payload["settings"]["text_width"] = serde_json::json!(normalized.settings.text_width);
        payload["settings"]["paragraph_gap"] = serde_json::json!(normalized.settings.paragraph_gap);
        payload["settings"]["reading_theme"] = serde_json::json!(normalized.settings.reading_theme);
        payload["settings"]["reading_font"] = serde_json::json!(normalized.settings.reading_font);
        payload["settings"]["reading_align"] = serde_json::json!(normalized.settings.reading_align);
        payload["settings"]["reading_brightness"] =
            serde_json::json!(normalized.settings.reading_brightness);
        let sort = if normalized.settings.shelf_sort > 2 {
            0
        } else {
            normalized.settings.shelf_sort
        };
        payload["settings"]["shelf_sort"] = serde_json::json!(sort);
        payload["search_history"] = serde_json::json!(normalized.search_history);
        if let Some(books) = payload["books"].as_array_mut() {
            for (raw_book, typed) in books.iter_mut().zip(normalized.books.iter()) {
                match raw_book.get("group") {
                    None | Some(Value::Null) => {
                        if let Some(obj) = raw_book.as_object_mut() {
                            obj.remove("group");
                        }
                    }
                    Some(Value::String(group)) => {
                        if !valid_groups.iter().any(|g| g == group)
                            && let Some(obj) = raw_book.as_object_mut()
                        {
                            obj.remove("group");
                        }
                    }
                    Some(_) => return Err("备份文件中的书籍分组字段格式无效".into()),
                }
                if let (Some(raw_pos), Some(typed_pos)) = (
                    raw_book.get_mut("position").and_then(Value::as_object_mut),
                    typed.position.as_ref(),
                ) {
                    raw_pos.insert("scroll".into(), serde_json::json!(typed_pos.scroll));
                    raw_pos.insert(
                        "text_anchor".into(),
                        serde_json::json!(typed_pos.text_anchor),
                    );
                }
                if let Some(raw_marks) = raw_book.get_mut("bookmarks").and_then(Value::as_array_mut)
                {
                    raw_marks.truncate(200);
                    for (raw_mark, typed_mark) in raw_marks.iter_mut().zip(typed.bookmarks.iter()) {
                        if let Some(obj) = raw_mark.as_object_mut() {
                            obj.insert("scroll".into(), serde_json::json!(typed_mark.scroll));
                            obj.insert(
                                "text_anchor".into(),
                                serde_json::json!(typed_mark.text_anchor),
                            );
                        }
                    }
                }
            }
        }
        self.update(|document| {
            *document = payload;
            Ok(())
        })
    }

    fn read_raw_unlocked(&self) -> Result<Value, String> {
        let path = self.root.join("library.json");
        reject_symlink(&path)?;
        let original = match File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                bytes
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => b"{}".to_vec(),
            Err(error) => return Err(error.to_string()),
        };
        if original.len() > MAX_BYTES {
            return Err("预览书库超过 4 MiB，无法读取".into());
        }
        serde_json::from_slice::<hongguo_reader_demo::library::Library>(&original)
            .map_err(|e| format!("无法读取预览书库（{}）：{e}", path.display()))?;
        serde_json::from_slice(&original).map_err(|e| e.to_string())
    }

    pub fn read_library_and_raw(
        &self,
    ) -> Result<(hongguo_reader_demo::library::Library, Value), String> {
        let _guard = self.transaction.lock().map_err(|_| "无法访问保存队列")?;
        let raw = self.read_raw_unlocked()?;
        let bytes = serde_json::to_vec(&raw).map_err(|e| e.to_string())?;
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let temp_path = temp.path().join("library.json");
        std::fs::write(&temp_path, bytes).map_err(|e| e.to_string())?;
        let mut library = hongguo_reader_demo::library::Library::open(temp_path)
            .map_err(|e| format!("预览书库格式错误：{e}"))?;
        if library.settings.shelf_sort > 2 {
            library.settings.shelf_sort = 0;
        }
        Ok((library, raw))
    }

    pub fn update(
        &self,
        change: impl FnOnce(&mut Value) -> Result<(), String>,
    ) -> Result<(), String> {
        let _guard = self.transaction.lock().map_err(|_| "无法访问保存队列")?;
        let path = self.root.join("library.json");
        reject_symlink(&path)?;
        let original = match File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                bytes
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => b"{}".to_vec(),
            Err(error) => return Err(error.to_string()),
        };
        if original.len() > MAX_BYTES {
            return Err("预览书库超过 4 MiB，未保存".into());
        }
        // Validate the legacy schema without using it to serialize: newer fields must survive.
        serde_json::from_slice::<hongguo_reader_demo::library::Library>(&original)
            .map_err(|e| format!("预览书库格式错误，未覆盖原文件：{e}"))?;
        let mut document: Value = serde_json::from_slice(&original).map_err(|e| e.to_string())?;
        let before = document.clone();
        change(&mut document)?;
        if document == before && (path.exists() || document == serde_json::json!({})) {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("预览书库超过 4 MiB，未保存".into());
        }
        serde_json::from_slice::<hongguo_reader_demo::library::Library>(&bytes)
            .map_err(|e| format!("预览书库写回结果格式错误，已拒绝落盘：{e}"))?;
        if path.exists() {
            let backups = self.root.join("preview-backups");
            reject_symlink(&backups)?;
            std::fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
            for index in (1..5).rev() {
                let source = backups.join(format!("library-{index}.json"));
                if source.symlink_metadata().is_ok() {
                    std::fs::rename(source, backups.join(format!("library-{}.json", index + 1)))
                        .map_err(|e| e.to_string())?;
                }
            }
            atomic_write(&backups.join("library-1.json"), &original)?;
        }
        atomic_write(&path, &bytes)
    }
}

fn normalize_read_chapters(payload: &mut Value) -> Result<(), String> {
    let Some(value) = payload.get_mut("read_chapters") else {
        return Ok(());
    };
    if value.is_null() {
        payload.as_object_mut().unwrap().remove("read_chapters");
        return Ok(());
    }
    let chapters = value
        .as_object()
        .ok_or("备份文件中的 read_chapters 字段格式无效")?;
    let mut normalized =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    for (book_id, items) in chapters {
        let items = items
            .as_array()
            .ok_or("备份文件中的 read_chapters 字段格式无效")?;
        let mut ids = std::collections::BTreeSet::new();
        for item in items {
            let item = item
                .as_str()
                .ok_or("备份文件中的 read_chapters 字段格式无效")?;
            ids.insert(item.to_owned());
        }
        if !ids.is_empty() {
            normalized.insert(book_id.clone(), ids);
        }
    }
    if normalized.is_empty() {
        payload.as_object_mut().unwrap().remove("read_chapters");
    } else {
        *payload.get_mut("read_chapters").unwrap() =
            serde_json::to_value(normalized).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn validate_groups_schema(payload: &mut Value) -> Result<Vec<String>, String> {
    let mut valid = Vec::new();
    match payload.get("groups") {
        None | Some(Value::Null) => {
            if let Some(obj) = payload.as_object_mut() {
                obj.remove("groups");
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                let Some(raw_name) = item.as_str() else {
                    return Err("备份文件中的分组列表格式无效".into());
                };
                let name = raw_name.trim();
                if name.is_empty()
                    || name.chars().count() > 40
                    || name.chars().any(char::is_control)
                    || matches!(name, "所有分组" | "未分组")
                {
                    return Err("备份文件中的分组名称无效".into());
                }
                if !valid.iter().any(|existing| existing == name) {
                    valid.push(name.to_owned());
                }
            }
            if valid.is_empty() {
                if let Some(obj) = payload.as_object_mut() {
                    obj.remove("groups");
                }
            } else {
                payload["groups"] = serde_json::json!(&valid);
            }
        }
        Some(_) => return Err("备份文件中的分组列表格式无效".into()),
    }
    Ok(valid)
}

fn reject_symlink(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err("预览写入路径不能是符号链接".into())
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut temporary = tempfile::NamedTempFile::new_in(path.parent().ok_or("无效的保存目录")?)
        .map_err(|e| e.to_string())?;
    temporary.write_all(bytes).map_err(|e| e.to_string())?;
    temporary.flush().map_err(|e| e.to_string())?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patches_latest_document_preserving_unknown_fields_and_complete_backups() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("library.json");
        std::fs::write(
            &file,
            br#"{"future":{"groups":["a"]},"settings":{"voice":"future"}}"#,
        )
        .unwrap();
        let store = PreviewStore::open(directory.path()).unwrap();
        // Read at transaction time, not when the app started.
        let original = br#"{"future":{"groups":["a","b"]},"settings":{"voice":"future"}}"#;
        std::fs::write(&file, original).unwrap();
        store
            .update(|value| {
                value["settings"]["night"] = json!(true);
                Ok(())
            })
            .unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            saved,
            json!({"future":{"groups":["a","b"]},"settings":{"voice":"future","night":true}})
        );
        assert_eq!(
            std::fs::read(directory.path().join("preview-backups/library-1.json")).unwrap(),
            original
        );
        for size in 16..23 {
            store
                .update(|value| {
                    value["settings"]["font_size"] = json!(size);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(
            std::fs::read_dir(directory.path().join("preview-backups"))
                .unwrap()
                .count(),
            5
        );
        assert!(hongguo_reader_demo::library::Library::open(file).is_ok());
    }

    #[test]
    fn protects_ai_files_and_normalizes_restored_read_chapter_sets() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join("library.json"), b"{}").unwrap();
        let store = PreviewStore::open(root).unwrap();
        for name in ["ai-settings.json", "ai-chapter-scores.sqlite"] {
            assert!(store.export_backup(&root.join(name)).is_err());
        }

        let backup = root.join("backup.json");
        std::fs::write(
            &backup,
            serde_json::to_vec(&json!({
                "format": "qidu-library",
                "version": 1,
                "library": {
                    "books": [],
                    "settings": {},
                    "read_chapters": {"book": ["b", "a", "a"], "empty": []},
                    "future_extension": {"keep": true}
                }
            }))
            .unwrap(),
        )
        .unwrap();
        store.import_backup(&backup).unwrap();
        let restored: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(restored["read_chapters"], json!({"book":["a","b"]}));
        assert_eq!(restored["future_extension"], json!({"keep":true}));
    }

    #[test]
    fn rejects_invalid_documents_and_failed_patches_without_overwriting() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("library.json");
        let store = PreviewStore::open(directory.path()).unwrap();
        for original in ["{broken", "null", r#"{"books":false}"#] {
            std::fs::write(&file, original).unwrap();
            assert!(
                store
                    .update(|v| {
                        v["night"] = json!(true);
                        Ok(())
                    })
                    .is_err()
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        }
        std::fs::write(&file, "{}").unwrap();
        assert!(
            store
                .update(|v| {
                    v["partial"] = json!(true);
                    Err("failed".into())
                })
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
        assert!(
            store
                .update(|v| {
                    v["books"] =
                        json!([{"book":{"book_id":"","book_name":"x","author":"y"},"pinned":true}]);
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{}");
    }

    #[test]
    fn only_one_preview_writer_may_open_a_directory() {
        let directory = tempfile::tempdir().unwrap();
        let first = PreviewStore::open(directory.path()).unwrap();
        assert!(PreviewStore::open(directory.path()).is_err());
        drop(first);
        assert!(PreviewStore::open(directory.path()).is_ok());
    }

    #[test]
    fn concurrent_patches_are_serialized_and_oversized_input_is_untouched() {
        use std::sync::Arc;
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("library.json");
        std::fs::write(&file, "{}").unwrap();
        let store = Arc::new(PreviewStore::open(directory.path()).unwrap());
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let store = Arc::clone(&store);
                std::thread::spawn(move || {
                    store
                        .update(|value| {
                            value["future_count"] =
                                json!(value["future_count"].as_u64().unwrap_or(0) + 1);
                            Ok(())
                        })
                        .unwrap()
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let raw: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(raw["future_count"], 8);
        let original = format!("{{\"future\":\"{}\"}}", "x".repeat(MAX_BYTES));
        std::fs::write(&file, &original).unwrap();
        assert!(
            store
                .update(|value| {
                    value["settings"] = json!({});
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(file).unwrap(), original);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_library_and_backup_directory_symlinks() {
        use std::os::unix::fs::symlink;
        let live = tempfile::tempdir().unwrap();
        let preview = tempfile::tempdir().unwrap();
        std::fs::write(live.path().join("library.json"), "{}").unwrap();
        symlink(
            live.path().join("library.json"),
            preview.path().join("library.json"),
        )
        .unwrap();
        let store = PreviewStore::open(preview.path()).unwrap();
        assert!(store.update(|_| Ok(())).is_err());
        std::fs::remove_file(preview.path().join("library.json")).unwrap();
        std::fs::write(preview.path().join("library.json"), "{}").unwrap();
        symlink(live.path(), preview.path().join("preview-backups")).unwrap();
        assert!(
            store
                .update(|v| {
                    v["settings"] = json!({"night":true});
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(live.path().join("library.json")).unwrap(),
            "{}"
        );
    }
}

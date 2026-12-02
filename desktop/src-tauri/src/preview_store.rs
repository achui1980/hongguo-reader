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

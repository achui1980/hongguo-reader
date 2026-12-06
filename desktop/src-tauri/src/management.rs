#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_usage_counts_cache_and_downloaded_payloads_without_modifying_database() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("reader-cache.sqlite");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE reading_v1(payload BLOB);
             CREATE TABLE offline_v1(payload BLOB);
             INSERT INTO reading_v1 VALUES (X'010203');
             INSERT INTO offline_v1 VALUES (X'0102030405');",
        )
        .unwrap();
        drop(db);
        let original = std::fs::read(&path).unwrap();
        let usage = storage_usage(&path).unwrap();
        assert_eq!(usage.cache_bytes, 3);
        assert_eq!(usage.offline_bytes, 5);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn absent_cache_is_empty_but_invalid_database_reports_an_error() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("reader-cache.sqlite");
        let usage = storage_usage(&path).unwrap();
        assert_eq!((usage.cache_bytes, usage.offline_bytes), (0, 0));
        assert!(!path.exists());
        std::fs::write(&path, "not a database").unwrap();
        assert!(storage_usage(&path).is_err());
    }
}
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub struct StorageUsage {
    cache_bytes: i64,
    offline_bytes: i64,
}

fn storage_usage(path: &Path) -> Result<StorageUsage, String> {
    if !path
        .try_exists()
        .map_err(|e| format!("无法检查阅读缓存：{e}"))?
    {
        return Ok(StorageUsage {
            cache_bytes: 0,
            offline_bytes: 0,
        });
    }
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("无法打开阅读缓存：{e}"))?;
    db.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| format!("无法读取阅读缓存：{e}"))?;
    db.query_row(
        "SELECT (SELECT COALESCE(SUM(LENGTH(payload)), 0) FROM reading_v1),
                (SELECT COALESCE(SUM(LENGTH(payload)), 0) FROM offline_v1)",
        [],
        |row| {
            Ok(StorageUsage {
                cache_bytes: row.get(0)?,
                offline_bytes: row.get(1)?,
            })
        },
    )
    .map_err(|e| format!("无法统计阅读数据：{e}"))
}

#[tauri::command]
pub async fn reading_storage_usage(
    state: tauri::State<'_, Result<std::sync::Arc<crate::local_reader::PreviewLibrary>, String>>,
) -> Result<StorageUsage, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        let root = library.root.as_ref().ok_or("尚未连接书库")?;
        storage_usage(&root.join("reader-cache.sqlite"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_export_directory(
    state: tauri::State<'_, Result<std::sync::Arc<crate::local_reader::PreviewLibrary>, String>>,
    directory: String,
) -> Result<String, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.save_export_directory(&directory))
        .await
        .map_err(|e| e.to_string())?
}

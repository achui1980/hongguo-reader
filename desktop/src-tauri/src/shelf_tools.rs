use crate::local_reader::PreviewLibrary;
use hongguo_reader_demo::local_books::PreparedBook;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Default)]
pub struct ImportSession {
    generation: AtomicU64,
    draft: Mutex<Option<(u64, Arc<PreparedBook>)>>,
}

#[derive(Clone, Serialize)]
pub struct ImportPreview {
    pub ticket: u64,
    pub title: String,
    pub author: String,
    pub chapters: usize,
    pub format: &'static str,
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PrepareImportReply {
    Cancelled,
    Ready(ImportPreview),
}

#[derive(Serialize)]
pub struct CommitImportReply {
    pub book_id: String,
    pub title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareImportRequest {
    #[serde(default)]
    pub pick_file: bool,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

pub(crate) fn extract_groups(raw: &Value) -> (Vec<String>, HashMap<String, String>) {
    let groups: Vec<String> = raw["groups"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut book_groups = HashMap::new();
    if let Some(books) = raw["books"].as_array() {
        for book in books {
            if let (Some(id), Some(group)) = (
                book["book"]["book_id"].as_str(),
                book.get("group").and_then(Value::as_str),
            ) {
                if groups.iter().any(|item| item == group) {
                    book_groups.insert(id.to_owned(), group.to_owned());
                }
            }
        }
    }
    (groups, book_groups)
}

fn ensure_array<'a>(object: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>, String> {
    if object[key].is_null() {
        object[key] = serde_json::json!([]);
    }
    object[key]
        .as_array_mut()
        .ok_or_else(|| format!("书库字段 {key} 格式无效"))
}

fn strip_dangling_groups(raw: &mut Value, valid_groups: &[String]) {
    if let Some(books) = raw["books"].as_array_mut() {
        for book in books {
            let keep = book
                .get("group")
                .and_then(Value::as_str)
                .is_some_and(|group| valid_groups.iter().any(|existing| existing == group));
            if !keep
                && book.get("group").is_some()
                && let Some(obj) = book.as_object_mut()
            {
                obj.remove("group");
            }
        }
    }
}

fn validate_group_name(groups: &[String], name: &str, except: Option<&str>) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
        return Err("分组名称须为 1–40 个字符，且不能包含控制字符。".into());
    }
    if matches!(name, "所有分组" | "未分组") {
        return Err("这是书架保留的名称，请换一个。".into());
    }
    if groups
        .iter()
        .any(|existing| existing == name && Some(existing.as_str()) != except)
    {
        return Err("已有同名分组。".into());
    }
    Ok(())
}

fn format_label(format: hongguo_reader_demo::library::LocalFormat) -> &'static str {
    use hongguo_reader_demo::library::LocalFormat;
    match format {
        LocalFormat::Txt => "txt",
        LocalFormat::Epub => "epub",
        LocalFormat::Mobi => "mobi",
    }
}

fn pick_local_book_file() -> Result<Option<std::path::PathBuf>, String> {
    if !cfg!(target_os = "macos") {
        return Err("当前平台暂不支持原生文件选择器，请填写路径或使用下载链接".into());
    }
    let output = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "POSIX path of (choose file with prompt \"选择 TXT、EPUB 或 MOBI 书籍\")",
        ])
        .output()
        .map_err(|_| "无法调用系统文件选择器".to_string())?;
    if !output.status.success() {
        return if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
            Ok(None)
        } else {
            Err("无法读取所选文件路径".into())
        };
    }
    let mut path = String::from_utf8(output.stdout).map_err(|_| "文件路径编码无效".to_string())?;
    if path.ends_with('\n') {
        path.pop();
    }
    Ok(Some(std::path::PathBuf::from(path)))
}

impl PreviewLibrary {
    pub fn shelf_pin_book(&self, book_id: &str, pinned: bool) -> Result<bool, String> {
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        store.update(|raw| {
            let books = ensure_array(raw, "books")?;
            let entry = books
                .iter_mut()
                .find(|item| item["book"]["book_id"].as_str() == Some(book_id))
                .ok_or("书库中没有找到这本书")?;
            entry["pinned"] = serde_json::json!(pinned);
            Ok(())
        })?;
        Ok(pinned)
    }

    pub fn shelf_remove_book(&self, book_id: &str) -> Result<(), String> {
        self.cancel_heatmap_for_book(book_id);
        self.cancel_summary_for_book(book_id);
        self.stop_read_aloud_for_book(book_id);
        self.end_reading_stats_for_book(book_id);
        self.cancel_download_for_book(book_id);
        self.reset_online_book_memory(book_id);
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        store.update(|raw| {
            let books = ensure_array(raw, "books")?;
            books.retain(|item| item["book"]["book_id"].as_str() != Some(book_id));
            Ok(())
        })?;
        self.stop_read_aloud_for_book(book_id);
        self.end_reading_stats_for_book(book_id);
        self.cancel_download_for_book(book_id);
        self.reset_online_book_memory(book_id);
        self.invalidate_local_cache(Some(book_id));
        self.cancel_heatmap_for_book(book_id);
        self.cancel_summary_for_book(book_id);
        self.delete_book_summaries(book_id);
        Ok(())
    }

    pub fn shelf_clear_unpinned(&self) -> Result<(), String> {
        self.cancel_all_heatmaps();
        self.reset_all_online_state();
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let mut removed_ids = Vec::new();
        store.update(|raw| {
            let books = ensure_array(raw, "books")?;
            books.retain(|item| {
                let keep = item["pinned"].as_bool().unwrap_or(false);
                if !keep && let Some(id) = item["book"]["book_id"].as_str() {
                    removed_ids.push(id.to_owned());
                }
                keep
            });
            Ok(())
        })?;
        self.cancel_summary_if_book_missing();
        for id in &removed_ids {
            self.delete_book_summaries(id);
        }
        self.prune_orphaned_summaries();
        self.reset_all_online_state();
        self.invalidate_local_cache(None);
        self.stop_read_aloud_if_book_missing();
        self.end_reading_stats_if_book_missing();
        self.cancel_download_if_book_missing();
        Ok(())
    }

    pub fn shelf_create_group(&self, name: &str) -> Result<Vec<String>, String> {
        let name = name.trim();
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let mut updated = Vec::new();
        store.update(|raw| {
            let (mut current, _) = extract_groups(raw);
            strip_dangling_groups(raw, &current);
            validate_group_name(&current, name, None)?;
            current.push(name.to_owned());
            raw["groups"] = serde_json::json!(&current);
            updated = current;
            Ok(())
        })?;
        Ok(updated)
    }

    pub fn shelf_rename_group(&self, old: &str, name: &str) -> Result<Vec<String>, String> {
        let name = name.trim();
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let mut updated = Vec::new();
        store.update(|raw| {
            let (mut current, _) = extract_groups(raw);
            strip_dangling_groups(raw, &current);
            validate_group_name(&current, name, Some(old))?;
            let slot = current
                .iter_mut()
                .find(|existing| existing.as_str() == old)
                .ok_or("分组不存在。")?;
            *slot = name.to_owned();
            raw["groups"] = serde_json::json!(&current);
            if let Some(books) = raw["books"].as_array_mut() {
                for book in books {
                    if book.get("group").and_then(Value::as_str) == Some(old) {
                        book["group"] = serde_json::json!(name);
                    }
                }
            }
            updated = current;
            Ok(())
        })?;
        Ok(updated)
    }

    pub fn shelf_delete_group(&self, name: &str) -> Result<Vec<String>, String> {
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let mut updated = Vec::new();
        store.update(|raw| {
            let (mut current, _) = extract_groups(raw);
            let Some(index) = current.iter().position(|existing| existing == name) else {
                return Err("分组不存在。".into());
            };
            current.remove(index);
            if current.is_empty() {
                if let Some(obj) = raw.as_object_mut() {
                    obj.remove("groups");
                }
            } else {
                raw["groups"] = serde_json::json!(&current);
            }
            if let Some(books) = raw["books"].as_array_mut() {
                for book in books {
                    if book.get("group").and_then(Value::as_str) == Some(name) {
                        if let Some(obj) = book.as_object_mut() {
                            obj.remove("group");
                        }
                    }
                }
            }
            updated = current;
            Ok(())
        })?;
        Ok(updated)
    }

    pub fn shelf_move_book_group(&self, book_id: &str, group: Option<&str>) -> Result<(), String> {
        let group = group.map(str::trim).filter(|item| !item.is_empty());
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        store.update(|raw| {
            let (current, _) = extract_groups(raw);
            if let Some(target) = group {
                if !current.iter().any(|existing| existing == target) {
                    return Err("目标分组不存在。".into());
                }
            }
            let books = ensure_array(raw, "books")?;
            let entry = books
                .iter_mut()
                .find(|item| item["book"]["book_id"].as_str() == Some(book_id))
                .ok_or("书库中没有找到这本书")?;
            if let Some(target) = group {
                entry["group"] = serde_json::json!(target);
            } else if let Some(obj) = entry.as_object_mut() {
                obj.remove("group");
            }
            Ok(())
        })
    }

    pub fn prepare_local_import(
        &self,
        request: PrepareImportRequest,
    ) -> Result<PrepareImportReply, String> {
        use hongguo_reader_demo::local_books::{ImportInput, prepare_book};
        if self.store.is_none() || self.root.is_none() {
            return Err("尚未连接预览书库".into());
        }
        let ticket = self.imports.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let input = if request.pick_file {
            match pick_local_book_file()? {
                Some(path) => ImportInput::File(path),
                None => return Ok(PrepareImportReply::Cancelled),
            }
        } else if let Some(path) = request
            .path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            ImportInput::File(std::path::PathBuf::from(path))
        } else if let Some(url) = request
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            ImportInput::Url(url.to_owned())
        } else {
            return Err("请选择书籍文件或输入下载链接".into());
        };
        let draft = prepare_book(input).map_err(|e| e.to_string())?;
        let preview = ImportPreview {
            ticket,
            title: draft.parsed.title.clone(),
            author: draft.parsed.author.clone(),
            chapters: draft.parsed.chapters.len(),
            format: format_label(draft.parsed.format),
        };
        let mut guard = self.imports.draft.lock().map_err(|_| "无法访问导入会话")?;
        if self.imports.generation.load(Ordering::Acquire) != ticket {
            return Ok(PrepareImportReply::Cancelled);
        }
        *guard = Some((ticket, Arc::new(draft)));
        Ok(PrepareImportReply::Ready(preview))
    }

    pub fn commit_local_import(
        &self,
        ticket: u64,
        title: &str,
    ) -> Result<CommitImportReply, String> {
        use hongguo_reader_demo::local_books::commit_prepared_book;
        let root = self.root.as_ref().ok_or("尚未连接预览书库")?;
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let draft = {
            let guard = self.imports.draft.lock().map_err(|_| "无法访问导入会话")?;
            match guard.as_ref() {
                Some((saved_ticket, draft)) if *saved_ticket == ticket => Arc::clone(draft),
                _ => return Err("导入预览已过期，请重新读取文件或链接".into()),
            }
        };
        let entry = commit_prepared_book(root, &draft, title).map_err(|e| e.to_string())?;
        let id = entry.book.book_id.clone();
        let format_str = format_label(entry.format);
        let words = entry.word_count.to_string();
        let mut final_title = entry.book.title.clone();
        let save_result = store.update(|raw| {
            let books = ensure_array(raw, "books")?;
            if let Some(existing) = books
                .iter_mut()
                .find(|item| item["book"]["book_id"].as_str() == Some(id.as_str()))
            {
                let kind = existing["origin"]["kind"].as_str().unwrap_or("hongguo");
                let existing_fmt = existing["origin"]["format"].as_str();
                if kind != "local" || existing_fmt != Some(format_str) {
                    return Err("无法登记本地书籍，请重试".into());
                }
                existing["pinned"] = serde_json::json!(true);
                if existing
                    .get("word_number")
                    .and_then(Value::as_str)
                    .and_then(hongguo_reader_demo::library::valid_word_number)
                    .is_none()
                {
                    existing["word_number"] = serde_json::json!(words);
                }
                if let Some(existing_title) = existing["book"]["book_name"].as_str() {
                    final_title = existing_title.to_owned();
                }
            } else {
                books.push(serde_json::json!({
                    "book": entry.book,
                    "origin": { "kind": "local", "format": format_str },
                    "listing": null,
                    "word_number": words,
                    "pinned": true,
                    "position": null,
                    "catalog_ids": null,
                    "unread_updates": [],
                    "bookmarks": []
                }));
            }
            Ok(())
        });
        if let Err(error) = save_result {
            let mut message = format!("书架保存失败，请检查权限后重试（{error}）");
            if let Some(path) = entry.new_original
                && let Err(remove_err) = std::fs::remove_file(path)
                && remove_err.kind() != std::io::ErrorKind::NotFound
            {
                message.push_str("；未能清理本次导入的文件");
            }
            return Err(message);
        }
        self.invalidate_local_cache(Some(&id));
        if let Ok(mut guard) = self.imports.draft.lock()
            && guard
                .as_ref()
                .is_some_and(|(saved_ticket, _)| *saved_ticket == ticket)
        {
            *guard = None;
        }
        Ok(CommitImportReply {
            book_id: id,
            title: final_title,
        })
    }

    pub fn cancel_local_import(&self) {
        self.imports.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.imports.draft.lock() {
            *guard = None;
        }
    }

    pub fn prepare_source_config(&self, url: &str) -> Result<String, String> {
        if self.store.is_none() {
            return Err("尚未连接预览书库".into());
        }
        let config = hongguo_reader_demo::source_config::download_source_config(url)
            .map_err(|e| e.to_string())?;
        let library = self.library()?;
        Ok(library
            .custom_hongguo_name()
            .unwrap_or(&config.name)
            .to_owned())
    }

    pub fn save_source_name(&self, name: &str) -> Result<String, String> {
        let name = name.trim();
        if !(1..=80).contains(&name.chars().count()) || name.chars().any(char::is_control) {
            return Err("显示名应为 1–80 个字符，且不能包含控制字符".into());
        }
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        store.update(|raw| {
            raw["hongguo_name"] = serde_json::json!(name);
            Ok(())
        })?;
        Ok(name.to_owned())
    }

    pub fn export_library_backup(&self, path: &str) -> Result<(), String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err("请输入备份保存路径".into());
        }
        self.reading_stats_flush()?;
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        store.export_backup(std::path::Path::new(trimmed))
    }

    pub fn restore_library_backup(&self, path: &str) -> Result<(), String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err("请输入要恢复的备份文件路径".into());
        }
        self.cancel_all_heatmaps();
        self.cancel_all_summaries();
        self.cancel_all_downloads();
        let _ = self.persist_pending_reading_stats();
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        store.import_backup(std::path::Path::new(trimmed))?;
        self.cancel_all_summaries();
        self.prune_orphaned_summaries();
        self.stop_read_aloud_all();
        self.cancel_all_downloads();
        self.reset_all_online_state();
        self.invalidate_local_cache(None);
        self.on_reading_stats_backup_restored();
        Ok(())
    }
}

#[tauri::command]
pub async fn shelf_pin_book(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
    pinned: bool,
) -> Result<bool, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.shelf_pin_book(&book_id, pinned))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn shelf_remove_book(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.shelf_remove_book(&book_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn shelf_clear_unpinned(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.shelf_clear_unpinned())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn shelf_create_group(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    name: String,
) -> Result<Vec<String>, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.shelf_create_group(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn shelf_rename_group(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    old: String,
    name: String,
) -> Result<Vec<String>, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.shelf_rename_group(&old, &name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn shelf_delete_group(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    name: String,
) -> Result<Vec<String>, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.shelf_delete_group(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn shelf_move_book_group(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    book_id: String,
    group: Option<String>,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.shelf_move_book_group(&book_id, group.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn prepare_local_import(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: PrepareImportRequest,
) -> Result<PrepareImportReply, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.prepare_local_import(request))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn commit_local_import(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    ticket: u64,
    title: String,
) -> Result<CommitImportReply, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.commit_local_import(ticket, &title))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_local_import(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    library.cancel_local_import();
    Ok(())
}

#[tauri::command]
pub async fn prepare_source_config(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    url: String,
) -> Result<String, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.prepare_source_config(&url))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_source_name(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    name: String,
) -> Result<String, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.save_source_name(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_library_backup(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    path: String,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.export_library_backup(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn restore_library_backup(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    path: String,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.restore_library_backup(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{
        library::{LocalFormat, ReadingPosition},
        local_books::open_local_book,
    };
    use serde_json::json;
    use std::{
        io::{Cursor, Read, Write},
        net::TcpListener,
    };

    fn epub_bytes() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("mimetype", "application/epub+zip"),
            (
                "META-INF/container.xml",
                "<container><rootfiles><rootfile full-path='OPS/book.opf'/></rootfiles></container>",
            ),
            (
                "OPS/book.opf",
                "<package xmlns:dc='http://purl.org/dc/elements/1.1/'><metadata><dc:title>电子书样本</dc:title><dc:creator>云舟</dc:creator></metadata><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/></spine></package>",
            ),
            (
                "OPS/a.xhtml",
                "<html><body><h1>首章</h1><p>EPUB 正文段落。</p></body></html>",
            ),
        ] {
            zip.start_file(name, opts).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn mobi_bytes() -> Vec<u8> {
        let record = b"<p>MOBI body</p>";
        let first = 94u32;
        let second = first + 40;
        let mut bytes = vec![0; second as usize];
        bytes[60..68].copy_from_slice(b"BOOKMOBI");
        bytes[76..78].copy_from_slice(&2u16.to_be_bytes());
        bytes[78..82].copy_from_slice(&first.to_be_bytes());
        bytes[86..90].copy_from_slice(&second.to_be_bytes());
        let header = &mut bytes[first as usize..];
        header[..2].copy_from_slice(&1u16.to_be_bytes());
        header[4..8].copy_from_slice(&(record.len() as u32).to_be_bytes());
        header[8..10].copy_from_slice(&1u16.to_be_bytes());
        header[10..12].copy_from_slice(&4096u16.to_be_bytes());
        header[16..20].copy_from_slice(b"MOBI");
        header[20..24].copy_from_slice(&24u32.to_be_bytes());
        header[28..32].copy_from_slice(&65001u32.to_be_bytes());
        header[36..40].copy_from_slice(&6u32.to_be_bytes());
        bytes.extend_from_slice(record);
        bytes
    }

    fn serve_once(
        content_type: &'static str,
        path_hint: &'static str,
        body: Vec<u8>,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/{}", listener.local_addr().unwrap(), path_hint);
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 2048]);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
        });
        (url, handle)
    }

    #[test]
    fn imports_txt_epub_mobi_dedupes_existing_and_rolls_back_new_original_on_save_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&json!({
                "reading_stats": {"2026-11-30": {"100": {"title": "书", "totals": {"reading_ms": 3000, "listening_ms": 0}}}},
                "future_extension": {"days": 3},
                "books": []
            }))
            .unwrap(),
        )
        .unwrap();
        let reader = PreviewLibrary::open(Some(root), &[]).unwrap();

        let txt_path = root.join("input.txt");
        std::fs::write(&txt_path, "第一章 晨雾\n\nTXT 正文。\n").unwrap();
        let PrepareImportReply::Ready(txt_preview) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(txt_path.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected ready preview");
        };
        assert_eq!(txt_preview.format, "txt");
        assert_eq!(txt_preview.chapters, 1);

        // Simulate library.json save failure by replacing library.json with a directory.
        std::fs::remove_file(root.join("library.json")).unwrap();
        std::fs::create_dir(root.join("library.json")).unwrap();
        let err = reader.commit_local_import(txt_preview.ticket, "自定义 TXT 书名");
        assert!(err.is_err());
        // New original must be rolled back, and draft must remain retryable!
        let local_files = std::fs::read_dir(root.join("local-books"))
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(
            local_files, 0,
            "new original must be rolled back when library save fails"
        );

        std::fs::remove_dir(root.join("library.json")).unwrap();
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&json!({"reading_stats":{"2026-11-30":{"100":{"title":"书","totals":{"reading_ms":3000,"listening_ms":0}}}},"future_extension":{"days":3},"books":[]})).unwrap(),
        )
        .unwrap();
        let committed = reader
            .commit_local_import(txt_preview.ticket, "自定义 TXT 书名")
            .unwrap();
        assert_eq!(committed.title, "自定义 TXT 书名");
        assert!(open_local_book(root, &committed.book_id, LocalFormat::Txt).is_ok());

        // Set progress, group, and unpin, then re-import the exact same bytes via URL:
        // must re-pin without clobbering existing custom title, progress, or group;
        // and if library save fails on an existing original, the existing original MUST survive.
        reader.shelf_create_group("本地精选").unwrap();
        reader
            .shelf_move_book_group(&committed.book_id, Some("本地精选"))
            .unwrap();
        reader.shelf_pin_book(&committed.book_id, false).unwrap();
        reader
            .save_local_position_for_test(
                &committed.book_id,
                ReadingPosition {
                    item_id: "local-chapter:0".into(),
                    chapter_title: "第一章 晨雾".into(),
                    scroll: 12.0,
                    text_anchor: Some((0, 0.25)),
                },
            )
            .unwrap();

        let (url, handle) = serve_once(
            "text/plain; charset=utf-8",
            "same.txt",
            "第一章 晨雾\n\nTXT 正文。\n".as_bytes().to_vec(),
        );
        let PrepareImportReply::Ready(dup_preview) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: None,
                url: Some(url),
            })
            .unwrap()
        else {
            panic!("expected URL preview");
        };
        handle.join().unwrap();

        let saved_raw = std::fs::read(root.join("library.json")).unwrap();
        std::fs::remove_file(root.join("library.json")).unwrap();
        std::fs::create_dir(root.join("library.json")).unwrap();
        assert!(
            reader
                .commit_local_import(dup_preview.ticket, "新标题")
                .is_err()
        );
        assert!(
            open_local_book(root, &committed.book_id, LocalFormat::Txt).is_ok(),
            "preexisting original must survive failed save"
        );
        std::fs::remove_dir(root.join("library.json")).unwrap();
        std::fs::write(root.join("library.json"), saved_raw).unwrap();

        let merged = reader
            .commit_local_import(dup_preview.ticket, "新标题")
            .unwrap();
        assert_eq!(merged.title, "自定义 TXT 书名");
        let shelf = reader.shelf().unwrap();
        let entry = shelf
            .books
            .iter()
            .find(|b| b.id == committed.book_id)
            .unwrap();
        assert!(entry.pinned);
        assert_eq!(entry.group.as_deref(), Some("本地精选"));
        assert!(entry.position.is_some());

        // Also import real EPUB and MOBI files and read their chapters through PreviewLibrary.
        let epub_file = root.join("sample.epub");
        std::fs::write(&epub_file, epub_bytes()).unwrap();
        let PrepareImportReply::Ready(epub_prev) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(epub_file.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected epub preview");
        };
        assert_eq!(epub_prev.format, "epub");
        let epub_done = reader
            .commit_local_import(epub_prev.ticket, &epub_prev.title)
            .unwrap();
        assert!(
            reader
                .read_for_test(&epub_done.book_id)
                .unwrap()
                .chapter_text
                .contains("EPUB 正文段落")
        );

        let mobi_file = root.join("sample.mobi");
        std::fs::write(&mobi_file, mobi_bytes()).unwrap();
        let PrepareImportReply::Ready(mobi_prev) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(mobi_file.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected mobi preview");
        };
        assert_eq!(mobi_prev.format, "mobi");
        let mobi_done = reader
            .commit_local_import(mobi_prev.ticket, "MOBI 样书")
            .unwrap();
        assert!(
            reader
                .read_for_test(&mobi_done.book_id)
                .unwrap()
                .chapter_text
                .contains("MOBI body")
        );

        let raw: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(
            raw["reading_stats"]["2026-11-30"]["100"]["totals"]["reading_ms"],
            json!(3000)
        );
        assert_eq!(raw["future_extension"], json!({"days": 3}));
    }

    #[test]
    fn groups_removal_source_name_and_backup_restore_preserve_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&json!({
                "reading_stats": {"2026-11-30": {"100": {"title": "渡江录", "totals": {"reading_ms": 88000, "listening_ms": 0}}}},
                "future_extension": {"minutes": 88},
                "read_chapters": {"100": ["10"]},
                "settings": {"font_size": 22.0, "ai": {"model": "qwen"}},
                "groups": ["悬疑"],
                "books": [
                    {
                        "book": {"book_id": "100", "book_name": "渡江录", "author": "林舟"},
                        "origin": {"kind": "hongguo"},
                        "pinned": true,
                        "group": "悬疑",
                        "position": null,
                        "bookmarks": []
                    },
                    {
                        "book": {"book_id": "200", "book_name": "夜航船", "author": "张岱"},
                        "origin": {"kind": "hongguo"},
                        "pinned": false,
                        "group": "已失效分组",
                        "position": {"item_id": "1", "chapter_title": "序", "scroll": 0.0, "text_anchor": null},
                        "bookmarks": []
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        let reader = PreviewLibrary::open(Some(root), &[]).unwrap();

        let initial = reader.shelf().unwrap();
        assert_eq!(initial.groups, vec!["悬疑"]);
        assert_eq!(initial.books[0].group.as_deref(), Some("悬疑"));
        assert_eq!(
            initial.books[1].group, None,
            "dangling group must not surface"
        );

        // Group validation, create, rename, delete
        assert!(reader.shelf_create_group("所有分组").is_err());
        assert!(reader.shelf_create_group("未分组").is_err());
        assert!(reader.shelf_create_group("悬疑").is_err());
        assert!(reader.shelf_create_group("含\n控制符").is_err());
        // Creating a group with the same name as a previously dangling book.group ("已失效分组")
        // must NOT silently sweep that book out of 未分组.
        assert_eq!(
            reader.shelf_create_group("已失效分组").unwrap(),
            vec!["悬疑", "已失效分组"]
        );
        assert_eq!(
            reader.shelf().unwrap().books[1].group,
            None,
            "creating group must strip prior dangling book.group rather than resurrecting it"
        );
        reader.shelf_delete_group("已失效分组").unwrap();

        assert_eq!(
            reader.shelf_create_group(" 历史 ").unwrap(),
            vec!["悬疑", "历史"]
        );
        assert_eq!(
            reader.shelf_rename_group("悬疑", "推理").unwrap(),
            vec!["推理", "历史"]
        );
        assert_eq!(
            reader.shelf().unwrap().books[0].group.as_deref(),
            Some("推理")
        );
        reader.shelf_move_book_group("200", Some("历史")).unwrap();
        assert_eq!(
            reader.shelf().unwrap().books[1].group.as_deref(),
            Some("历史")
        );
        assert_eq!(reader.shelf_delete_group("推理").unwrap(), vec!["历史"]);
        assert_eq!(reader.shelf().unwrap().books[0].group, None);

        // Source config URL & custom name
        let (src_url, src_handle) = serve_once(
            "application/json",
            "source.json",
            r#"{"version":1,"id":"hongguo","name":"  番茄精简源  ","adapter":"hongguo"}"#
                .as_bytes()
                .to_vec(),
        );
        assert_eq!(
            reader.prepare_source_config(&src_url).unwrap(),
            "番茄精简源"
        );
        src_handle.join().unwrap();
        assert!(reader.save_source_name("   ").is_err());
        assert_eq!(reader.save_source_name(" 我的书城 ").unwrap(), "我的书城");
        assert_eq!(reader.shelf().unwrap().hongguo_name, "我的书城");
        // Re-reading a source config when custom_hongguo_name is already set preserves custom name (legacy parity),
        // while control chars in manifest are rejected immediately.
        let (src_url2, src_handle2) = serve_once(
            "application/json",
            "source2.json",
            r#"{"version":1,"id":"hongguo","name":"其它默认名","adapter":"hongguo"}"#
                .as_bytes()
                .to_vec(),
        );
        assert_eq!(reader.prepare_source_config(&src_url2).unwrap(), "我的书城");
        src_handle2.join().unwrap();
        let (bad_src_url, bad_src_handle) = serve_once(
            "application/json",
            "bad-source.json",
            r#"{"version":1,"id":"hongguo","name":"非法\n名称","adapter":"hongguo"}"#
                .as_bytes()
                .to_vec(),
        );
        assert!(reader.prepare_source_config(&bad_src_url).is_err());
        bad_src_handle.join().unwrap();

        // Export backup before destructive removals
        let backup_path = root.join("exports/my-backup.json");
        reader
            .export_library_backup(&backup_path.to_string_lossy())
            .unwrap();

        // Clear unpinned removes 200, keeps 100; then remove 100
        reader.shelf_clear_unpinned().unwrap();
        assert_eq!(reader.shelf().unwrap().books.len(), 1);
        reader.shelf_remove_book("100").unwrap();
        assert!(reader.shelf().unwrap().books.is_empty());

        // Invalid backup leaves state unchanged; valid restore brings back books, custom name & unknown fields
        let bad_backup = root.join("bad.json");
        std::fs::write(&bad_backup, b"{broken").unwrap();
        assert!(
            reader
                .restore_library_backup(&bad_backup.to_string_lossy())
                .is_err()
        );
        assert!(reader.shelf().unwrap().books.is_empty());

        reader
            .restore_library_backup(&backup_path.to_string_lossy())
            .unwrap();
        let restored = reader.shelf().unwrap();
        assert_eq!(restored.books.len(), 2);
        assert_eq!(restored.hongguo_name, "我的书城");
        let raw: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(
            raw["reading_stats"]["2026-11-30"]["100"]["totals"]["reading_ms"],
            json!(88000)
        );
        assert_eq!(raw["future_extension"], json!({"minutes": 88}));
        assert_eq!(raw["read_chapters"], json!({"100": ["10"]}));
        assert_eq!(raw["settings"]["ai"], json!({"model": "qwen"}));
    }

    #[test]
    fn backup_guards_normalization_symlink_paths_and_concurrent_online_epoch() {
        use hongguo_reader_demo::{
            library::Library,
            model::{Book, ChapterItem},
            worker::{WorkerCommand, WorkerEvent, WorkerHandle, WorkerRequest, WorkerResult},
        };
        use std::sync::mpsc;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // Empty initial library.json missing books/settings: export_backup must still produce a valid v1 backup
        // accepted by legacy Library::import_backup, and must work through a symlinked parent dir (like macOS /tmp).
        let reader = PreviewLibrary::open(Some(root), &[]).unwrap();
        let real_export_dir = root.join("real-exports");
        std::fs::create_dir_all(&real_export_dir).unwrap();
        let symlink_parent = root.join("linked-exports");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real_export_dir, &symlink_parent).unwrap();
        #[cfg(not(unix))]
        std::fs::create_dir_all(&symlink_parent).unwrap();

        let empty_export = symlink_parent.join("empty-v1.json");
        reader
            .export_library_backup(&empty_export.to_string_lossy())
            .expect("export under symlinked parent dir must succeed");
        let mut legacy_check = Library::open(root.join("legacy-check.json")).unwrap();
        legacy_check
            .import_backup(&empty_export)
            .expect("exported v1 backup must be accepted by legacy Library::import_backup");

        // Exporting over live library.json, .qidu-preview.lock, or preview-backups/* must be rejected!
        for forbidden in [
            root.join("library.json"),
            root.join(".qidu-preview.lock"),
            root.join("preview-backups/library-1.json"),
            root.join("local-books/evil.json"),
        ] {
            assert!(
                reader
                    .export_library_backup(&forbidden.to_string_lossy())
                    .is_err(),
                "must reject exporting over {}",
                forbidden.display()
            );
        }

        // Reject empty v1 wrapper {"format":"qidu-library","version":1,"library":{}} and invalid groups/book.group types
        for (idx, bad_payload) in [
            json!({"format": "qidu-library", "version": 1, "library": {}}),
            json!({"format": "qidu-library", "version": 1, "library": {"books": [], "settings": {}, "groups": 123}}),
            json!({"format": "qidu-library", "version": 1, "library": {"books": [], "settings": {}, "groups": ["所有分组"]}}),
            json!({"format": "qidu-library", "version": 1, "library": {"books": [{"book":{"book_id":"100","book_name":"x","author":"y"},"pinned":true,"group":42}], "settings": {}}}),
        ]
        .into_iter()
        .enumerate()
        {
            let bad_file = root.join(format!("bad-{idx}.json"));
            std::fs::write(&bad_file, serde_json::to_vec(&bad_payload).unwrap()).unwrap();
            assert!(
                reader
                    .restore_library_backup(&bad_file.to_string_lossy())
                    .is_err(),
                "must reject malformed backup case {idx}"
            );
        }

        // Bare legacy library.json restore + normalization (clamps settings, normalizes shelf_sort > 2 -> 0,
        // clamps anchor, truncates > 200 bookmarks, strips dangling book.group).
        let marks: Vec<Value> = (0..205)
            .map(|i| {
                json!({
                    "item_id": format!("{i}"),
                    "chapter_title": "章",
                    "scroll": -5.0,
                    "text_anchor": [0, 1.8]
                })
            })
            .collect();
        let bare_backup = root.join("bare-legacy.json");
        std::fs::write(
            &bare_backup,
            serde_json::to_vec(&json!({
                "books": [{
                    "book": {"book_id": "100", "book_name": "旧版裸备份", "author": "甲"},
                    "origin": {"kind": "hongguo"},
                    "pinned": true,
                    "group": "不存在的组",
                    "position": {"item_id": "1", "chapter_title": "一", "scroll": -10.0, "text_anchor": [0, 2.5]},
                    "bookmarks": marks
                }],
                "groups": ["有效组"],
                "settings": {"font_size": 99.0, "shelf_sort": 99}
            }))
            .unwrap(),
        )
        .unwrap();
        reader
            .restore_library_backup(&bare_backup.to_string_lossy())
            .unwrap();
        let shelf = reader.shelf().unwrap();
        assert_eq!(shelf.settings.font_size, 28.0);
        assert_eq!(shelf.settings.shelf_sort, 0);
        assert_eq!(shelf.books[0].group, None);
        assert_eq!(shelf.books[0].position.as_ref().unwrap().scroll, 0.0);
        assert_eq!(
            shelf.books[0].position.as_ref().unwrap().text_anchor,
            Some((0, 1.0))
        );
        let raw_after: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(
            raw_after["books"][0]["bookmarks"].as_array().unwrap().len(),
            200
        );
        assert!(raw_after["books"][0].get("group").is_none());

        // Concurrent slow online_book fetch must NOT resurrect a removed book if shelf_remove_book runs mid-flight.
        let (cmd_tx, cmd_rx) = mpsc::sync_channel::<WorkerRequest>(4);
        let (res_tx, res_rx) = mpsc::sync_channel::<WorkerResult>(4);
        reader.inject_online_worker_for_test(WorkerHandle::from_channels(cmd_tx, res_rx));
        let reader = Arc::new(reader);
        let reader_bg = Arc::clone(&reader);
        let bg = std::thread::spawn(move || reader_bg.online_book("300"));
        let req = cmd_rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        assert!(matches!(req.command, WorkerCommand::LoadBook { ref book_id } if book_id == "300"));

        // While online_book("300") is blocked in worker, user removes book "100" (bumping state_epoch).
        reader.shelf_remove_book("100").unwrap();

        // Now release worker response for "300": online_book must abort publication rather than mutating library.json!
        res_tx
            .send(WorkerResult {
                generation: req.generation,
                event: WorkerEvent::BookLoaded {
                    word_number: None,
                    book: Book {
                        book_id: "300".into(),
                        title: "迟到书籍".into(),
                        author: "乙".into(),
                    },
                    chapters: vec![ChapterItem {
                        item_id: "1".into(),
                        title: "第一章".into(),
                        chapter_index: 0,
                    }],
                },
            })
            .unwrap();
        assert!(bg.join().unwrap().is_err());
        assert!(
            reader.shelf().unwrap().books.is_empty(),
            "stale in-flight online_book must not resurrect or insert books after removal/restore"
        );
    }

    #[test]
    fn commit_local_import_persists_word_number_and_backfills_invalid_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let reader = PreviewLibrary::open(Some(root), &[]).unwrap();

        let txt_path = root.join("words.txt");
        std::fs::write(&txt_path, "第一章 晨雾\n\n甲 😀 AB\u{3000}乙\n").unwrap();
        let PrepareImportReply::Ready(txt_prev) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(txt_path.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected txt preview");
        };
        let txt_done = reader
            .commit_local_import(txt_prev.ticket, "字数样书")
            .unwrap();

        let epub_path = root.join("words.epub");
        std::fs::write(&epub_path, epub_bytes()).unwrap();
        let PrepareImportReply::Ready(epub_prev) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(epub_path.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected epub preview");
        };
        let epub_done = reader
            .commit_local_import(epub_prev.ticket, &epub_prev.title)
            .unwrap();

        let raw: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(raw["books"][0]["word_number"], json!("5"));
        assert_eq!(raw["books"][1]["word_number"], json!("11"));

        let shelf = reader.shelf().unwrap();
        assert_eq!(
            shelf.books.iter().find(|b| b.id == txt_done.book_id).unwrap().words.as_deref(),
            Some("5")
        );
        assert_eq!(
            shelf.books.iter().find(|b| b.id == epub_done.book_id).unwrap().words.as_deref(),
            Some("11")
        );

        // Remove word_number and set group/position/unpinned, then re-import duplicate:
        // must backfill word_number while preserving group, position, and title.
        reader.shelf_create_group("精读").unwrap();
        reader
            .shelf_move_book_group(&txt_done.book_id, Some("精读"))
            .unwrap();
        reader.shelf_pin_book(&txt_done.book_id, false).unwrap();
        reader
            .save_local_position_for_test(
                &txt_done.book_id,
                ReadingPosition {
                    item_id: "local-chapter:0".into(),
                    chapter_title: "第一章 晨雾".into(),
                    scroll: 8.0,
                    text_anchor: Some((0, 0.5)),
                },
            )
            .unwrap();
        let mut raw_missing: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        raw_missing["books"][0]
            .as_object_mut()
            .unwrap()
            .remove("word_number");
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&raw_missing).unwrap(),
        )
        .unwrap();

        let PrepareImportReply::Ready(dup1) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(txt_path.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected dup1 preview");
        };
        let merged1 = reader.commit_local_import(dup1.ticket, "另一个名字").unwrap();
        assert_eq!(merged1.title, "字数样书");
        let raw_after_dup1: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(raw_after_dup1["books"][0]["word_number"], json!("5"));
        let shelf_entry = reader
            .shelf()
            .unwrap()
            .books
            .into_iter()
            .find(|b| b.id == txt_done.book_id)
            .unwrap();
        assert!(shelf_entry.pinned);
        assert_eq!(shelf_entry.group.as_deref(), Some("精读"));
        assert!(shelf_entry.position.is_some());
        assert_eq!(shelf_entry.words.as_deref(), Some("5"));

        // Invalid non-numeric word_number is also repaired on duplicate re-import,
        // whereas an already-valid word_number is preserved.
        let mut raw_invalid: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        raw_invalid["books"][0]["word_number"] = json!("not-digits");
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&raw_invalid).unwrap(),
        )
        .unwrap();
        let PrepareImportReply::Ready(dup2) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(txt_path.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected dup2 preview");
        };
        reader.commit_local_import(dup2.ticket, "字数样书").unwrap();
        let raw_after_dup2: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(raw_after_dup2["books"][0]["word_number"], json!("5"));

        let mut raw_custom_words = raw_after_dup2;
        raw_custom_words["books"][0]["word_number"] = json!("777");
        std::fs::write(
            root.join("library.json"),
            serde_json::to_vec(&raw_custom_words).unwrap(),
        )
        .unwrap();
        let PrepareImportReply::Ready(dup3) = reader
            .prepare_local_import(PrepareImportRequest {
                pick_file: false,
                path: Some(txt_path.to_string_lossy().into_owned()),
                url: None,
            })
            .unwrap()
        else {
            panic!("expected dup3 preview");
        };
        reader.commit_local_import(dup3.ticket, "字数样书").unwrap();
        let raw_after_dup3: Value =
            serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap();
        assert_eq!(raw_after_dup3["books"][0]["word_number"], json!("777"));
    }
}

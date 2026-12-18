use crate::local_reader::{ChapterEntry, PreviewLibrary, ReaderChapter};
use hongguo_reader_demo::{
    bookstore::ListingBook,
    library::{BookOrigin, ReadingPosition, valid_word_number},
    model::{Book, ChapterItem},
    worker::{WorkerCommand, WorkerEvent, WorkerHandle, WorkerRequest},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::RecvTimeoutError,
    },
    time::{Duration, Instant},
};

#[path = "online_discovery.rs"]
pub mod discovery;
#[path = "online_rankings.rs"]
pub mod rankings;
#[path = "online_updates.rs"]
pub mod updates;

const WORKER_TIMEOUT: Duration = Duration::from_secs(35);
const MAX_CACHED_CHAPTERS: usize = 64;

#[derive(Default)]
pub struct OnlineSession {
    // Covers fetch admission through disk/memory publication, not position saves.
    pub(super) catalog_transaction: Mutex<()>,
    pub(super) state_epoch: AtomicU64,
    worker: Mutex<Option<OnlineWorker>>,
    memory: Mutex<OnlineMemory>,
}

struct OnlineWorker {
    worker: WorkerHandle,
    generation: u64,
    active_book_id: Option<String>,
    word_number: Option<String>,
}

#[derive(Default)]
struct OnlineMemory {
    listings: HashMap<String, ListingBook>,
    books: HashMap<String, (Book, Vec<ChapterItem>)>,
    chapters: VecDeque<(String, String, String)>,
}

#[derive(Clone, Serialize)]
pub struct OnlineCard {
    pub cover_url: String,
    pub id: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub status: String,
    pub rating: String,
    pub category: String,
    pub words: String,
    pub reads: String,
}

#[derive(Serialize)]
pub struct OnlineSearchResponse {
    pub query: String,
    pub books: Vec<OnlineCard>,
    pub next_offset: usize,
    pub search_id: String,
    pub has_more: bool,
}

#[derive(Serialize)]
pub struct OnlineBookView {
    pub id: String,
    pub title: String,
    pub author: String,
    pub pinned: bool,
    pub position: Option<ReadingPosition>,
    pub catalog: Vec<ChapterEntry>,
    pub card: Option<OnlineCard>,
    pub words: Option<String>,
}

impl PreviewLibrary {
    pub(super) fn online_book_for_download(
        &self,
        id: &str,
        require_loaded_chapter: Option<&str>,
        remember_in_library: bool,
    ) -> Result<(Book, Vec<ChapterItem>, Option<String>), String> {
        self.online_book_for_download_with(
            id,
            require_loaded_chapter,
            remember_in_library,
            |_, _, _| Ok(()),
        )
    }

    pub(super) fn online_book_for_download_with(
        &self,
        id: &str,
        require_loaded_chapter: Option<&str>,
        remember_in_library: bool,
        before_commit: impl FnOnce(&Book, &[ChapterItem], Option<&str>) -> Result<(), String>,
    ) -> Result<(Book, Vec<ChapterItem>, Option<String>), String> {
        let _catalog_transaction = self
            .online
            .catalog_transaction
            .lock()
            .map_err(|_| "无法访问目录事务")?;
        if !positive_id(id) {
            return Err("无效的书籍编号".into());
        }
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let epoch_before = self.online.state_epoch.load(Ordering::Acquire);
        let cached_in_mem = {
            let mem = self
                .online
                .memory
                .lock()
                .map_err(|_| "无法访问在线阅读会话")?;
            mem.books
                .get(id)
                .map(|(b, c)| (b.clone(), c.clone(), mem.listings.get(id).cloned()))
        };
        let (book, chapters, listing) = match cached_in_mem {
            Some(found) => found,
            None => {
                let exists_in_shelf = self.library()?.books.iter().any(|saved| {
                    saved.book.book_id == id && matches!(saved.origin, BookOrigin::Hongguo)
                });
                if !exists_in_shelf {
                    return Err("书库中没有找到这本书，请重新打开后再试".into());
                }
                let (book, chapters) =
                    self.with_online_worker_lock(|worker| worker.load_book(id))?;
                if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
                    return Err("书库状态已变更，请重试".into());
                }
                let listing = {
                    let mut mem = self
                        .online
                        .memory
                        .lock()
                        .map_err(|_| "无法访问在线阅读会话")?;
                    mem.books
                        .insert(book.book_id.clone(), (book.clone(), chapters.clone()));
                    mem.listings.get(id).cloned()
                };
                (book, chapters, listing)
            }
        };
        let chapter_text = match require_loaded_chapter {
            Some(chapter_id) => {
                if !chapters.iter().any(|item| item.item_id == chapter_id) {
                    return Err("找不到当前章节".into());
                }
                let text = self.online_loaded_chapter_text(id, chapter_id)?;
                if text.trim().is_empty() {
                    return Err("本章没有可离线保存的正文".into());
                }
                Some(text)
            }
            None => None,
        };
        if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
            return Err("书库状态已变更，请重试".into());
        }
        before_commit(&book, &chapters, chapter_text.as_deref())?;
        if remember_in_library {
            if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
                return Err("书库状态已变更，请重试".into());
            }
            let ids: Vec<String> = chapters.iter().map(|item| item.item_id.clone()).collect();
            store.update(|raw| {
                if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
                    return Err("书库状态已变更，请重试".into());
                }
                upsert_online_book(raw, &book, listing.as_ref(), Some(&ids), None)?;
                Ok(())
            })?;
        }
        Ok((book, chapters, chapter_text))
    }

    pub(super) fn online_downloads_sender(
        &self,
    ) -> Result<std::sync::mpsc::SyncSender<hongguo_reader_demo::worker::DownloadChapter>, String>
    {
        self.with_online_worker_lock(|worker| {
            worker
                .worker
                .downloads_sender()
                .ok_or_else(|| "正文服务不可用".into())
        })
    }

    pub(crate) fn online_find_catalog(&self, id: &str) -> Result<Vec<ChapterItem>, String> {
        self.online
            .memory
            .lock()
            .map_err(|e| e.to_string())?
            .books
            .get(id)
            .map(|(_, catalog)| catalog.clone())
            .ok_or_else(|| "请先打开这本红果书籍的目录".into())
    }

    pub(super) fn online_book_title(&self, book_id: &str) -> Option<String> {
        if let Ok(memory) = self.online.memory.lock()
            && let Some((book, _)) = memory.books.get(book_id)
            && !book.title.trim().is_empty()
        {
            return Some(book.title.clone());
        }
        self.library().ok().and_then(|lib| {
            lib.books
                .into_iter()
                .find(|saved| saved.book.book_id == book_id)
                .map(|saved| saved.book.title)
                .filter(|title| !title.trim().is_empty())
        })
    }

    pub(super) fn online_loaded_chapter_text(
        &self,
        book_id: &str,
        item_id: &str,
    ) -> Result<String, String> {
        if !positive_id(book_id) || !positive_id(item_id) {
            return Err("无效的章节编号".into());
        }
        if let Some(text) = self
            .online
            .memory
            .lock()
            .map_err(|_| "无法访问在线阅读会话")?
            .chapter_text(book_id, item_id)
            .map(str::to_owned)
        {
            return Ok(text);
        }
        if let Some(root) = &self.root {
            let path = root.join("reader-cache.sqlite");
            if path.try_exists().unwrap_or(false)
                && let Ok(db) = rusqlite::Connection::open_with_flags(
                    &path,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
            {
                let _ = db.busy_timeout(Duration::from_secs(5));
                let payload: Option<Vec<u8>> = db
                    .query_row(
                        "SELECT COALESCE((SELECT payload FROM offline_v1 WHERE book=?1 AND item=?2), (SELECT payload FROM reading_v1 WHERE book=?1 AND item=?2))",
                        (book_id, item_id),
                        |row| row.get(0),
                    )
                    .ok()
                    .flatten();
                if let Some(bytes) = payload
                    && let Ok(text) = String::from_utf8(bytes)
                {
                    return Ok(text);
                }
            }
        }
        Err("章节尚未加载，请重新打开本章后再试".into())
    }

    pub(super) fn reset_online_book_memory(&self, id: &str) {
        self.stop_read_aloud_for_book(id);
        self.cancel_download_for_book(id);
        self.online.state_epoch.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut memory) = self.online.memory.lock() {
            memory.books.remove(id);
            memory.chapters.retain(|(book_id, _, _)| book_id != id);
        }
        if let Ok(mut guard) = self.online.worker.try_lock()
            && let Some(worker) = guard.as_mut()
            && worker.active_book_id.as_deref() == Some(id)
        {
            worker.active_book_id = None;
        }
    }

    pub(super) fn reset_all_online_state(&self) {
        self.online.state_epoch.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut memory) = self.online.memory.lock() {
            memory.books.clear();
            memory.chapters.clear();
        }
        if let Ok(mut guard) = self.online.worker.try_lock()
            && let Some(worker) = guard.as_mut()
        {
            worker.active_book_id = None;
            worker.generation = worker.generation.saturating_add(1);
            worker.worker.invalidate(worker.generation);
        }
    }
}

impl OnlineWorker {
    fn start(root: &std::path::Path) -> Self {
        Self::from_worker(WorkerHandle::start_in_directory(root.to_owned()))
    }

    fn from_worker(worker: WorkerHandle) -> Self {
        Self {
            worker,
            generation: 0,
            active_book_id: None,
            word_number: None,
        }
    }

    fn request(&mut self, command: WorkerCommand) -> Result<WorkerEvent, String> {
        self.request_with_timeout(command, WORKER_TIMEOUT)
    }

    fn request_with_timeout(
        &mut self,
        command: WorkerCommand,
        timeout: Duration,
    ) -> Result<WorkerEvent, String> {
        self.request_stream(command, timeout, &|_| Ok(()))
    }

    fn request_stream(
        &mut self,
        command: WorkerCommand,
        timeout: Duration,
        progress: &dyn Fn(WorkerEvent) -> Result<(), String>,
    ) -> Result<WorkerEvent, String> {
        let aggregate = matches!(&command,WorkerCommand::Browse {query} if query.category_id==0);
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        while self.worker.try_recv().is_ok() {}
        self.worker
            .enqueue(WorkerRequest {
                generation,
                command,
                retry_target: None,
            })
            .map_err(|error| error.to_string())?;
        let mut deadline = Instant::now() + timeout;
        let absolute_deadline = Instant::now()
            + timeout
                * if aggregate {
                    hongguo_reader_demo::bookstore::CATEGORIES.len() as u32 + 1
                } else {
                    1
                };
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or_else(|| {
                    self.worker.invalidate(generation.saturating_add(1));
                    "在线请求超时，请重试".to_string()
                })?;
            let result = self
                .worker
                .recv_timeout(remaining)
                .map_err(|error| match error {
                    RecvTimeoutError::Timeout => {
                        self.worker.invalidate(generation.saturating_add(1));
                        "在线请求超时，请重试".to_string()
                    }
                    RecvTimeoutError::Disconnected => "在线阅读后台不可用".to_string(),
                })?;
            if result.generation != generation {
                continue;
            }
            match result.event {
                WorkerEvent::Progress { .. } => continue,
                event @ WorkerEvent::BrowsePartial { .. } => {
                    if let Err(error) = progress(event) {
                        self.generation = generation.saturating_add(1);
                        self.worker.invalidate(self.generation);
                        // An emitter can already be blocked in send after its
                        // generation check. Emptying the bounded queue releases
                        // it; subsequent old-generation emissions are suppressed.
                        while self.worker.try_recv().is_ok() {}
                        return Err(error);
                    }
                    if aggregate {
                        deadline = (Instant::now() + timeout).min(absolute_deadline);
                    }
                    continue;
                }
                WorkerEvent::Failed { stage, message } => {
                    return Err(format!("{}: {message}", stage.label()));
                }
                event => return Ok(event),
            }
        }
    }

    fn load_book(&mut self, book_id: &str) -> Result<(Book, Vec<ChapterItem>), String> {
        self.active_book_id = None;
        self.word_number = None;
        match self.request(WorkerCommand::LoadBook {
            book_id: book_id.into(),
        })? {
            WorkerEvent::BookLoaded { book, chapters, word_number } => {
                validate_catalog(book_id, &book, &chapters)?;
                self.active_book_id = Some(book.book_id.clone());
                self.word_number = word_number;
                Ok((book, chapters))
            }
            _ => Err("在线书籍响应异常".into()),
        }
    }
}

fn validate_catalog(id: &str, book: &Book, chapters: &[ChapterItem]) -> Result<(), String> {
    let mut seen = HashSet::new();
    if book.book_id != id
        || book.title.trim().is_empty()
        || book.author.trim().is_empty()
        || chapters.iter().any(|item| {
            item.title.trim().is_empty()
                || !positive_id(&item.item_id)
                || !seen.insert(item.item_id.as_str())
        })
    {
        return Err("目录响应异常".into());
    }
    Ok(())
}

impl OnlineMemory {
    fn remember_chapter(&mut self, book_id: String, item_id: String, text: String) {
        self.chapters.retain(|(loaded_book, loaded_item, _)| {
            !(loaded_book == &book_id && loaded_item == &item_id)
        });
        if self.chapters.len() >= MAX_CACHED_CHAPTERS {
            self.chapters.pop_front();
        }
        self.chapters.push_back((book_id, item_id, text));
    }

    fn chapter_text(&self, book_id: &str, item_id: &str) -> Option<&str> {
        self.chapters
            .iter()
            .find(|(loaded_book, loaded_item, _)| loaded_book == book_id && loaded_item == item_id)
            .map(|(_, _, text)| text.as_str())
    }
}

fn positive_id(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && value.parse::<u64>().is_ok_and(|id| id > 0)
}

impl PreviewLibrary {
    pub(super) fn known_cover_url(&self, id: &str) -> Result<Option<String>, String> {
        Ok(self
            .online
            .memory
            .lock()
            .map_err(|_| "无法访问封面信息")?
            .listings
            .get(id)
            .map(|listing| listing.thumb_url.clone()))
    }
}

fn card(listing: &ListingBook) -> OnlineCard {
    OnlineCard {
        cover_url: listing.thumb_url.clone(),
        id: listing.book.book_id.clone(),
        title: listing.book.title.clone(),
        author: listing.book.author.clone(),
        description: listing.description.clone(),
        status: listing.status_label().into(),
        rating: listing.rating_label(),
        category: listing.category.clone(),
        words: listing.word_number.clone(),
        reads: listing.read_count.clone(),
    }
}

fn ensure_array<'a>(object: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>, String> {
    if object[key].is_null() {
        object[key] = json!([]);
    }
    object[key]
        .as_array_mut()
        .ok_or_else(|| format!("无效的 {key}"))
}

fn merge_object(target: &mut Value, patch: Value, label: &str) -> Result<(), String> {
    if target.is_null() {
        *target = json!({});
    }
    target
        .as_object_mut()
        .ok_or_else(|| format!("无效的 {label}"))?
        .extend(
            patch
                .as_object()
                .ok_or_else(|| format!("无效的 {label}"))?
                .clone(),
        );
    Ok(())
}

fn upsert_online_book(
    raw: &mut Value,
    book: &Book,
    listing: Option<&ListingBook>,
    catalog_ids: Option<&[String]>,
    word_number: Option<&str>,
) -> Result<usize, String> {
    let book_value = serde_json::to_value(book).map_err(|error| error.to_string())?;
    let listing_value = listing
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| error.to_string())?;
    let books = ensure_array(raw, "books")?;
    let index = match books
        .iter()
        .position(|saved| saved["book"]["book_id"].as_str() == Some(&book.book_id))
    {
        Some(index) => {
            let kind = books[index]["origin"]["kind"].as_str().unwrap_or("hongguo");
            if kind != "hongguo" {
                return Err("书籍来源冲突".into());
            }
            merge_object(&mut books[index]["book"], book_value, "book")?;
            if let Some(mut listing_value) = listing_value {
                let new_valid = listing_value["word_number"].as_str().and_then(valid_word_number).is_some();
                if !new_valid && let Some(previous) = books[index]["listing"]["word_number"].as_str().and_then(valid_word_number) {
                    listing_value["word_number"] = json!(previous);
                }
                merge_object(&mut books[index]["listing"], listing_value, "listing")?;
            }
            index
        }
        None => {
            books.push(json!({
                "book": book_value,
                "origin": {"kind": "hongguo"},
                "listing": listing_value,
                "pinned": false,
                "position": null,
                "catalog_ids": null,
                "unread_updates": [],
                "bookmarks": []
            }));
            books.len() - 1
        }
    };
    if let Some(value) = word_number.and_then(valid_word_number) {
        books[index]["word_number"] = json!(value);
    }
    if let Some(ids) = catalog_ids {
        update_catalog(&mut books[index], ids)?;
    }
    Ok(index)
}

fn update_catalog(entry: &mut Value, ids: &[String]) -> Result<(), String> {
    let known: HashSet<&str> = ids.iter().map(String::as_str).collect();
    if let Some(previous) = entry["catalog_ids"].as_array().cloned() {
        let previous: HashSet<&str> = previous.iter().filter_map(Value::as_str).collect();
        let unread = ensure_array(entry, "unread_updates")?;
        for id in ids {
            if !previous.contains(id.as_str())
                && !unread.iter().any(|item| item.as_str() == Some(id))
            {
                unread.push(json!(id));
            }
        }
        unread.retain(|item| item.as_str().is_some_and(|id| known.contains(id)));
    } else if let Some(unread) = entry["unread_updates"].as_array_mut() {
        unread.retain(|item| item.as_str().is_some_and(|id| known.contains(id)));
    }
    entry["catalog_ids"] = json!(ids);
    Ok(())
}

impl PreviewLibrary {
    #[cfg(test)]
    pub(super) fn inject_online_worker_for_test(&self, worker: WorkerHandle) {
        *self.online.worker.lock().unwrap() = Some(OnlineWorker::from_worker(worker));
    }

    #[cfg(test)]
    pub(super) fn drop_online_worker_for_test(&self) {
        let _ = self.online.worker.lock().unwrap().take();
    }

    #[cfg(test)]
    pub(super) fn seed_online_book_for_test(
        &self,
        book: Book,
        catalog: Vec<ChapterItem>,
        chapters: &[(&str, &str)],
    ) {
        let mut mem = self.online.memory.lock().unwrap();
        let book_id = book.book_id.clone();
        mem.books.insert(book_id.clone(), (book, catalog));
        for &(item_id, text) in chapters {
            mem.remember_chapter(book_id.clone(), item_id.to_owned(), text.to_owned());
        }
    }

    #[cfg(test)]
    pub(super) fn clear_online_memory_chapters_for_test(&self) {
        self.online.memory.lock().unwrap().chapters.clear();
    }

    #[cfg(test)]
    pub(super) fn clear_online_memory_books_for_test(&self) {
        self.online.memory.lock().unwrap().books.clear();
    }

    #[cfg(test)]
    fn with_online_worker(root: &std::path::Path, worker: WorkerHandle) -> Result<Self, String> {
        let library = Self::open(Some(root), &[])?;
        *library.online.worker.lock().unwrap() = Some(OnlineWorker::from_worker(worker));
        Ok(library)
    }

    fn with_online_worker_lock<T>(
        &self,
        action: impl FnOnce(&mut OnlineWorker) -> Result<T, String>,
    ) -> Result<T, String> {
        let root = self.root.as_ref().ok_or("尚未连接预览书库")?;
        if self.store.is_none() {
            return Err("尚未连接预览书库".into());
        }
        let mut guard = self
            .online
            .worker
            .lock()
            .map_err(|_| "无法访问在线阅读会话")?;
        let worker = guard.get_or_insert_with(|| OnlineWorker::start(root));
        action(worker)
    }

    pub fn online_search(
        &self,
        query: &str,
        offset: usize,
        search_id: &str,
    ) -> Result<OnlineSearchResponse, String> {
        let query = query.trim().to_owned();
        if query.is_empty() || query.chars().count() > 100 {
            return Err("请输入 1–100 字的书名或作者。".into());
        }
        if offset >= 1000 {
            return Err("已到达搜索分页上限".into());
        }
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let epoch_before = self.online.state_epoch.load(Ordering::Acquire);
        let command = if offset == 0 {
            WorkerCommand::Search {
                query: query.clone(),
            }
        } else {
            WorkerCommand::SearchMore {
                query: query.clone(),
                offset,
                search_id: search_id.into(),
            }
        };
        let event = self.with_online_worker_lock(|worker| worker.request(command))?;
        match event {
            WorkerEvent::SearchLoaded {
                query: returned_query,
                page,
            } => {
                if offset == 0 && self.online.state_epoch.load(Ordering::Acquire) == epoch_before {
                    store.update(|raw| {
                        if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
                            return Ok(());
                        }
                        let history = ensure_array(raw, "search_history")?;
                        history.retain(|item| item.as_str() != Some(query.as_str()));
                        history.insert(0, json!(query));
                        history.truncate(20);
                        Ok(())
                    })?;
                }
                let more = page.has_more();
                let next_offset = offset.saturating_add(page.raw_count);
                let search_id = page.search_id;
                let mut seen = HashSet::new();
                let mut books = Vec::new();
                let mut memory = self
                    .online
                    .memory
                    .lock()
                    .map_err(|_| "无法访问在线阅读会话")?;
                for item in page.books {
                    if seen.insert(item.book.book_id.clone()) {
                        books.push(card(&item));
                        memory.listings.insert(item.book.book_id.clone(), item);
                    }
                }
                let has_more = more && !books.is_empty() && next_offset < 1000;
                Ok(OnlineSearchResponse {
                    query: returned_query,
                    books,
                    next_offset,
                    search_id,
                    has_more,
                })
            }
            _ => Err("搜索响应异常".into()),
        }
    }

    pub fn online_book(&self, book_id: &str) -> Result<OnlineBookView, String> {
        let _catalog_transaction = self
            .online
            .catalog_transaction
            .lock()
            .map_err(|_| "无法访问目录事务")?;
        if !positive_id(book_id) {
            return Err("无效的书籍编号".into());
        }
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let epoch_before = self.online.state_epoch.load(Ordering::Acquire);
        let (book, chapters, word_number) = self.with_online_worker_lock(|worker| {
            let (book, chapters) = worker.load_book(book_id)?;
            Ok((book, chapters, worker.word_number.clone()))
        })?;
        if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
            return Err("书库状态已变更，请重试".into());
        }
        let fresh_listing = {
            let mut memory = self
                .online
                .memory
                .lock()
                .map_err(|_| "无法访问在线阅读会话")?;
            memory
                .books
                .insert(book.book_id.clone(), (book.clone(), chapters.clone()));
            memory.listings.get(book_id).cloned()
        };
        let ids: Vec<String> = chapters.iter().map(|item| item.item_id.clone()).collect();
        store.update(|raw| {
            if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
                return Err("书库状态已变更，请重试".into());
            }
            upsert_online_book(raw, &book, fresh_listing.as_ref(), Some(&ids), word_number.as_deref())?;
            Ok(())
        })?;
        let saved = self
            .library()?
            .books
            .into_iter()
            .find(|saved| {
                saved.book.book_id == book_id && matches!(saved.origin, BookOrigin::Hongguo)
            })
            .ok_or("书库中没有找到这本在线书籍")?;
        let card = fresh_listing.as_ref().or(saved.listing.as_ref()).map(card);
        let words = saved.word_number.as_deref().and_then(valid_word_number)
            .or_else(|| fresh_listing.as_ref().and_then(|entry| valid_word_number(&entry.word_number)))
            .or_else(|| saved.listing.as_ref().and_then(|entry| valid_word_number(&entry.word_number)))
            .map(str::to_owned);
        Ok(OnlineBookView {
            id: book.book_id,
            title: book.title,
            author: book.author,
            pinned: saved.pinned,
            position: saved.position,
            catalog: chapters
                .into_iter()
                .map(|chapter| ChapterEntry {
                    id: chapter.item_id,
                    title: chapter.title,
                })
                .collect(),
            card,
            words,
        })
    }

    pub fn online_chapter(
        &self,
        book_id: &str,
        chapter_id: Option<&str>,
    ) -> Result<ReaderChapter, String> {
        let _catalog_transaction = self
            .online
            .catalog_transaction
            .lock()
            .map_err(|_| "无法访问目录事务")?;
        if !positive_id(book_id) {
            return Err("无效的书籍编号".into());
        }
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let epoch_before = self.online.state_epoch.load(Ordering::Acquire);
        let cached_book = self
            .online
            .memory
            .lock()
            .map_err(|_| "无法访问在线阅读会话")?
            .books
            .get(book_id)
            .cloned();
        let (book, chapters, target_id, plaintext) = self.with_online_worker_lock(|worker| {
            let (book, chapters) = match cached_book {
                Some(entry) if worker.active_book_id.as_deref() == Some(book_id) => entry,
                _ => worker.load_book(book_id)?,
            };
            let library = self.library()?;
            let saved = library.books.into_iter().find(|saved| {
                saved.book.book_id == book_id && matches!(saved.origin, BookOrigin::Hongguo)
            });
            let saved_id = saved
                .as_ref()
                .and_then(|saved| saved.position.as_ref())
                .map(|position| position.item_id.as_str());
            let target_index = match chapter_id {
                Some(id) => chapters
                    .iter()
                    .position(|chapter| chapter.item_id == id)
                    .ok_or("找不到可阅读的章节")?,
                None => saved_id
                    .and_then(|id| chapters.iter().position(|chapter| chapter.item_id == id))
                    .or_else(|| (!chapters.is_empty()).then_some(0))
                    .ok_or("找不到可阅读的章节")?,
            };
            let target_id = chapters[target_index].item_id.clone();
            let plaintext = match worker.request(WorkerCommand::LoadChapter {
                book_id: book_id.into(),
                item_id: target_id.clone(),
            })? {
                WorkerEvent::ChapterLoaded { chapter, plaintext }
                    if chapter.item_id == target_id =>
                {
                    plaintext
                }
                _ => return Err("章节响应异常".into()),
            };
            if library.settings.preload {
                if let Some(next) = chapters.get(target_index + 1) {
                    worker.worker.preload(
                        worker.generation,
                        book.book_id.clone(),
                        next.item_id.clone(),
                    );
                }
            }
            Ok((book, chapters, target_id, plaintext))
        })?;
        if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
            return Err("书库状态已变更，请重试".into());
        }

        let fresh_listing = {
            let mut memory = self
                .online
                .memory
                .lock()
                .map_err(|_| "无法访问在线阅读会话")?;
            memory
                .books
                .insert(book.book_id.clone(), (book.clone(), chapters.clone()));
            memory.remember_chapter(book.book_id.clone(), target_id.clone(), plaintext.clone());
            memory.listings.get(book_id).cloned()
        };
        let ids: Vec<String> = chapters.iter().map(|item| item.item_id.clone()).collect();
        store.update(|raw| {
            if self.online.state_epoch.load(Ordering::Acquire) != epoch_before {
                return Err("书库状态已变更，请重试".into());
            }
            upsert_online_book(raw, &book, fresh_listing.as_ref(), Some(&ids), None)?;
            Ok(())
        })?;
        let saved = self.library()?.books.into_iter().find(|saved| {
            saved.book.book_id == book_id && matches!(saved.origin, BookOrigin::Hongguo)
        });
        let position = saved
            .and_then(|saved| saved.position)
            .filter(|position| position.item_id == target_id);
        let is_read = self.library()?.chapter_is_read(book_id, &target_id);
        self.stop_read_aloud_if_not_chapter(&book.book_id, &target_id);
        Ok(ReaderChapter {
            book_id: book.book_id,
            book_title: book.title,
            chapter_id: target_id,
            chapter_text: plaintext,
            catalog: chapters
                .into_iter()
                .map(|entry| ChapterEntry {
                    id: entry.item_id,
                    title: entry.title,
                })
                .collect(),
            position,
            is_read,
            origin: "hongguo",
        })
    }

    pub fn online_pin(&self, book_id: &str, pinned: bool) -> Result<bool, String> {
        if !positive_id(book_id) {
            return Err("无效的书籍编号".into());
        }
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let (loaded, listing) = {
            let memory = self
                .online
                .memory
                .lock()
                .map_err(|_| "无法访问在线阅读会话")?;
            (
                memory.books.get(book_id).map(|(book, _)| book.clone()),
                memory.listings.get(book_id).cloned(),
            )
        };
        store.update(|raw| {
            let index = if let Some(existing) = ensure_array(raw, "books")?
                .iter()
                .position(|saved| saved["book"]["book_id"].as_str() == Some(book_id))
            {
                let kind = raw["books"][existing]["origin"]["kind"]
                    .as_str()
                    .unwrap_or("hongguo");
                if kind != "hongguo" {
                    return Err("书籍来源冲突".into());
                }
                existing
            } else if let Some(book) = loaded
                .as_ref()
                .or_else(|| listing.as_ref().map(|item| &item.book))
            {
                upsert_online_book(raw, book, listing.as_ref(), None, None)?
            } else {
                return Err("请先打开书籍详情后再收藏".into());
            };
            raw["books"][index]["pinned"] = json!(pinned);
            Ok(())
        })?;
        Ok(pinned)
    }

    fn online_position_snapshot(
        &self,
        book_id: &str,
        mut position: ReadingPosition,
    ) -> Result<(Book, Option<ListingBook>, ReadingPosition), String> {
        if !position.scroll.is_finite() || position.scroll < 0.0 {
            return Err("无效的滚动位置".into());
        }
        {
            let memory = self
                .online
                .memory
                .lock()
                .map_err(|_| "无法访问在线阅读会话")?;
            let (loaded_book, chapters) =
                memory.books.get(book_id).ok_or("尚未加载这本在线书籍")?;
            let text = memory
                .chapter_text(book_id, &position.item_id)
                .ok_or("章节尚未加载，无法校验阅读位置")?;
            if let Some((offset, fraction)) = position.text_anchor {
                if !text.is_char_boundary(offset)
                    || !fraction.is_finite()
                    || !(0.0..=1.0).contains(&fraction)
                {
                    return Err("无效的正文位置".into());
                }
            }
            position.chapter_title = chapters
                .iter()
                .find(|chapter| chapter.item_id == position.item_id)
                .ok_or("找不到章节")?
                .title
                .clone();
            Ok((
                loaded_book.clone(),
                memory.listings.get(book_id).cloned(),
                position,
            ))
        }
    }

    pub(super) fn validated_online_position(
        &self,
        book_id: &str,
        position: ReadingPosition,
    ) -> Result<ReadingPosition, String> {
        self.online_position_snapshot(book_id, position)
            .map(|(_, _, position)| position)
    }

    pub fn save_online_position(
        &self,
        book_id: &str,
        position: ReadingPosition,
    ) -> Result<(), String> {
        let store = self.store.as_ref().ok_or("尚未连接预览书库")?;
        let (book, listing, position) = self.online_position_snapshot(book_id, position)?;
        let patch = serde_json::to_value(&position).map_err(|error| error.to_string())?;
        store.update(|raw| {
            let index = upsert_online_book(raw, &book, listing.as_ref(), None, None)?;
            let books = ensure_array(raw, "books")?;
            let mut entry = books.remove(index);
            if entry["position"].is_null() {
                entry["position"] = json!({});
            }
            entry["position"]
                .as_object_mut()
                .ok_or("无效的阅读位置")?
                .extend(patch.as_object().unwrap().clone());
            if let Some(unread) = entry["unread_updates"].as_array_mut() {
                unread.retain(|item| item.as_str() != Some(&position.item_id));
            }
            books.insert(0, entry);
            Ok(())
        })
    }

    pub fn clear_online_cache(&self) -> Result<(), String> {
        let _catalog_transaction = self
            .online
            .catalog_transaction
            .lock()
            .map_err(|_| "无法访问目录事务")?;
        self.with_online_worker_lock(|worker| {
            worker.active_book_id = None;
            match worker.request(WorkerCommand::ClearCache)? {
                WorkerEvent::CacheCleared => Ok(()),
                _ => Err("清理阅读缓存响应异常".into()),
            }
        })
    }
}

#[tauri::command]
pub async fn clear_online_cache(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.clear_online_cache())
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn online_search(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    query: String,
    offset: Option<usize>,
    search_id: Option<String>,
) -> Result<OnlineSearchResponse, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.online_search(
            &query,
            offset.unwrap_or(0),
            search_id.as_deref().unwrap_or(""),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn online_book(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
) -> Result<OnlineBookView, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.online_book(&book_id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn online_chapter(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
    chapter_id: Option<String>,
) -> Result<ReaderChapter, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.online_chapter(&book_id, chapter_id.as_deref())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn online_pin(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
    pinned: bool,
) -> Result<bool, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.online_pin(&book_id, pinned))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn save_online_position(
    state: tauri::State<'_, Result<std::sync::Arc<PreviewLibrary>, String>>,
    book_id: String,
    position: ReadingPosition,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.save_online_position(&book_id, position))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{
        bookstore::ListingBook,
        model::{Book, ChapterItem},
        search::SearchPage,
        worker::{Stage, WorkerCommand, WorkerError, WorkerEvent, WorkerRequest, WorkerResult},
    };
    use serde_json::{Value, json};
    use std::{sync::mpsc, thread};

    #[test]
    fn online_word_count_preserves_valid_values_and_prefers_detail() {
        let book = Book { book_id: "100".into(), title: "书".into(), author: "作者".into() };
        let mut raw = json!({"books":[{"book":book,"listing":{"word_number":"120000"},"pinned":true,"future":"keep"}]});
        let mut listing: ListingBook = serde_json::from_value(json!({"book_id":"100","book_name":"书","author":"作者","word_number":"","genre_type":"0"})).unwrap();
        upsert_online_book(&mut raw, &book, Some(&listing), None, Some("invalid")).unwrap();
        assert_eq!(raw["books"][0]["listing"]["word_number"], "120000");
        assert_eq!(raw["books"][0]["future"], "keep");
        upsert_online_book(&mut raw, &book, Some(&listing), None, Some("320000")).unwrap();
        assert_eq!(raw["books"][0]["word_number"], "320000");
        listing.word_number = "".into();
        upsert_online_book(&mut raw, &book, Some(&listing), None, None).unwrap();
        assert_eq!(raw["books"][0]["word_number"], "320000");
    }

    #[test]
    fn detail_word_count_is_saved_and_visible_on_shelf_without_listing() {
        let directory = tempfile::tempdir().unwrap();
        let preview = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(2);
        let (results, events) = mpsc::sync_channel(2);
        let server = thread::spawn(move || {
            let request = requests.recv_timeout(Duration::from_secs(3)).unwrap();
            results.send(WorkerResult { generation: request.generation, event: WorkerEvent::BookLoaded {
                book: Book { book_id: "100".into(), title: "书".into(), author: "作者".into() },
                chapters: vec![], word_number: Some("320000".into()),
            }}).unwrap();
        });
        preview.inject_online_worker_for_test(WorkerHandle::from_channels(commands, events));
        let detail = preview.online_book("100").unwrap();
        assert_eq!(detail.words.as_deref(), Some("320000"));
        assert!(detail.card.is_none());
        let shelf = serde_json::to_value(preview.shelf().unwrap()).unwrap();
        assert_eq!(shelf["books"][0]["words"], "320000");
        drop(preview);
        let reopened = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let shelf = serde_json::to_value(reopened.shelf().unwrap()).unwrap();
        assert_eq!(shelf["books"][0]["words"], "320000");
        server.join().unwrap();
    }

    #[test]
    fn online_find_routes_to_read_only_cache_without_starting_worker_or_saving_progress() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.json");
        let original = json!({"reading_stats":{"2026-11-30":{"100":{"title":"渡江录","totals":{"reading_ms":42000,"listening_ms":0}}}},"future_extension":{"minutes":42},"books":[{"book":{"book_id":"100","book_name":"渡江录","author":"林舟"},"origin":{"kind":"hongguo"},"pinned":true,"position":{"item_id":"10","chapter_title":"雾起","scroll":12.0}}]});
        let bytes = serde_json::to_vec(&original).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let preview = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert!(
            preview.find("100", "星光", 0).is_err(),
            "need the loaded catalog, never fetch one for search"
        );
        preview.online.memory.lock().unwrap().books.insert(
            "100".into(),
            (
                Book {
                    book_id: "100".into(),
                    title: "渡江录".into(),
                    author: "林舟".into(),
                },
                vec![ChapterItem {
                    item_id: "10".into(),
                    title: "雾起".into(),
                    chapter_index: 0,
                }],
            ),
        );
        assert!(
            preview.find("100", "星光", 0).is_ok(),
            "missing cache is an empty report, not a download"
        );
        let cache = directory.path().join("reader-cache.sqlite");
        assert!(!cache.exists());
        let db = rusqlite::Connection::open(&cache).unwrap();
        db.execute_batch("CREATE TABLE reading_v1(book TEXT,item TEXT,payload BLOB,touched INTEGER); CREATE TABLE offline_v1(book TEXT,item TEXT,payload BLOB); INSERT INTO reading_v1 VALUES ('100','10',CAST('甲😀星光' AS BLOB),19);").unwrap();
        drop(db);
        let before = std::fs::read(&cache).unwrap();
        let report = serde_json::to_value(preview.find("100", "星光", 0).unwrap()).unwrap();
        assert_eq!(report["hits"][0]["start"], 7);
        assert_eq!(report["scanned"], 1);
        assert_eq!(report["total"], 1);
        assert!(preview.find("unknown", "星光", 0).is_err());
        preview
            .find_generation
            .store(1, std::sync::atomic::Ordering::Relaxed);
        assert!(preview.find("100", "星光", 0).is_err());
        assert!(preview.online.worker.lock().unwrap().is_none());
        assert_eq!(std::fs::read(&cache).unwrap(), before);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!directory.path().join("preview-backups").exists());
    }

    #[test]
    fn online_bookmarks_preserve_legacy_records_and_validate_loaded_text_without_network() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.json");
        let old = json!({"item_id":"gone", "chapter_title":"旧章节", "scroll":0.0,
            "text_anchor":[0,0.0], "note":"保留旧书签字段"});
        let original = json!({"reading_stats":{"2026-11-30":{"100":{"title":"渡江录","totals":{"reading_ms":42000,"listening_ms":0}}}},"future_extension":{"minutes":42}, "books":[{
            "book":{"book_id":"100","book_name":"渡江录","author":"林舟"},
            "origin":{"kind":"hongguo"}, "group":"追更", "pinned":true,
            "position":{"item_id":"11","chapter_title":"归舟","scroll":12.0,"text_anchor":[0,0.0]},
            "bookmarks":[old.clone()]
        }]});
        std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        let preview = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert_eq!(preview.bookmarks("100").unwrap()[0].item_id, "gone");
        let position = ReadingPosition {
            item_id: "10".into(),
            chapter_title: "untrusted".into(),
            scroll: 42.0,
            text_anchor: Some((3, 0.5)),
        };
        let before = std::fs::read(&path).unwrap();
        assert!(
            preview
                .edit_bookmark("100", position.clone(), false)
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        {
            let mut memory = preview.online.memory.lock().unwrap();
            memory.books.insert(
                "100".into(),
                (
                    Book {
                        book_id: "100".into(),
                        title: "渡江录".into(),
                        author: "林舟".into(),
                    },
                    vec![ChapterItem {
                        item_id: "10".into(),
                        title: "第一章 雾起".into(),
                        chapter_index: 0,
                    }],
                ),
            );
            memory.remember_chapter("100".into(), "10".into(), "甲😀乙。".into());
        }
        let marks = preview
            .edit_bookmark("100", position.clone(), false)
            .unwrap();
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[1].chapter_title, "第一章 雾起");
        let mut duplicate = position.clone();
        duplicate.scroll = 500.0;
        assert_eq!(
            preview
                .edit_bookmark("100", duplicate, false)
                .unwrap()
                .len(),
            2
        );
        for bad in [
            ReadingPosition {
                text_anchor: Some((4, 0.0)),
                ..position.clone()
            },
            ReadingPosition {
                text_anchor: Some((99, 0.0)),
                ..position.clone()
            },
            ReadingPosition {
                text_anchor: Some((3, 1.1)),
                ..position.clone()
            },
            ReadingPosition {
                scroll: -1.0,
                ..position.clone()
            },
            ReadingPosition {
                item_id: "missing".into(),
                ..position.clone()
            },
        ] {
            let before = std::fs::read(&path).unwrap();
            assert!(preview.edit_bookmark("100", bad, false).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["books"][0]["bookmarks"][0], old);
        assert_eq!(
            raw["books"][0]["position"],
            original["books"][0]["position"]
        );
        assert_eq!(raw["books"][0]["group"], "追更");
        assert_eq!(raw["reading_stats"], original["reading_stats"]);
        // A catalog can remain loaded after its text leaves the bounded cache.
        {
            let mut memory = preview.online.memory.lock().unwrap();
            for index in 0..MAX_CACHED_CHAPTERS {
                memory.remember_chapter("100".into(), format!("other-{index}"), "其他正文".into());
            }
        }
        let before = std::fs::read(&path).unwrap();
        assert!(
            preview
                .edit_bookmark("100", position.clone(), false)
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(
            preview
                .edit_bookmark("100", position.clone(), true)
                .unwrap()
                .len(),
            1
        );
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        preview.online.memory.lock().unwrap().remember_chapter(
            "100".into(),
            "10".into(),
            "甲😀乙。".into(),
        );
        // The shared 200-mark bound also applies to legacy online books.
        let mut capped = raw.clone();
        capped["books"][0]["bookmarks"] = Value::Array(
            (0..200)
                .map(|index| {
                    json!({
                        "item_id":format!("old-{index}"),"chapter_title":"旧章节","scroll":0.0,
                        "text_anchor":[0,0.0],"note":index
                    })
                })
                .collect(),
        );
        std::fs::write(&path, serde_json::to_vec(&capped).unwrap()).unwrap();
        let marks = preview
            .edit_bookmark("100", position.clone(), false)
            .unwrap();
        assert_eq!(marks.len(), 200);
        assert_eq!(marks[0].item_id, "old-1");
        assert_eq!(marks[199].item_id, "10");
        let capped: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(capped["books"][0]["bookmarks"][0]["note"], 1);
        // Restore the small fixture to verify restart/removal separately.
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
        drop(preview);
        let reopened = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        assert_eq!(reopened.bookmarks("100").unwrap().len(), 2);
        // A stale legacy mark remains removable without loading the book or network.
        let legacy = serde_json::from_value(old).unwrap();
        assert_eq!(
            reopened.edit_bookmark("100", legacy, true).unwrap().len(),
            1
        );
        assert!(
            reopened
                .edit_bookmark("100", position.clone(), true)
                .unwrap()
                .is_empty()
        );
        assert!(reopened.bookmarks("missing").is_err());
    }

    fn listing(id: &str, title: &str) -> ListingBook {
        serde_json::from_value(json!({
            "book_id": id,
            "book_name": title,
            "author": "林舟",
            "abstract": "山雨欲来",
            "word_number": "320000",
            "creation_status": "1",
            "score": "9.1",
            "category": "悬疑",
            "read_count": "12000",
            "thumb_url": "https://example.invalid/cover.jpg",
            "genre_type": "0"
        }))
        .unwrap()
    }

    fn search_page(books: Vec<ListingBook>, raw_count: usize, id: &str, more: u8) -> SearchPage {
        let items: Vec<Value> = (0..raw_count)
            .map(|index| {
                books
                    .get(index)
                    .map(|book| serde_json::to_value(book).unwrap())
                    .unwrap_or_else(|| json!({"genre_type": "1"}))
            })
            .collect();
        serde_json::from_value(json!({
            "search_result": items,
            "has_more": more,
            "search_id": id
        }))
        .unwrap()
    }

    #[test]
    fn search_detail_read_pin_and_resume_preserve_unknown_fields_and_shelf() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.json");
        std::fs::write(
            &path,
            serde_json::to_vec(&json!({
                "reading_stats": {"2026-11-30": {"100": {"title": "旧书名", "totals": {"reading_ms": 18000, "listening_ms": 0}}}},
                "future_extension": {"minutes": 18},
                "books": [{
                    "book": {"book_id": "100", "book_name": "旧书名", "author": "旧作者"},
                    "origin": {"kind": "hongguo"},
                    "pinned": false,
                    "position": null,
                    "group": "追更",
                    "unread_updates": ["10", "11"]
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let (commands, rx) = mpsc::sync_channel::<WorkerRequest>(4);
        let (tx, events) = mpsc::sync_channel(4);
        let server = thread::spawn(move || {
            while let Ok(request) = rx.recv() {
                let g = request.generation;
                match request.command {
                    WorkerCommand::Search { query } => {
                        assert_eq!(query, "山雨");
                        let _ = tx.send(WorkerResult {
                            generation: g.saturating_sub(1),
                            event: WorkerEvent::Failed {
                                stage: Stage::Search,
                                message: WorkerError::Unavailable,
                            },
                        });
                        let _ = tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::Progress {
                                stage: Stage::Search,
                            },
                        });
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::SearchLoaded {
                                query,
                                page: search_page(vec![listing("100", "渡江录")], 3, "sid-1", 1),
                            },
                        })
                        .unwrap();
                    }
                    WorkerCommand::SearchMore {
                        query,
                        offset,
                        search_id,
                    } => {
                        assert_eq!(
                            (query.as_str(), offset, search_id.as_str()),
                            ("山雨", 3, "sid-1")
                        );
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::SearchLoaded {
                                query,
                                page: search_page(vec![listing("200", "远岸")], 1, "sid-2", 0),
                            },
                        })
                        .unwrap();
                    }
                    WorkerCommand::LoadBook { book_id } => {
                        assert_eq!(book_id, "100");
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::BookLoaded {
                                word_number: None,
                                book: Book {
                                    book_id,
                                    title: "渡江录".into(),
                                    author: "林舟".into(),
                                },
                                chapters: vec![
                                    ChapterItem {
                                        item_id: "10".into(),
                                        title: "第一章 雾起".into(),
                                        chapter_index: 0,
                                    },
                                    ChapterItem {
                                        item_id: "11".into(),
                                        title: "第二章 归舟".into(),
                                        chapter_index: 1,
                                    },
                                ],
                            },
                        })
                        .unwrap();
                    }
                    WorkerCommand::LoadChapter { book_id, item_id } => {
                        assert_eq!(book_id, "100");
                        let (title, text) = if item_id == "10" {
                            ("第一章 雾起", "江上甲😀乙。")
                        } else {
                            ("第二章 归舟", "灯火未灭。")
                        };
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::ChapterLoaded {
                                chapter: ChapterItem {
                                    item_id,
                                    title: title.into(),
                                    chapter_index: 0,
                                },
                                plaintext: text.into(),
                            },
                        })
                        .unwrap();
                    }
                    other => panic!("unexpected command: {other:?}"),
                }
            }
        });

        let preview = PreviewLibrary::with_online_worker(
            directory.path(),
            WorkerHandle::from_channels(commands, events),
        )
        .unwrap();
        let first = preview.online_search("  山雨 ", 0, "").unwrap();
        assert_eq!(first.books.len(), 1);
        assert_eq!(first.books[0].title, "渡江录");
        assert_eq!(first.books[0].status, "连载中");
        assert_eq!(first.books[0].rating, "9.1 分");
        assert_eq!(first.next_offset, 3);
        assert_eq!(first.search_id, "sid-1");
        assert!(first.has_more);
        let second = preview
            .online_search("山雨", first.next_offset, &first.search_id)
            .unwrap();
        assert_eq!(second.books[0].id, "200");
        assert!(!second.has_more);

        let detail = preview.online_book("100").unwrap();
        assert_eq!(detail.catalog.len(), 2);
        assert_eq!(detail.card.unwrap().description, "山雨欲来");
        assert!(!detail.pinned);
        assert!(preview.online_pin("100", true).unwrap());

        let opened = preview.online_chapter("100", None).unwrap();
        assert_eq!(opened.origin, "hongguo");
        assert_eq!(opened.chapter_id, "10");
        assert_eq!(opened.chapter_text, "江上甲😀乙。");
        assert!(
            preview
                .save_online_position(
                    "100",
                    ReadingPosition {
                        item_id: "10".into(),
                        chapter_title: "ignored".into(),
                        scroll: 0.0,
                        text_anchor: Some((7, 0.0)),
                    }
                )
                .is_err()
        );
        preview
            .save_online_position(
                "100",
                ReadingPosition {
                    item_id: "10".into(),
                    chapter_title: "ignored".into(),
                    scroll: 12.0,
                    text_anchor: Some((6, 0.25)),
                },
            )
            .unwrap();

        let shelf = preview.shelf().unwrap();
        assert_eq!(shelf.books[0].id, "100");
        assert_eq!(shelf.books[0].origin, "hongguo");
        assert!(shelf.books[0].pinned);
        assert_eq!(
            shelf.books[0].position.as_ref().unwrap().chapter_title,
            "第一章 雾起"
        );
        let resumed = preview.online_chapter("100", None).unwrap();
        assert_eq!(resumed.chapter_id, "10");
        assert_eq!(resumed.position.unwrap().text_anchor, Some((6, 0.25)));

        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            raw["reading_stats"]["2026-11-30"]["100"]["totals"]["reading_ms"],
            json!(18000)
        );
        assert_eq!(raw["future_extension"], json!({"minutes": 18}));
        assert_eq!(raw["books"][0]["group"], "追更");
        assert_eq!(raw["books"][0]["unread_updates"], json!(["11"]));
        assert_eq!(raw["search_history"], json!(["山雨"]));
        drop(preview);
        server.join().unwrap();
    }

    #[test]
    fn rejects_disconnected_preview_invalid_queries_and_worker_failures_without_writing() {
        assert!(
            PreviewLibrary::open(None, &[])
                .unwrap()
                .online_search("山雨", 0, "")
                .is_err()
        );
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.json");
        let (commands, rx) = mpsc::sync_channel::<WorkerRequest>(2);
        let (tx, events) = mpsc::sync_channel(2);
        let server = thread::spawn(move || {
            if let Ok(request) = rx.recv() {
                tx.send(WorkerResult {
                    generation: request.generation,
                    event: WorkerEvent::Failed {
                        stage: Stage::Detail,
                        message: WorkerError::Config,
                    },
                })
                .unwrap();
            }
        });
        let preview = PreviewLibrary::with_online_worker(
            directory.path(),
            WorkerHandle::from_channels(commands, events),
        )
        .unwrap();
        assert!(preview.online_search("   ", 0, "").is_err());
        assert!(preview.online_book("not-numeric").is_err());
        let error = preview.online_book("100").err().unwrap();
        assert!(error.contains("Loading book"));
        assert!(!path.exists());
        drop(preview);
        server.join().unwrap();
    }

    #[test]
    fn position_saves_survive_other_details_and_concurrent_search_while_preserving_nested_fields() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.json");
        let initial = serde_json::to_vec(&json!({
            "books": [{
                "book": {"book_id": "100", "book_name": "渡江录", "author": "林舟", "book_extra": 7},
                "origin": {"kind": "hongguo"},
                "listing": {
                    "book_id": "100",
                    "book_name": "渡江录",
                    "author": "林舟",
                    "abstract": "山雨欲来",
                    "genre_type": "0",
                    "listing_extra": "keep"
                },
                "pinned": true,
                "position": {"item_id": "stale-99", "chapter_title": "旧章节", "scroll": 50.0},
                "catalog_ids": ["10", "11"],
                "unread_updates": []
            }]
        }))
        .unwrap();
        std::fs::write(&path, &initial).unwrap();

        let (commands, rx) = mpsc::sync_channel::<WorkerRequest>(4);
        let (tx, events) = mpsc::sync_channel(4);
        let (search_entered_tx, search_entered_rx) = mpsc::sync_channel::<()>(1);
        let (release_search_tx, release_search_rx) = mpsc::sync_channel::<()>(1);
        let server = thread::spawn(move || {
            while let Ok(request) = rx.recv() {
                let g = request.generation;
                match request.command {
                    WorkerCommand::Search { query } if query == "离线失败" => {
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::Failed {
                                stage: Stage::Search,
                                message: WorkerError::Unavailable,
                            },
                        })
                        .unwrap();
                    }
                    WorkerCommand::Search { query } if query == "慢查询" => {
                        let _ = search_entered_tx.send(());
                        let _ = release_search_rx.recv();
                        let _ = tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::SearchLoaded {
                                query,
                                page: search_page(vec![], 0, "sid-slow", 0),
                            },
                        });
                    }
                    WorkerCommand::LoadBook { book_id } => {
                        let title = if book_id == "100" {
                            "渡江录"
                        } else {
                            "远岸"
                        };
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::BookLoaded {
                                word_number: None,
                                book: Book {
                                    book_id: book_id.clone(),
                                    title: title.into(),
                                    author: "林舟".into(),
                                },
                                chapters: vec![
                                    ChapterItem {
                                        item_id: "10".into(),
                                        title: "第一章 雾起".into(),
                                        chapter_index: 0,
                                    },
                                    ChapterItem {
                                        item_id: "11".into(),
                                        title: "第二章 归舟".into(),
                                        chapter_index: 1,
                                    },
                                ],
                            },
                        })
                        .unwrap();
                    }
                    WorkerCommand::LoadChapter { book_id, item_id } => {
                        assert_eq!((book_id.as_str(), item_id.as_str()), ("100", "10"));
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::ChapterLoaded {
                                chapter: ChapterItem {
                                    item_id,
                                    title: "第一章 雾起".into(),
                                    chapter_index: 0,
                                },
                                plaintext: "江上甲😀乙。".into(),
                            },
                        })
                        .unwrap();
                    }
                    other => panic!("unexpected command: {other:?}"),
                }
            }
        });

        let preview = std::sync::Arc::new(
            PreviewLibrary::with_online_worker(
                directory.path(),
                WorkerHandle::from_channels(commands, events),
            )
            .unwrap(),
        );
        assert!(preview.online_search("离线失败", 0, "").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), initial);
        assert!(!directory.path().join("preview-backups").exists());

        let fallback = preview.online_chapter("100", None).unwrap();
        assert_eq!(fallback.chapter_id, "10");
        assert!(fallback.position.is_none());
        assert_eq!(fallback.catalog.len(), 2);
        assert!(!directory.path().join("preview-backups").exists());

        let other = preview.online_book("200").unwrap();
        assert_eq!(other.title, "远岸");

        let slow_preview = std::sync::Arc::clone(&preview);
        let slow_search = thread::spawn(move || slow_preview.online_search("慢查询", 0, ""));
        search_entered_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();

        let started = Instant::now();
        preview
            .save_online_position(
                "100",
                ReadingPosition {
                    item_id: "10".into(),
                    chapter_title: "ignored".into(),
                    scroll: 16.0,
                    text_anchor: Some((6, 0.5)),
                },
            )
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(1));

        release_search_tx.send(()).unwrap();
        slow_search.join().unwrap().unwrap();

        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["books"][0]["book"]["book_id"], "100");
        assert_eq!(raw["books"][0]["book"]["book_extra"], 7);
        assert_eq!(raw["books"][0]["listing"]["listing_extra"], "keep");
        assert_eq!(raw["books"][0]["position"]["item_id"], "10");
        drop(preview);
        server.join().unwrap();
    }

    #[test]
    #[ignore = "requires copied runtime assets in QIDU_PREVIEW_LIBRARY_DIR and performs live Hongguo requests"]
    fn live_preview_searches_loads_reads_pins_and_resumes_in_copied_root() {
        let root = std::path::PathBuf::from(
            std::env::var_os("QIDU_PREVIEW_LIBRARY_DIR").expect("QIDU_PREVIEW_LIBRARY_DIR"),
        );
        let mut active: Vec<_> = hongguo_reader_demo::library::data_root()
            .into_iter()
            .collect();
        if let Some(home) = std::env::var_os("HOME") {
            active.push(
                std::path::PathBuf::from(home)
                    .join("Library/Application Support/hongguo-reader-demo"),
            );
        }
        let preview = PreviewLibrary::open(Some(&root), &active).unwrap();
        let search = preview.online_search("修仙", 0, "").unwrap();
        assert!(!search.books.is_empty());
        let target = &search.books[0].id;
        let detail = preview.online_book(target).unwrap();
        assert!(!detail.catalog.is_empty());
        let chapter = preview.online_chapter(target, None).unwrap();
        assert_eq!(chapter.origin, "hongguo");
        assert!(chapter.chapter_text.chars().count() > 20);
        assert!(preview.online_pin(target, true).unwrap());
        preview
            .save_online_position(
                target,
                ReadingPosition {
                    item_id: chapter.chapter_id.clone(),
                    chapter_title: String::new(),
                    scroll: 24.0,
                    text_anchor: Some((0, 0.0)),
                },
            )
            .unwrap();
        drop(preview);

        let reopened = PreviewLibrary::open(Some(&root), &active).unwrap();
        let shelf = reopened.shelf().unwrap();
        assert_eq!(shelf.books[0].id, *target);
        assert_eq!(shelf.books[0].origin, "hongguo");
        assert!(shelf.books[0].pinned);
        let resumed = reopened.online_chapter(target, None).unwrap();
        assert_eq!(resumed.chapter_id, chapter.chapter_id);
        assert_eq!(resumed.position.unwrap().text_anchor, Some((0, 0.0)));
    }

    #[test]
    fn preload_setting_persists_and_triggers_idle_next_chapter_fetch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.json");
        std::fs::write(
            &path,
            serde_json::to_vec(&json!({
                "settings": {"preload": true, "ai": {"enabled": false}},
                "books": []
            }))
            .unwrap(),
        )
        .unwrap();
        let (commands, rx) = mpsc::sync_channel::<WorkerRequest>(4);
        let (preload_tx, preload_rx) = mpsc::sync_channel::<(u64, String, String)>(4);
        let (tx, events) = mpsc::sync_channel(4);
        let load_book_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let server_book_calls = load_book_calls.clone();
        let server = thread::spawn(move || {
            while let Ok(request) = rx.recv_timeout(Duration::from_secs(3)) {
                let g = request.generation;
                match request.command {
                    WorkerCommand::LoadBook { book_id } => {
                        server_book_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::BookLoaded {
                                word_number: None,
                                book: Book {
                                    book_id,
                                    title: "渡江录".into(),
                                    author: "林舟".into(),
                                },
                                chapters: vec![
                                    ChapterItem {
                                        item_id: "10".into(),
                                        title: "第一章 雾起".into(),
                                        chapter_index: 0,
                                    },
                                    ChapterItem {
                                        item_id: "11".into(),
                                        title: "第二章 归舟".into(),
                                        chapter_index: 1,
                                    },
                                ],
                            },
                        })
                        .unwrap();
                    }
                    WorkerCommand::LoadChapter { item_id, .. } => {
                        let (title, text) = if item_id == "10" {
                            ("第一章 雾起", "首章正文。")
                        } else {
                            ("第二章 归舟", "终章正文。")
                        };
                        tx.send(WorkerResult {
                            generation: g,
                            event: WorkerEvent::ChapterLoaded {
                                chapter: ChapterItem {
                                    item_id,
                                    title: title.into(),
                                    chapter_index: 0,
                                },
                                plaintext: text.into(),
                            },
                        })
                        .unwrap();
                    }
                    other => panic!("unexpected command: {other:?}"),
                }
            }
        });

        let preview = PreviewLibrary::with_online_worker(
            directory.path(),
            WorkerHandle::from_channels_with_preloads(commands, Some(preload_tx), events),
        )
        .unwrap();
        assert!(preview.shelf().unwrap().settings.preload);
        let first = preview.online_chapter("100", Some("10")).unwrap();
        assert_eq!(first.chapter_id, "10");
        assert_eq!(load_book_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let (preloaded_gen, preloaded_book, preloaded_item) = preload_rx
            .recv_timeout(Duration::from_millis(200))
            .expect("must enqueue next chapter preload");
        assert_eq!(
            (
                preloaded_gen,
                preloaded_book.as_str(),
                preloaded_item.as_str()
            ),
            (2, "100", "11")
        );

        let last = preview.online_chapter("100", Some("11")).unwrap();
        assert_eq!(last.chapter_id, "11");
        assert_eq!(
            load_book_calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "advancing to the next chapter must reuse the active catalog so WorkerHandle keeps its preloaded chapter"
        );
        assert!(
            preload_rx.try_recv().is_err(),
            "last chapter has no next chapter to preload"
        );

        preview
            .save_settings(crate::local_reader::ReadingPreferences {
                font_size: 21.0,
                line_height: 1.8,
                text_width: 720.0,
                paragraph_gap: 12.0,
                night: false,
                preload: Some(false),
                auto_next_chapter: None,
                auto_scroll_speed: None,
                shelf_sort: None,
                read_aloud_voice: None,
                read_aloud_speed: None,
                prevent_sleep: None,
                read_aloud_follow: None,
                reading_theme: None,
                reading_font: None,
                reading_align: None,
                reading_indent: None,
                reading_brightness: None,
            })
            .expect("preload preference must persist");
        assert!(!preview.shelf().unwrap().settings.preload);
        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["settings"]["preload"], false);
        assert_eq!(raw["settings"]["ai"], json!({"enabled": false}));

        preview.online_chapter("100", Some("10")).unwrap();
        assert!(
            preload_rx.try_recv().is_err(),
            "preload=false must not enqueue idle preload"
        );
        drop(preview);
        server.join().unwrap();
    }

    #[test]
    fn offline_fallback_and_clear_cache_preserve_downloaded_chapters_and_library() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.json");
        let original = serde_json::to_vec(&json!({
            "reading_stats": {"2026-11-30": {"100": {"title": "缓存卷", "totals": {"reading_ms": 19000, "listening_ms": 0}}}},
            "future_extension": {"minutes": 19},
            "books": [
                {
                    "book": {"book_id": "100", "book_name": "缓存卷", "author": "甲"},
                    "origin": {"kind": "hongguo"},
                    "pinned": true,
                    "position": {"item_id": "10", "chapter_title": "第一章", "scroll": 8.0},
                    "catalog_ids": ["10", "11"],
                    "unread_updates": []
                },
                {
                    "book": {"book_id": "200", "book_name": "离线卷", "author": "乙"},
                    "origin": {"kind": "hongguo"},
                    "pinned": true,
                    "position": {"item_id": "20", "chapter_title": "首章", "scroll": 4.0},
                    "catalog_ids": ["20"],
                    "unread_updates": []
                }
            ]
        }))
        .unwrap();
        std::fs::write(&path, &original).unwrap();

        let cache = directory.path().join("reader-cache.sqlite");
        let db = rusqlite::Connection::open(&cache).unwrap();
        db.execute_batch(
            "CREATE TABLE reading_v1 (book TEXT NOT NULL, item TEXT NOT NULL, payload BLOB NOT NULL, touched INTEGER NOT NULL, PRIMARY KEY (book, item));
             CREATE TABLE offline_v1 (book TEXT NOT NULL, item TEXT NOT NULL, payload BLOB NOT NULL, PRIMARY KEY (book, item));",
        )
        .unwrap();
        let cat_100 = serde_json::to_vec(&json!([
            {"book_id": "100", "book_name": "缓存卷", "author": "甲"},
            [
                {"item_id": "10", "title": "第一章", "chapter_index": 0},
                {"item_id": "11", "title": "第二章", "chapter_index": 1}
            ]
        ]))
        .unwrap();
        db.execute(
            "INSERT INTO reading_v1 VALUES ('100', '', ?1, 1)",
            [cat_100],
        )
        .unwrap();
        db.execute(
            "INSERT INTO reading_v1 VALUES ('100', '10', ?1, 2)",
            ["临时缓存正文".as_bytes()],
        )
        .unwrap();
        let cat_200 = serde_json::to_vec(&json!([
            {"book_id": "200", "book_name": "离线卷", "author": "乙"},
            [{"item_id": "20", "title": "首章", "chapter_index": 0}]
        ]))
        .unwrap();
        db.execute("INSERT INTO offline_v1 VALUES ('200', '', ?1)", [cat_200])
            .unwrap();
        db.execute(
            "INSERT INTO offline_v1 VALUES ('200', '20', ?1)",
            ["永久离线正文".as_bytes()],
        )
        .unwrap();
        drop(db);

        // No runtime.json is present: LiveBackend fails any network call with Config,
        // proving reading_v1 and offline_v1 both work completely offline.
        let preview = PreviewLibrary::open(Some(directory.path()), &[]).unwrap();
        let cached_ch = preview.online_chapter("100", None).unwrap();
        assert_eq!(cached_ch.chapter_id, "10");
        assert_eq!(cached_ch.chapter_text, "临时缓存正文");
        assert!(
            preview.online_chapter("100", Some("11")).is_err(),
            "uncached chapter must fail cleanly when offline"
        );

        let offline_ch = preview.online_chapter("200", None).unwrap();
        assert_eq!(offline_ch.chapter_id, "20");
        assert_eq!(offline_ch.chapter_text, "永久离线正文");

        let before_clear = std::fs::read(&path).unwrap();
        let backups_dir = directory.path().join("preview-backups");
        let backups_before: Vec<_> = std::fs::read_dir(&backups_dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|e| e.file_name()))
            .collect();
        preview
            .clear_online_cache()
            .expect("clear cache must succeed");
        let backups_after: Vec<_> = std::fs::read_dir(&backups_dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|e| e.file_name()))
            .collect();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before_clear,
            "clearing cache must not rewrite library.json"
        );
        assert_eq!(
            backups_after, backups_before,
            "clearing cache must not rotate preview-backups"
        );
        preview
            .save_online_position(
                "100",
                ReadingPosition {
                    item_id: "10".into(),
                    chapter_title: String::new(),
                    scroll: 8.0,
                    text_anchor: Some((0, 0.0)),
                },
            )
            .expect(
                "clearing reading cache must not invalidate already-loaded chapter position saves",
            );
        assert!(
            preview.online_chapter("100", None).is_err(),
            "reading_v1 temporary cache must be removed after clearing"
        );
        let offline_after = preview.online_chapter("200", None).unwrap();
        assert_eq!(offline_after.chapter_text, "永久离线正文");
        let after_raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            after_raw["reading_stats"]["2026-11-30"]["100"]["totals"]["reading_ms"],
            json!(19000)
        );
        assert_eq!(after_raw["future_extension"], json!({"minutes": 19}));
        assert_eq!(after_raw["books"][0]["position"]["chapter_title"], "第一章");
    }
}

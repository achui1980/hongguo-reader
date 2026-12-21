//! One serialized owner of HTTP, signer leases, private identity and decoding.
use crate::{
    api::{ApiClient, ApiConfig, ApiError, EncryptedChapter, EndpointBuilder, Url},
    bookstore::{BrowsePage, BrowseQuery},
    crypto::{self, CryptoError},
    identity::{IdentityError, IdentityStore, KeyStore, StoreError, WrappingKey},
    model::{Book, BookDetail, CatalogPage, ChapterItem, DeviceIdentity},
    reader_cache::ReaderCache,
    search::SearchPage,
    signer::{Signer, SignerConfig},
};
use std::{
    fmt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Previous,
    Next,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerCommand {
    LoadRank {
        category_id: u64,
        kind: crate::rankings::RankKind,
    },
    LoadTrends,
    Search {
        query: String,
    },
    SearchMore {
        query: String,
        offset: usize,
        search_id: String,
    },
    Browse {
        query: BrowseQuery,
    },
    LoadBook {
        book_id: String,
    },
    RefreshBook {
        book_id: String,
    },
    ClearCache,
    LoadChapter {
        book_id: String,
        item_id: String,
    },
    LoadAdjacentChapter {
        direction: Direction,
    },
    Retry,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Trends,
    Search,
    Browse,
    Startup,
    Identity,
    Detail,
    Catalog,
    Chapter,
    Key,
    Decrypt,
    Cache,
}
impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Trends => "正在加载热搜",
            Self::Search => "正在搜索",
            Self::Browse => "正在加载书城",
            Self::Startup => "Starting signer",
            Self::Identity => "Loading device identity",
            Self::Detail => "Loading book",
            Self::Catalog => "Loading chapters",
            Self::Chapter => "Loading chapter",
            Self::Key => "Loading chapter key",
            Self::Decrypt => "Decoding chapter",
            Self::Cache => "正在清理阅读缓存",
        }
    }
}
/// Typed fixed diagnostics only; no untrusted message can cross this channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerError {
    Api(ApiError),
    Novel(crate::novel_protocol::ProtocolError),
    Identity(IdentityError),
    Store(StoreError),
    Crypto(CryptoError),
    Config,
    InvalidSelection,
    KeyVersion,
    RegistrationRequired,
    Unavailable,
    Busy,
    Cache,
}
impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Api(e) => write!(f, "{e}"),
            Self::Novel(e) => write!(f, "{e}"),
            Self::Identity(e) => write!(f, "{e}"),
            Self::Store(e) => write!(f, "{e}"),
            Self::Crypto(e) => write!(f, "{e}"),
            Self::Config => f.write_str("External reader runtime configuration is unavailable"),
            Self::InvalidSelection => f.write_str("Invalid book or chapter selection"),
            Self::KeyVersion => {
                f.write_str("Chapter key version is unavailable; registration was not repeated")
            }
            Self::RegistrationRequired => {
                f.write_str("Chapter key registration requires external wrapping configuration")
            }
            Self::Unavailable => f.write_str("Background reader is unavailable"),
            Self::Busy => f.write_str("Background reader queue is full; try again"),
            Self::Cache => f.write_str("无法保存或清理阅读缓存"),
        }
    }
}
pub enum WorkerEvent {
    RankLoaded {
        cell: crate::rankings::RankCell,
    },
    CacheCleared,
    TrendsLoaded {
        cells: Vec<crate::search::TrendCell>,
    },
    SearchLoaded {
        query: String,
        page: SearchPage,
    },
    BrowseLoaded {
        query: BrowseQuery,
        page: BrowsePage,
    },
    BrowsePartial {
        query: BrowseQuery,
        books: Vec<crate::bookstore::ListingBook>,
        completed: usize,
        total: usize,
    },
    BookLoaded {
        book: Book,
        chapters: Vec<ChapterItem>,
        word_number: Option<String>,
    },
    ChapterLoaded {
        chapter: ChapterItem,
        plaintext: String,
    },
    Progress {
        stage: Stage,
    },
    Failed {
        stage: Stage,
        message: WorkerError,
    },
}
// Intentionally no Debug on events/results: plaintext is not diagnostic data.
pub struct WorkerRequest {
    pub generation: u64,
    pub command: WorkerCommand,
    pub retry_target: Option<WorkerCommand>,
}
pub struct WorkerResult {
    pub generation: u64,
    pub event: WorkerEvent,
}

pub struct DownloadChapter {
    pub book: String,
    pub item: String,
    pub cancelled: Arc<AtomicBool>,
    pub reply: mpsc::Sender<Result<String, String>>,
}

pub struct WorkerHandle {
    commands: Option<SyncSender<WorkerRequest>>,
    preloads: Option<SyncSender<(u64, String, String)>>,
    pub(crate) downloads: Option<SyncSender<DownloadChapter>>,
    events: Receiver<WorkerResult>,
    latest: Arc<AtomicU64>,
    thread: Option<thread::JoinHandle<()>>,
}
impl WorkerHandle {
    /// Bounded channel seam for embedders and state tests.
    pub fn from_channels(
        commands: SyncSender<WorkerRequest>,
        events: Receiver<WorkerResult>,
    ) -> Self {
        Self::from_channels_with_preloads(commands, None, events)
    }
    /// Bounded channel seam including idle preload notifications for state tests.
    pub fn from_channels_with_preloads(
        commands: SyncSender<WorkerRequest>,
        preloads: Option<SyncSender<(u64, String, String)>>,
        events: Receiver<WorkerResult>,
    ) -> Self {
        Self::from_channels_with_downloads(commands, preloads, None, events)
    }
    /// Bounded channel seam including idle download requests for state tests.
    pub fn from_channels_with_downloads(
        commands: SyncSender<WorkerRequest>,
        preloads: Option<SyncSender<(u64, String, String)>>,
        downloads: Option<SyncSender<DownloadChapter>>,
        events: Receiver<WorkerResult>,
    ) -> Self {
        Self {
            commands: Some(commands),
            preloads,
            downloads,
            events,
            latest: Arc::new(AtomicU64::new(0)),
            thread: None,
        }
    }
    pub fn downloads_sender(&self) -> Option<SyncSender<DownloadChapter>> {
        self.downloads.clone()
    }
    /// Runtime config and all resource acquisition happen inside the thread.
    pub fn start(ctx: eframe::egui::Context) -> Self {
        Self::spawn(LiveBackend::from_environment, move || ctx.request_repaint())
    }
    pub fn start_with_cache(ctx: eframe::egui::Context, path: PathBuf) -> Self {
        Self::spawn_with_cache(
            LiveBackend::from_environment,
            move || ctx.request_repaint(),
            Some(path),
        )
    }
    /// Headless worker rooted explicitly here, never in the environment's data directory.
    /// Runtime configuration and resource acquisition remain on the worker thread.
    pub fn start_in_directory(root: PathBuf) -> Self {
        Self::spawn_with_resources(
            move || {
                let valid_dir = root.is_absolute() && root.is_dir();
                let config = if valid_dir {
                    RuntimeConfig::from_sources(root.clone(), |key| std::env::var_os(key))
                } else {
                    Err(WorkerError::Config)
                };
                let cache = valid_dir.then(|| root.join("reader-cache.sqlite"));
                (
                    LiveBackend::new(config),
                    cache,
                )
            },
            || {},
        )
    }
    fn spawn<B: Backend + Send + 'static>(
        factory: impl FnOnce() -> B + Send + 'static,
        repaint: impl Fn() + Send + 'static,
    ) -> Self {
        Self::spawn_with_cache(factory, repaint, None)
    }
    fn spawn_with_cache<B: Backend + Send + 'static>(
        factory: impl FnOnce() -> B + Send + 'static,
        repaint: impl Fn() + Send + 'static,
        cache_path: Option<PathBuf>,
    ) -> Self {
        Self::spawn_with_resources(move || (factory(), cache_path), repaint)
    }
    fn spawn_with_resources<B: Backend + Send + 'static>(
        factory: impl FnOnce() -> (B, Option<PathBuf>) + Send + 'static,
        repaint: impl Fn() + Send + 'static,
    ) -> Self {
        let (commands, rx) = mpsc::sync_channel::<WorkerRequest>(8);
        let (preloads, preload_rx) = mpsc::sync_channel::<(u64, String, String)>(1);
        let (downloads, download_rx) = mpsc::sync_channel::<DownloadChapter>(1);
        let (tx, events) = mpsc::sync_channel(8);
        let latest = Arc::new(AtomicU64::new(0));
        let active = latest.clone();
        let thread = thread::Builder::new()
            .name("reader-worker".into())
            .spawn(move || {
                let (mut backend, cache_path) = factory();
                let mut disk = cache_path.as_deref().and_then(ReaderCache::open);
                let mut book: Option<Book> = None;
                let mut chapters: Vec<ChapterItem> = Vec::new();
                let mut selected = None;
                let mut cached: Option<(String, String, String)> = None;
                loop {
                    let request = match rx.recv_timeout(std::time::Duration::from_millis(50)) {
                        Ok(request) => request,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if let Ok(request) = download_rx.try_recv() {
                                if !request.cancelled.load(Ordering::Relaxed) {
                                    let result = disk
                                        .as_ref()
                                        .and_then(|db| db.chapter(&request.book, &request.item))
                                        .or_else(|| {
                                            cached.as_ref().and_then(|(book, item, text)| {
                                                (book == &request.book && item == &request.item)
                                                    .then(|| text.clone())
                                            })
                                        })
                                        .map(Ok)
                                        .unwrap_or_else(|| {
                                            backend
                                                .load_chapter(&request.book, &request.item, &|_| {})
                                                .map_err(|(_, error)| error.to_string())
                                        });
                                    let _ = request.reply.send(result);
                                }
                                continue;
                            }
                            if let Ok((generation, book_id, item_id)) = preload_rx.try_recv() {
                                if active.load(Ordering::Acquire) == generation
                                    && book.as_ref().is_some_and(|b| b.book_id == book_id)
                                    && chapters.iter().any(|c| c.item_id == item_id)
                                    && !disk
                                        .as_ref()
                                        .is_some_and(|db| db.has_chapter(&book_id, &item_id))
                                {
                                    if let Ok(text) =
                                        backend.load_chapter(&book_id, &item_id, &|_| {})
                                    {
                                        if active.load(Ordering::Acquire) == generation {
                                            cached = Some((book_id, item_id, text));
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                    };
                    if active.load(Ordering::Acquire) != request.generation {
                        continue;
                    }
                    if request.command == WorkerCommand::Retry
                        && !matches!(
                            &request.retry_target,
                            Some(
                                WorkerCommand::LoadBook { .. }
                                    | WorkerCommand::RefreshBook { .. }
                                    | WorkerCommand::LoadChapter { .. }
                                    | WorkerCommand::Browse { .. }
                                    | WorkerCommand::Search { .. }
                                    | WorkerCommand::SearchMore { .. }
                                    | WorkerCommand::LoadTrends
                                    | WorkerCommand::LoadRank { .. }
                            )
                        )
                    {
                        if tx
                            .send(WorkerResult {
                                generation: request.generation,
                                event: WorkerEvent::Failed {
                                    stage: Stage::Startup,
                                    message: WorkerError::InvalidSelection,
                                },
                            })
                            .is_ok()
                        {
                            repaint();
                        }
                        continue;
                    }
                    let command = if matches!(
                        request.command,
                        WorkerCommand::Retry | WorkerCommand::LoadAdjacentChapter { .. }
                    ) && request.retry_target.is_some()
                    {
                        request.retry_target
                    } else {
                        Some(request.command)
                    };
                    let Some(command) = command else {
                        continue;
                    };
                    let command = match command {
                        WorkerCommand::LoadAdjacentChapter { direction } => {
                            let index = adjacent(selected, chapters.len(), direction);
                            match index.zip(book.as_ref()) {
                                Some((i, b)) => WorkerCommand::LoadChapter {
                                    book_id: b.book_id.clone(),
                                    item_id: chapters[i].item_id.clone(),
                                },
                                None => continue,
                            }
                        }
                        other => other,
                    };
                    let emit = |event| {
                        if active.load(Ordering::Acquire) == request.generation
                            && tx
                                .send(WorkerResult {
                                    generation: request.generation,
                                    event,
                                })
                                .is_ok()
                        {
                            repaint();
                        }
                    };
                    let refresh = matches!(command, WorkerCommand::RefreshBook { .. });
                    let result = match command {
                        WorkerCommand::ClearCache => {
                            cached = None;
                            while preload_rx.try_recv().is_ok() {}
                            if cache_path.is_some() && disk.is_none() {
                                disk = cache_path.as_deref().and_then(ReaderCache::open);
                            }
                            match &disk {
                                Some(db) if db.clear().is_ok() => Ok(WorkerEvent::CacheCleared),
                                None if cache_path.is_none() => Ok(WorkerEvent::CacheCleared),
                                _ => {
                                    disk = None;
                                    Err((Stage::Cache, WorkerError::Cache))
                                }
                            }
                        }
                        WorkerCommand::LoadRank { category_id, kind } => backend
                            .rank(category_id, kind, &emit)
                            .map(|cell| WorkerEvent::RankLoaded { cell }),
                        WorkerCommand::LoadTrends => backend
                            .trends(&emit)
                            .map(|cells| WorkerEvent::TrendsLoaded { cells }),
                        WorkerCommand::Search { query } => backend
                            .search(&query, &emit)
                            .map(|page| WorkerEvent::SearchLoaded { query, page }),
                        WorkerCommand::SearchMore {
                            query,
                            offset,
                            search_id,
                        } => backend
                            .search_more(&query, offset, &search_id, &emit)
                            .map(|page| WorkerEvent::SearchLoaded { query, page }),
                        WorkerCommand::Browse { query } => backend
                            .browse(&query, &emit)
                            .map(|page| WorkerEvent::BrowseLoaded { query, page }),
                        WorkerCommand::LoadBook { book_id }
                        | WorkerCommand::RefreshBook { book_id } => {
                            cached = None;
                            book = None;
                            chapters.clear();
                            selected = None;
                            let stored = if refresh {
                                None
                            } else {
                                disk.as_ref().and_then(|db| db.book(&book_id))
                            };
                            stored.map(|(b, c)| (b, c, None))
                                .map(Ok)
                                .unwrap_or_else(|| {
                                    if refresh && cache_path.is_some() && disk.is_none() {
                                        disk = cache_path.as_deref().and_then(ReaderCache::open);
                                        if disk.is_none() {
                                            return Err((Stage::Cache, WorkerError::Cache));
                                        }
                                    }
                                    let loaded = backend.load_book_with_metadata(&book_id, &emit);
                                    if let (Ok((b, c, _)), Some(db)) = (&loaded, &mut disk) {
                                        if !db.put_book(b, c) && refresh {
                                            return Err((Stage::Cache, WorkerError::Cache));
                                        }
                                    }
                                    loaded
                                })
                                .map(|(b, c, word_number)| {
                                    book = Some(b.clone());
                                    chapters = c.clone();
                                    WorkerEvent::BookLoaded {
                                        book: b,
                                        chapters: c,
                                        word_number,
                                    }
                                })
                        }
                        WorkerCommand::LoadChapter { book_id, item_id } => {
                            let index = chapters.iter().position(|c| c.item_id == item_id);
                            if book.as_ref().is_none_or(|b| b.book_id != book_id) || index.is_none()
                            {
                                Err((Stage::Chapter, WorkerError::InvalidSelection))
                            } else {
                                selected = index;
                                let stored =
                                    disk.as_ref().and_then(|db| db.chapter(&book_id, &item_id));
                                stored
                                    .map(Ok)
                                    .unwrap_or_else(|| {
                                        let loaded = if cached
                                            .as_ref()
                                            .is_some_and(|(b, i, _)| b == &book_id && i == &item_id)
                                        {
                                            Ok(cached.take().unwrap().2)
                                        } else {
                                            backend.load_chapter(&book_id, &item_id, &emit)
                                        };
                                        if let (Ok(text), Some(db)) = (&loaded, &mut disk) {
                                            db.put_chapter(&book_id, &item_id, text);
                                        }
                                        loaded
                                    })
                                    .map(|plaintext| WorkerEvent::ChapterLoaded {
                                        chapter: chapters[index.unwrap()].clone(),
                                        plaintext,
                                    })
                            }
                        }
                        _ => Err((Stage::Startup, WorkerError::InvalidSelection)),
                    };
                    emit(
                        result.unwrap_or_else(|(stage, message)| WorkerEvent::Failed {
                            stage,
                            message,
                        }),
                    );
                }
            })
            .ok();
        Self {
            commands: Some(commands),
            preloads: Some(preloads),
            downloads: Some(downloads),
            events,
            latest,
            thread,
        }
    }
    pub fn enqueue(&self, request: WorkerRequest) -> Result<(), WorkerError> {
        self.latest.store(request.generation, Ordering::Release);
        self.commands
            .as_ref()
            .ok_or(WorkerError::Unavailable)?
            .try_send(request)
            .map_err(|e| match e {
                TrySendError::Full(_) => WorkerError::Busy,
                TrySendError::Disconnected(_) => WorkerError::Unavailable,
            })
    }
    /// Best-effort idle-only work; never advances the foreground generation.
    pub fn preload(&self, generation: u64, book: String, item: String) {
        if let Some(tx) = &self.preloads {
            let _ = tx.try_send((generation, book, item));
        }
    }
    pub fn try_recv(&self) -> Result<WorkerResult, mpsc::TryRecvError> {
        self.events.try_recv()
    }
    /// Wait for and consume one result without polling or requiring a repaint callback.
    pub fn recv_timeout(
        &self,
        timeout: std::time::Duration,
    ) -> Result<WorkerResult, mpsc::RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }
    pub fn invalidate(&self, generation: u64) {
        self.latest.store(generation, Ordering::Release);
    }
}
impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.latest.store(u64::MAX, Ordering::Release);
        self.commands.take();
        // Drain while joining so a bounded event sender cannot deadlock teardown.
        if let Some(thread) = self.thread.take() {
            while !thread.is_finished() {
                while self.events.try_recv().is_ok() {}
                thread::sleep(std::time::Duration::from_millis(5));
            }
            let _ = thread.join();
        }
    }
}
pub fn adjacent(selected: Option<usize>, count: usize, direction: Direction) -> Option<usize> {
    let i = selected.filter(|i| *i < count)?;
    match direction {
        Direction::Previous => i.checked_sub(1),
        Direction::Next => i.checked_add(1).filter(|i| *i < count),
    }
}

type Outcome<T> = Result<T, (Stage, WorkerError)>;
trait Backend {
    fn rank(
        &mut self,
        _: u64,
        _: crate::rankings::RankKind,
        _: &dyn Fn(WorkerEvent),
    ) -> Outcome<crate::rankings::RankCell> {
        Err((Stage::Browse, WorkerError::Unavailable))
    }
    fn trends(&mut self, _: &dyn Fn(WorkerEvent)) -> Outcome<Vec<crate::search::TrendCell>> {
        Err((Stage::Trends, WorkerError::Unavailable))
    }
    fn search_more(
        &mut self,
        _: &str,
        _: usize,
        _: &str,
        _: &dyn Fn(WorkerEvent),
    ) -> Outcome<SearchPage> {
        Err((Stage::Search, WorkerError::Unavailable))
    }
    fn search(&mut self, _: &str, _: &dyn Fn(WorkerEvent)) -> Outcome<SearchPage> {
        Err((Stage::Search, WorkerError::Unavailable))
    }
    fn browse(&mut self, _: &BrowseQuery, _: &dyn Fn(WorkerEvent)) -> Outcome<BrowsePage> {
        Err((Stage::Browse, WorkerError::Unavailable))
    }
    fn load_book(
        &mut self,
        id: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<(Book, Vec<ChapterItem>)>;
    fn load_book_with_metadata(
        &mut self,
        id: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<(Book, Vec<ChapterItem>, Option<String>)> {
        self.load_book(id, progress).map(|(book, chapters)| (book, chapters, None))
    }
    fn load_chapter(
        &mut self,
        book: &str,
        item: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<String>;
}

struct LiveBackend {
    config: Result<RuntimeConfig, WorkerError>,
    session: Option<Session>,
    protocol: Option<ProtocolSession>,
    registration_attempted: bool,
    #[cfg(test)]
    protocol_transport: Option<Arc<dyn crate::novel_protocol::transport::Transport>>,
}
struct ProtocolSession {
    client: crate::novel_protocol::client::NovelClient,
    all_browse: crate::bookstore::AllBrowse,
}
#[cfg(test)]
struct SharedProtocolTransport(Arc<dyn crate::novel_protocol::transport::Transport>);
#[cfg(test)]
impl crate::novel_protocol::transport::Transport for SharedProtocolTransport {
    fn execute(
        &self,
        request: crate::novel_protocol::transport::PreparedRequest,
    ) -> Result<crate::novel_protocol::transport::WireResponse, crate::novel_protocol::ProtocolError>
    {
        self.0.execute(request)
    }
}
struct RuntimeConfig {
    root: PathBuf,
    signer: SignerConfig,
    wrapping: Option<WrappingKey>,
    ca: Option<Vec<u8>>,
    origin: Option<Url>,
}
struct Session {
    client: ApiClient,
    identity: DeviceIdentity,
    keys: KeyStore,
    all_browse: crate::bookstore::AllBrowse,
}
fn collect_browse_pages(
    query: &BrowseQuery,
    requests: &[BrowseQuery],
    mut fetch: impl FnMut(&BrowseQuery) -> Outcome<BrowsePage>,
    progress: &dyn Fn(WorkerEvent),
) -> Outcome<Vec<BrowsePage>> {
    let mut pages = Vec::new();
    for request in requests {
        let page = fetch(request)?;
        page.validate(request)
            .map_err(|error| (Stage::Browse, WorkerError::Api(error)))?;
        pages.push(page);
        progress(WorkerEvent::BrowsePartial {
            query: query.clone(),
            books: crate::bookstore::AllBrowse::preview(&pages),
            completed: pages.len(),
            total: requests.len(),
        });
    }
    Ok(pages)
}

#[cfg(test)]
mod progressive_browse_tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn final_partial_uses_the_original_interleaving_and_does_not_advance_token_until_commit() {
        let mut all = crate::bookstore::AllBrowse::default();
        let query = BrowseQuery::default();
        let requests = all.requests(&query).unwrap();
        let last = RefCell::new(Vec::new());
        let pages = collect_browse_pages(&query,&requests,|request| {
            let books = [request.category_id.to_string(),"9999".into()].into_iter().map(|id| serde_json::from_value(serde_json::json!({"book_id":id,"book_name":"分类小说","author":"作者","genre_type":"0"})).unwrap()).collect();
            Ok(BrowsePage {books,offset:8,has_more:true,sub_categories:Vec::new()})
        }, &|event| {
            if let WorkerEvent::BrowsePartial {books,..}=event { *last.borrow_mut()=books.into_iter().map(|item|item.book.book_id).collect(); }
        }).unwrap();
        assert!(
            all.requests(&BrowseQuery {
                offset: 1,
                ..query.clone()
            })
            .is_err()
        );
        let page = all.apply(&query, pages).unwrap();
        assert_eq!(
            *last.borrow(),
            page.books
                .iter()
                .map(|item| item.book.book_id.clone())
                .collect::<Vec<_>>()
        );
        let mut expected = requests
            .iter()
            .map(|request| request.category_id.to_string())
            .collect::<Vec<_>>();
        expected.push("9999".into());
        assert_eq!(*last.borrow(), expected);
        assert_eq!(
            all.requests(&BrowseQuery {
                offset: page.offset,
                ..query
            })
            .unwrap()
            .len(),
            requests.len()
        );
    }

    #[test]
    fn first_category_is_visible_before_second_returns_and_partial_work_does_not_commit_cursor() {
        let all = crate::bookstore::AllBrowse::default();
        let query = BrowseQuery::default();
        let requests = all.requests(&query).unwrap();
        let partials = RefCell::new(Vec::new());
        let mut fetched = 0;
        let result = collect_browse_pages(
            &query,
            &requests,
            |_| {
                fetched += 1;
                if fetched == 2 {
                    assert_eq!(
                        partials.borrow().len(),
                        1,
                        "first books must be visible before the next category finishes"
                    );
                    return Err((Stage::Browse, WorkerError::Unavailable));
                }
                Ok(BrowsePage { books:vec![serde_json::from_value(serde_json::json!({"book_id":"101","book_name":"首批","author":"作者","genre_type":"0"})).unwrap()], offset:8, has_more:true, sub_categories:Vec::new() })
            },
            &|event| {
                if let WorkerEvent::BrowsePartial {
                    query: returned,
                    books,
                    completed,
                    total,
                } = event
                {
                    assert_eq!(returned, query);
                    assert_eq!((completed, total), (1, requests.len()));
                    assert_eq!(books[0].book.book_id, "101");
                    partials.borrow_mut().push(books);
                }
            },
        );
        assert!(result.is_err());
        assert_eq!(all.requests(&query).unwrap(), requests);
        assert!(all.requests(&BrowseQuery { offset: 1, ..query }).is_err());
    }
}
impl LiveBackend {
    fn uses_protocol(&self) -> bool {
        !matches!(&self.config, Ok(config) if config.origin.is_some())
    }
    fn open_protocol_client(
        &self,
        root: &std::path::Path,
        ca: Option<&[u8]>,
    ) -> Outcome<crate::novel_protocol::client::NovelClient> {
        #[cfg(test)]
        if let Some(transport) = &self.protocol_transport {
            let _ = ca;
            return crate::novel_protocol::client::NovelClient::with_transport(
                root,
                Box::new(SharedProtocolTransport(transport.clone())),
            )
            .map_err(|e| (Stage::Startup, WorkerError::Novel(e)));
        }
        crate::novel_protocol::client::NovelClient::open_with_ca(root, ca)
            .map_err(|e| (Stage::Startup, WorkerError::Novel(e)))
    }
    fn protocol_session(&mut self, progress: &dyn Fn(WorkerEvent)) -> Outcome<&mut ProtocolSession> {
        let config = self.config.as_ref().map_err(|e| (Stage::Startup, *e))?;
        if self.protocol.is_none() {
            // A sibling avoids writing protocol state into the existing private identity directory.
            let name = config
                .root
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or((Stage::Startup, WorkerError::Config))?;
            let root = config.root.with_file_name(format!("{name}-novel-protocol"));
            let ca = config.ca.clone();
            let mut client = self.open_protocol_client(&root, ca.as_deref())?;
            progress(WorkerEvent::Progress {
                stage: Stage::Identity,
            });
            client
                .registered_identity()
                .map_err(|e| (Stage::Identity, WorkerError::Novel(e)))?;
            self.protocol = Some(ProtocolSession {
                client,
                all_browse: Default::default(),
            });
        }
        Ok(self.protocol.as_mut().unwrap())
    }
    fn protocol_failure(
        &mut self,
        stage: Stage,
        error: crate::novel_protocol::ProtocolError,
    ) -> (Stage, WorkerError) {
        if matches!(
            error,
            crate::novel_protocol::ProtocolError::IdentityMismatch
                | crate::novel_protocol::ProtocolError::PendingRegistration
        ) {
            self.protocol = None;
        }
        (stage, WorkerError::Novel(error))
    }
    fn protocol_target(
        &mut self,
        stage: Stage,
        progress: &dyn Fn(WorkerEvent),
        build: impl FnOnce(EndpointBuilder) -> Result<Url, ApiError>,
    ) -> Outcome<(String, Vec<(String, String)>)> {
        let session = self.protocol_session(progress)?;
        let (device_id, install_id) = match session.client.registered_identity() {
            Ok(ids) => ids,
            Err(e) => return Err(self.protocol_failure(stage, e)),
        };
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| (stage, WorkerError::Identity(IdentityError::Clock)))?
            .as_millis();
        let ticket_ms = u64::try_from(ms).map_err(|_| (stage, WorkerError::Config))?;
        let builder = EndpointBuilder::new(&device_id, &install_id, ticket_ms)
            .map_err(|e| (stage, WorkerError::Api(e)))?;
        let url = build(builder).map_err(|e| (stage, WorkerError::Api(e)))?;
        Ok(protocol_query_parts(&url))
    }
    fn protocol_get<T: serde::de::DeserializeOwned>(
        &mut self,
        stage: Stage,
        progress: &dyn Fn(WorkerEvent),
        build: impl FnOnce(EndpointBuilder) -> Result<Url, ApiError>,
    ) -> Outcome<T> {
        let (path, business) = self.protocol_target(stage, progress, build)?;
        match self
            .protocol
            .as_mut()
            .unwrap()
            .client
            .get_data(&path, business)
        {
            Ok(data) => Ok(data),
            Err(e) => Err(self.protocol_failure(stage, e)),
        }
    }
    fn load_protocol_chapter(
        &mut self,
        book: &str,
        item: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<String> {
        use crate::novel_protocol::{
            ProtocolError,
            reader::{ReaderError, decode_chapter},
        };
        let wrapping = self
            .config
            .as_ref()
            .map_err(|e| (Stage::Startup, *e))?
            .wrapping
            .as_ref()
            .map(|w| WrappingKey::new(*w.bytes()))
            .ok_or((Stage::Key, WorkerError::RegistrationRequired))?;
        progress(WorkerEvent::Progress {
            stage: Stage::Chapter,
        });
        let session = self.protocol_session(progress)?;
        let chapter = match session.client.chapter(book, item) {
            Ok(chapter) => chapter,
            Err(ProtocolError::KeyRegistrationRequired | ProtocolError::KeyVersionMismatch) => {
                progress(WorkerEvent::Progress { stage: Stage::Key });
                if let Err(e) = session.client.register_content_key(wrapping.bytes()) {
                    return Err(self.protocol_failure(Stage::Key, e));
                }
                match session.client.chapter(book, item) {
                    Ok(chapter) => chapter,
                    Err(e) => return Err(self.protocol_failure(Stage::Chapter, e)),
                }
            }
            Err(e) => return Err(self.protocol_failure(Stage::Chapter, e)),
        };
        let binding = match session.client.key_binding() {
            Ok(Some(binding)) => binding,
            Ok(None) => return Err((Stage::Key, WorkerError::KeyVersion)),
            Err(e) => return Err(self.protocol_failure(Stage::Key, e)),
        };
        progress(WorkerEvent::Progress {
            stage: Stage::Decrypt,
        });
        decode_chapter(&chapter, &binding, &wrapping).map_err(|error| {
            (
                Stage::Decrypt,
                match error {
                    ReaderError::Protocol(e) => WorkerError::Novel(e),
                    ReaderError::Crypto(e) => WorkerError::Crypto(e),
                },
            )
        })
    }
    fn register_once(
        &mut self,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<crate::model::RegisteredKey> {
        if self.registration_attempted {
            return Err((Stage::Key, WorkerError::KeyVersion));
        }
        progress(WorkerEvent::Progress { stage: Stage::Key });
        let wrapping = self
            .config
            .as_ref()
            .ok()
            .and_then(|c| c.wrapping.as_ref())
            .ok_or((Stage::Key, WorkerError::RegistrationRequired))?;
        self.registration_attempted = true;
        let session = self.session.as_mut().unwrap();
        match session.keys.register(&mut session.client, wrapping) {
            Ok(key) => Ok(key),
            Err(IdentityError::Api(error)) => Err(self.api_failure(Stage::Key, error)),
            Err(error) => Err((Stage::Key, WorkerError::Identity(error))),
        }
    }
    fn fetch_chapter(
        &mut self,
        book: &str,
        item: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<crate::api::ChapterResponse> {
        progress(WorkerEvent::Progress {
            stage: Stage::Chapter,
        });
        let session = self.session(progress)?;
        let url = endpoint(session)
            .and_then(|e| e.chapter_url(book, item, 0).map_err(WorkerError::Api))
            .map_err(|e| (Stage::Chapter, e))?;
        let url = self.reading_url(url);
        match self
            .session
            .as_mut()
            .unwrap()
            .client
            .get_json(url, http::HeaderMap::new())
        {
            Ok(chapter) => Ok(chapter),
            Err(error) => Err(self.api_failure(Stage::Chapter, error)),
        }
    }
    fn new(config: Result<RuntimeConfig, WorkerError>) -> Self {
        Self {
            config,
            session: None,
            protocol: None,
            registration_attempted: false,
            #[cfg(test)]
            protocol_transport: None,
        }
    }
    #[cfg(test)]
    fn with_protocol_transport(
        config: RuntimeConfig,
        transport: Arc<dyn crate::novel_protocol::transport::Transport>,
    ) -> Self {
        Self {
            protocol_transport: Some(transport),
            ..Self::new(Ok(config))
        }
    }
    fn from_environment() -> Self {
        Self::new(RuntimeConfig::from_environment())
    }
    fn session(&mut self, progress: &dyn Fn(WorkerEvent)) -> Outcome<&mut Session> {
        let config = self.config.as_ref().map_err(|e| (Stage::Startup, *e))?;
        if self.session.is_none() {
            progress(WorkerEvent::Progress {
                stage: Stage::Identity,
            });
            self.session = Some(config.connect().map_err(|e| (Stage::Identity, e))?);
        }
        Ok(self.session.as_mut().unwrap())
    }
    fn api_failure(&mut self, stage: Stage, error: ApiError) -> (Stage, WorkerError) {
        if matches!(error, ApiError::Signer(_) | ApiError::IdentityMismatch) {
            self.session = None;
        }
        (stage, WorkerError::Api(error))
    }
    fn reading_url(&self, observed: Url) -> Url {
        if let Ok(config) = &self.config
            && let Some(origin) = &config.origin
        {
            let mut url = origin.clone();
            url.set_path(observed.path());
            url.set_query(observed.query());
            url
        } else {
            observed
        }
    }
}
impl RuntimeConfig {
    fn from_environment() -> Result<Self, WorkerError> {
        let root = match std::env::var_os("HG_READER_DATA_DIR") {
            Some(path) => PathBuf::from(path),
            None => crate::library::data_root().ok_or(WorkerError::Config)?,
        };
        Self::from_sources(root, |key| std::env::var_os(key))
    }
    fn from_sources(
        root: PathBuf,
        environment: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> Result<Self, WorkerError> {
        if !root.is_absolute() {
            return Err(WorkerError::Config);
        }
        const PATHS: &[&str] = &[
            "HG_SIGNER_JAR",
            "HG_SIGNER_APK",
            "HG_SIGNER_LIBRARY",
            "HG_SIGNER_S4_CONSTANT",
            "HG_SIGNER_PREFIX_CONSTANT",
            "HG_SIGNER_LICENSE",
            "HG_WRAPPING_KEY_FILE",
            "HG_CA_CERT",
        ];
        let local: std::collections::BTreeMap<String, PathBuf> =
            match std::fs::File::open(root.join("runtime.json")) {
                Ok(_) => serde_json::from_slice(&read_external(root.join("runtime.json"), 65536)?)
                    .map_err(|_| WorkerError::Config)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
                Err(_) => return Err(WorkerError::Config),
            };
        if local
            .iter()
            .any(|(key, path)| !PATHS.contains(&key.as_str()) || !path.is_absolute())
        {
            return Err(WorkerError::Config);
        }
        let path = |key: &str| {
            environment(key).or_else(|| local.get(key).map(|p| p.as_os_str().to_owned()))
        };
        let mut signer = SignerConfig::default();
        for key in &PATHS[1..6] {
            if let Some(value) = path(key) {
                if !std::path::Path::new(&value).is_absolute() {
                    return Err(WorkerError::Config);
                }
                signer.env.insert((*key).into(), value);
            }
        }
        if let Some(jar) = path("HG_SIGNER_JAR") {
            if !std::path::Path::new(&jar).is_absolute() {
                return Err(WorkerError::Config);
            }
            signer.args = vec!["-jar".into(), jar];
        }
        let wrapping = path("HG_WRAPPING_KEY_FILE")
            .map(|path| {
                let bytes = read_external(PathBuf::from(path), 16)?;
                let bytes: [u8; 16] = bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| WorkerError::Config)?;
                Ok(WrappingKey::new(bytes))
            })
            .transpose()?;
        let ca = path("HG_CA_CERT")
            .map(|path| read_external(PathBuf::from(path), 1024 * 1024))
            .transpose()?;
        Ok(Self {
            root,
            signer,
            wrapping,
            ca,
            origin: None,
        })
    }
    fn client(
        &self,
        store: &IdentityStore,
    ) -> Result<(ApiClient, Option<DeviceIdentity>), WorkerError> {
        let mut config = SignerConfig {
            program: self.signer.program.clone(),
            args: self.signer.args.clone(),
            env: self.signer.env.clone(),
            request_timeout: self.signer.request_timeout,
            max_request_bytes: self.signer.max_request_bytes,
            max_response_bytes: self.signer.max_response_bytes,
            max_stderr_bytes: self.signer.max_stderr_bytes,
        };
        let identity = store
            .configure_signer(&mut config)
            .map_err(WorkerError::Store)?;
        let signer = Signer::start(config).map_err(|e| WorkerError::Api(ApiError::Signer(e)))?;
        let api = ApiConfig {
            root_certificate_pem: self.ca.clone(),
            ..ApiConfig::default()
        };
        let client = if let Some(origin) = &self.origin {
            ApiClient::with_registration_origins(signer, api, origin.clone(), origin.clone())
        } else {
            ApiClient::new(signer, api)
        }
        .map_err(WorkerError::Api)?;
        Ok((client, identity))
    }
    fn connect(&self) -> Result<Session, WorkerError> {
        let store = IdentityStore::new(&self.root).map_err(WorkerError::Store)?;
        let (mut client, identity) = self.client(&store)?;
        let identity = match identity {
            Some(id) => id,
            None => {
                let id = store
                    .load_or_register(&mut client)
                    .map_err(WorkerError::Identity)?;
                // Mandatory reap/lease release before initializing native with saved DID/IID.
                drop(client);
                client = self.client(&store)?.0;
                id
            }
        };
        let keys = KeyStore::new(&self.root, &identity).map_err(WorkerError::Store)?;
        Ok(Session {
            client,
            identity,
            keys,
            all_browse: Default::default(),
        })
    }
}
fn read_external(path: PathBuf, limit: usize) -> Result<Vec<u8>, WorkerError> {
    use std::io::Read;
    if !path.is_absolute() {
        return Err(WorkerError::Config);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| WorkerError::Config)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| WorkerError::Config)?;
    if bytes.len() > limit {
        return Err(WorkerError::Config);
    }
    Ok(bytes)
}
fn is_protocol_common_query_key(key: &str) -> bool {
    matches!(
        key,
        "aid"
            | "app_name"
            | "version_code"
            | "update_version_code"
            | "channel"
            | "device_platform"
            | "device_type"
            | "device_brand"
            | "os_api"
            | "os_version"
            | "host_abi"
            | "device_id"
            | "iid"
            | "ac"
            | "cdid"
            | "version_name"
            | "os"
            | "ssmix"
            | "language"
            | "manifest_version_code"
            | "resolution"
            | "dpi"
            | "dragon_device_type"
            | "pv_player"
            | "compliance_status"
            | "need_personal_recommend"
            | "player_so_load"
            | "is_android_pad_screen"
            | "openudid"
            | "ts"
            | "_rticket"
    )
}
fn protocol_query_parts(url: &Url) -> (String, Vec<(String, String)>) {
    let business = url
        .query_pairs()
        .filter(|(key, _)| !is_protocol_common_query_key(key))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    (url.path().to_owned(), business)
}
fn endpoint(session: &Session) -> Result<EndpointBuilder, WorkerError> {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| WorkerError::Identity(IdentityError::Clock))?
        .as_millis();
    EndpointBuilder::new(
        &session.identity.device_id,
        &session.identity.install_id,
        u64::try_from(ms).map_err(|_| WorkerError::Config)?,
    )
    .map_err(WorkerError::Api)
}
impl Backend for LiveBackend {
    fn rank(
        &mut self,
        category_id: u64,
        kind: crate::rankings::RankKind,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<crate::rankings::RankCell> {
        if !crate::bookstore::CATEGORIES
            .iter()
            .any(|(id, _)| *id == category_id)
        {
            return Err((Stage::Browse, WorkerError::Api(ApiError::InvalidRequest)));
        }
        progress(WorkerEvent::Progress {
            stage: Stage::Browse,
        });
        let value: serde_json::Value = if self.uses_protocol() {
            self.protocol_get(Stage::Browse, progress, |e| {
                e.category_cell_url(category_id, kind)
            })?
        } else {
            let session = self.session(progress)?;
            let url = endpoint(session)
                .and_then(|e| {
                    e.category_cell_url(category_id, kind)
                        .map_err(WorkerError::Api)
                })
                .map_err(|e| (Stage::Browse, e))?;
            let url = self.reading_url(url);
            self.session
                .as_mut()
                .unwrap()
                .client
                .get_json(url, http::HeaderMap::new())
                .map_err(|e| self.api_failure(Stage::Browse, e))?
        };
        crate::rankings::RankCell::parse(category_id, kind, value)
            .map_err(|e| (Stage::Browse, WorkerError::Api(e)))
    }
    fn trends(&mut self, progress: &dyn Fn(WorkerEvent)) -> Outcome<Vec<crate::search::TrendCell>> {
        progress(WorkerEvent::Progress {
            stage: Stage::Trends,
        });
        if self.uses_protocol() {
            return self.protocol_get(Stage::Trends, progress, |e| e.trends_url());
        }
        let session = self.session(progress)?;
        let url = endpoint(session)
            .and_then(|e| e.trends_url().map_err(WorkerError::Api))
            .map_err(|e| (Stage::Trends, e))?;
        let url = self.reading_url(url);
        match self
            .session
            .as_mut()
            .unwrap()
            .client
            .get_json(url, http::HeaderMap::new())
        {
            Ok(cells) => Ok(cells),
            Err(e) => Err(self.api_failure(Stage::Trends, e)),
        }
    }
    fn search(&mut self, query: &str, progress: &dyn Fn(WorkerEvent)) -> Outcome<SearchPage> {
        self.search_more(query, 0, "", progress)
    }
    fn search_more(
        &mut self,
        query: &str,
        offset: usize,
        search_id: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<SearchPage> {
        progress(WorkerEvent::Progress {
            stage: Stage::Search,
        });
        if self.uses_protocol() {
            return self.protocol_get(Stage::Search, progress, |e| {
                e.search_page_url(query, offset, search_id)
            });
        }
        let session = self.session(progress)?;
        let url = endpoint(session)
            .and_then(|e| {
                e.search_page_url(query, offset, search_id)
                    .map_err(WorkerError::Api)
            })
            .map_err(|e| (Stage::Search, e))?;
        let url = self.reading_url(url);
        match self
            .session
            .as_mut()
            .unwrap()
            .client
            .get_json(url, http::HeaderMap::new())
        {
            Ok(page) => Ok(page),
            Err(e) => Err(self.api_failure(Stage::Search, e)),
        }
    }
    fn browse(
        &mut self,
        query: &BrowseQuery,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<BrowsePage> {
        if self.uses_protocol() {
            if query.category_id == 0 {
                if let Some(page) = self.protocol_session(progress)?.all_browse.replay(query) {
                    return Ok(page);
                }
                let requests = self
                    .protocol_session(progress)?
                    .all_browse
                    .requests(query)
                    .map_err(|e| (Stage::Browse, WorkerError::Api(e)))?;
                let pages = collect_browse_pages(
                    query,
                    &requests,
                    |request| self.browse(request, progress),
                    progress,
                )?;
                return self
                    .protocol_session(progress)?
                    .all_browse
                    .apply(query, pages)
                    .map_err(|e| (Stage::Browse, WorkerError::Api(e)));
            }
            query
                .validate()
                .map_err(|e| (Stage::Browse, WorkerError::Api(e)))?;
            progress(WorkerEvent::Progress {
                stage: Stage::Browse,
            });
            let (path, business) =
                self.protocol_target(Stage::Browse, progress, |e| e.browse_url(query))?;
            let mut response = self
                .protocol
                .as_mut()
                .unwrap()
                .client
                .get_data(&path, business.clone());
            if matches!(
                response,
                Err(crate::novel_protocol::ProtocolError::Business(101116))
            ) {
                thread::sleep(std::time::Duration::from_millis(500));
                response = self
                    .protocol
                    .as_mut()
                    .unwrap()
                    .client
                    .get_data(&path, business);
            }
            let page: BrowsePage = match response {
                Ok(page) => page,
                Err(e) => return Err(self.protocol_failure(Stage::Browse, e)),
            };
            page.validate(query)
                .map_err(|e| (Stage::Browse, WorkerError::Api(e)))?;
            return Ok(page);
        }
        if query.category_id == 0 {
            if let Some(page) = self.session(progress)?.all_browse.replay(query) {
                return Ok(page);
            }
            let requests = self
                .session(progress)?
                .all_browse
                .requests(query)
                .map_err(|e| (Stage::Browse, WorkerError::Api(e)))?;
            let pages = collect_browse_pages(
                query,
                &requests,
                |request| self.browse(request, progress),
                progress,
            )?;
            return self
                .session
                .as_mut()
                .unwrap()
                .all_browse
                .apply(query, pages)
                .map_err(|e| (Stage::Browse, WorkerError::Api(e)));
        }
        query
            .validate()
            .map_err(|e| (Stage::Browse, WorkerError::Api(e)))?;
        progress(WorkerEvent::Progress {
            stage: Stage::Browse,
        });
        let session = self.session(progress)?;
        let url = endpoint(session)
            .and_then(|e| e.browse_url(query).map_err(WorkerError::Api))
            .map_err(|e| (Stage::Browse, e))?;
        let url = self.reading_url(url);
        let mut response = self
            .session
            .as_mut()
            .unwrap()
            .client
            .get_json(url.clone(), http::HeaderMap::new());
        // The same browse GET can transiently return 101116. Retry it once,
        // retaining the category and pagination cursor rather than losing a page.
        if matches!(response, Err(ApiError::Business { code: 101116 })) {
            thread::sleep(std::time::Duration::from_millis(500));
            response = self
                .session
                .as_mut()
                .unwrap()
                .client
                .get_json(url, http::HeaderMap::new());
        }
        let page: BrowsePage = match response {
            Ok(page) => page,
            Err(e) => return Err(self.api_failure(Stage::Browse, e)),
        };
        page.validate(query)
            .map_err(|e| (Stage::Browse, WorkerError::Api(e)))?;
        Ok(page)
    }
    fn load_book(
        &mut self,
        id: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<(Book, Vec<ChapterItem>)> {
        self.load_book_with_metadata(id, progress).map(|(book, chapters, _)| (book, chapters))
    }
    fn load_book_with_metadata(
        &mut self,
        id: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<(Book, Vec<ChapterItem>, Option<String>)> {
        if !crate::identity::positive_id(id) {
            return Err((Stage::Detail, WorkerError::InvalidSelection));
        }
        if self.uses_protocol() {
            progress(WorkerEvent::Progress {
                stage: Stage::Detail,
            });
            let detail: BookDetail =
                self.protocol_get(Stage::Detail, progress, |e| e.book_detail_url(id))?;
            if detail.book.book_id != id {
                return Err((Stage::Detail, WorkerError::Api(ApiError::InvalidShape)));
            }
            progress(WorkerEvent::Progress {
                stage: Stage::Catalog,
            });
            let catalog: CatalogPage =
                self.protocol_get(Stage::Catalog, progress, |e| e.catalog_url(id, None))?;
            if catalog.book.book_id != id {
                return Err((Stage::Catalog, WorkerError::Api(ApiError::InvalidShape)));
            }
            return Ok((detail.book, catalog.chapters, detail.word_number));
        }
        progress(WorkerEvent::Progress {
            stage: Stage::Detail,
        });
        let session = self.session(progress)?;
        let url = endpoint(session)
            .and_then(|e| e.book_detail_url(id).map_err(WorkerError::Api))
            .map_err(|e| (Stage::Detail, e))?;
        let url = self.reading_url(url);
        let detail: BookDetail = match self
            .session
            .as_mut()
            .unwrap()
            .client
            .get_json(url, http::HeaderMap::new())
        {
            Ok(d) => d,
            Err(e) => return Err(self.api_failure(Stage::Detail, e)),
        };
        if detail.book.book_id != id {
            return Err((Stage::Detail, WorkerError::Api(ApiError::InvalidShape)));
        }
        progress(WorkerEvent::Progress {
            stage: Stage::Catalog,
        });
        let session = self.session(progress)?;
        let url = endpoint(session)
            .and_then(|e| e.catalog_url(id, None).map_err(WorkerError::Api))
            .map_err(|e| (Stage::Catalog, e))?;
        let url = self.reading_url(url);
        let catalog: CatalogPage = match self
            .session
            .as_mut()
            .unwrap()
            .client
            .get_json(url, http::HeaderMap::new())
        {
            Ok(c) => c,
            Err(e) => return Err(self.api_failure(Stage::Catalog, e)),
        };
        if catalog.book.book_id != id {
            return Err((Stage::Catalog, WorkerError::Api(ApiError::InvalidShape)));
        }
        Ok((detail.book, catalog.chapters, detail.word_number))
    }
    fn load_chapter(
        &mut self,
        book: &str,
        item: &str,
        progress: &dyn Fn(WorkerEvent),
    ) -> Outcome<String> {
        // Keep the injected legacy transport used by offline tests; production chapter reads
        // use the pure Rust protocol and the existing decoder, without the old signer session.
        if self.uses_protocol() {
            return self.load_protocol_chapter(book, item, progress);
        }
        use crate::api::ChapterResponse;
        let encrypted = match self.fetch_chapter(book, item, progress)? {
            ChapterResponse::Encrypted(chapter) => chapter,
            ChapterResponse::RegistrationRequired => {
                let registered = self.register_once(progress)?;
                // Refresh a read only after a definitive persisted registration.
                // The challenge never supplies or substitutes a key version.
                match self.fetch_chapter(book, item, progress)? {
                    ChapterResponse::Encrypted(chapter) => {
                        if chapter.key_version != registered.key_version {
                            return Err((Stage::Key, WorkerError::KeyVersion));
                        }
                        chapter
                    }
                    ChapterResponse::RegistrationRequired => {
                        return Err((Stage::Key, WorkerError::KeyVersion));
                    }
                }
            }
        };
        progress(WorkerEvent::Progress { stage: Stage::Key });
        let session = self.session.as_mut().unwrap();
        let cached = session
            .keys
            .load(encrypted.key_version)
            .map_err(|e| (Stage::Key, WorkerError::Store(e)))?;
        let key = match cached {
            Some(key) => key,
            None => self.register_once(progress)?,
        };
        if key.key_version != encrypted.key_version {
            return Err((Stage::Key, WorkerError::KeyVersion));
        }
        let wrapping = self
            .config
            .as_ref()
            .ok()
            .and_then(|c| c.wrapping.as_ref())
            .ok_or((Stage::Key, WorkerError::RegistrationRequired))?;
        progress(WorkerEvent::Progress {
            stage: Stage::Decrypt,
        });
        decode(&encrypted, &key, wrapping).map_err(|e| (Stage::Decrypt, e))
    }
}
fn decode(
    encrypted: &EncryptedChapter,
    key: &crate::model::RegisteredKey,
    wrapping: &WrappingKey,
) -> Result<String, WorkerError> {
    if key.key_version != encrypted.key_version {
        return Err(WorkerError::KeyVersion);
    }
    let key = crypto::unwrap_legacy_key(key, wrapping).map_err(WorkerError::Crypto)?;
    let html = crypto::decrypt_chapter(&encrypted.content, &key, encrypted.compressed)
        .map_err(WorkerError::Crypto)?;
    crypto::html_to_readable(&html).map_err(WorkerError::Crypto)
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocking_receive_consumes_results_and_preserves_channel_errors() {
        let (commands, _requests) = mpsc::sync_channel(1);
        let (results, events) = mpsc::sync_channel(1);
        let worker = WorkerHandle::from_channels(commands, events);
        assert!(matches!(
            worker.recv_timeout(Duration::from_millis(1)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        assert!(
            results
                .send(WorkerResult {
                    generation: 7,
                    event: WorkerEvent::CacheCleared,
                })
                .is_ok()
        );
        let result = worker.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(result.generation, 7);
        assert!(matches!(result.event, WorkerEvent::CacheCleared));
        assert!(matches!(worker.try_recv(), Err(mpsc::TryRecvError::Empty)));
        drop(results);
        assert!(matches!(
            worker.recv_timeout(Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn book_loaded_carries_backend_word_count() {
        struct Source;
        impl Backend for Source {
            fn load_book(&mut self, id: &str, _: &dyn Fn(WorkerEvent)) -> Outcome<(Book, Vec<ChapterItem>)> {
                Ok((Book { book_id: id.into(), title: "书".into(), author: "作者".into() }, vec![]))
            }
            fn load_book_with_metadata(&mut self, id: &str, progress: &dyn Fn(WorkerEvent)) -> Outcome<(Book, Vec<ChapterItem>, Option<String>)> {
                let (book, chapters) = self.load_book(id, progress)?;
                Ok((book, chapters, Some("320000".into())))
            }
            fn load_chapter(&mut self, _: &str, _: &str, _: &dyn Fn(WorkerEvent)) -> Outcome<String> { Ok(String::new()) }
        }
        let worker = WorkerHandle::spawn_with_cache(|| Source, || {}, None);
        worker.enqueue(WorkerRequest { generation: 1, command: WorkerCommand::LoadBook { book_id: "100".into() }, retry_target: None }).unwrap();
        assert!(matches!(worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
            WorkerEvent::BookLoaded { word_number: Some(words), .. } if words == "320000"));
    }

    #[test]
    fn explicit_runtime_root_ignores_environment_data_directory_and_home() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("runtime.json"), b"not json").unwrap();
        let jar = dir.path().join("isolated-signer.jar");
        std::fs::write(
            dir.path().join("runtime.json"),
            serde_json::to_vec(&serde_json::json!({"HG_SIGNER_JAR": jar})).unwrap(),
        )
        .unwrap();
        let config = RuntimeConfig::from_sources(dir.path().to_owned(), |key| {
            matches!(key, "HG_READER_DATA_DIR" | "HOME")
                .then(|| other.path().as_os_str().to_owned())
        })
        .unwrap();
        assert_eq!(config.root, dir.path());
        assert_eq!(config.signer.args[1], jar.as_os_str());
    }

    #[test]
    fn refresh_does_not_report_success_when_old_disk_catalog_cannot_be_replaced() {
        struct Source;
        impl Backend for Source {
            fn load_book(
                &mut self,
                id: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<(Book, Vec<ChapterItem>)> {
                Ok((
                    Book {
                        book_id: id.into(),
                        title: "书".into(),
                        author: "作者".into(),
                    },
                    ["10", "11"]
                        .into_iter()
                        .map(|id| ChapterItem {
                            item_id: id.into(),
                            title: id.into(),
                            chapter_index: 0,
                        })
                        .collect(),
                ))
            }
            fn load_chapter(
                &mut self,
                _: &str,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<String> {
                Ok("正文".into())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reader-cache.sqlite");
        let book = Book {
            book_id: "100".into(),
            title: "旧书".into(),
            author: "作者".into(),
        };
        {
            let mut cache = ReaderCache::open(&path).unwrap();
            cache.put_book(
                &book,
                &[ChapterItem {
                    item_id: "10".into(),
                    title: "旧章".into(),
                    chapter_index: 0,
                }],
            );
        }
        {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch("CREATE TRIGGER deny_catalog BEFORE INSERT ON reading_v1 WHEN NEW.item = '' BEGIN SELECT RAISE(FAIL,'fixture write failed'); END;").unwrap();
        }
        let worker = WorkerHandle::spawn_with_cache(|| Source, || {}, Some(path.clone()));
        worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::RefreshBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(
            matches!(
                worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
                WorkerEvent::Failed {
                    stage: Stage::Cache,
                    ..
                }
            ),
            "failed cache publication must not report refreshed catalog success"
        );
        {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch("DROP TRIGGER deny_catalog;").unwrap();
        }
        worker
            .enqueue(WorkerRequest {
                generation: 2,
                command: WorkerCommand::RefreshBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(
            matches!(worker.recv_timeout(Duration::from_secs(3)).unwrap().event,WorkerEvent::BookLoaded{chapters,..} if chapters.len()==2)
        );

        // An unavailable handle can still hide an existing catalog. Make cache
        // initialization fail without dropping its old book row, then recover it.
        let blocked_path = dir.path().join("unopenable.sqlite");
        let db = rusqlite::Connection::open(&blocked_path).unwrap();
        db.execute_batch(
            "CREATE TABLE reading_v1(book TEXT,item TEXT,payload BLOB,PRIMARY KEY(book,item));",
        )
        .unwrap();
        let old = serde_json::to_vec(&(
            book,
            vec![ChapterItem {
                item_id: "10".into(),
                title: "旧章".into(),
                chapter_index: 0,
            }],
        ))
        .unwrap();
        db.execute("INSERT INTO reading_v1 VALUES ('100','',?1)", [old])
            .unwrap();
        drop(db);
        let worker = WorkerHandle::spawn_with_cache(|| Source, || {}, Some(blocked_path.clone()));
        worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::RefreshBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(
            matches!(
                worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
                WorkerEvent::Failed {
                    stage: Stage::Cache,
                    ..
                }
            ),
            "unavailable cache handle must not permit false refresh success"
        );
        {
            let db = rusqlite::Connection::open(&blocked_path).unwrap();
            db.execute_batch("ALTER TABLE reading_v1 ADD COLUMN touched INTEGER DEFAULT 0;")
                .unwrap();
        }
        worker
            .enqueue(WorkerRequest {
                generation: 2,
                command: WorkerCommand::RefreshBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(
            matches!(worker.recv_timeout(Duration::from_secs(3)).unwrap().event,WorkerEvent::BookLoaded{chapters,..} if chapters.len()==2)
        );
        assert_eq!(
            ReaderCache::open(&blocked_path)
                .unwrap()
                .book("100")
                .unwrap()
                .1
                .len(),
            2
        );
        worker
            .enqueue(WorkerRequest {
                generation: 3,
                command: WorkerCommand::LoadBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(
            matches!(worker.recv_timeout(Duration::from_secs(3)).unwrap().event,WorkerEvent::BookLoaded{chapters,..} if chapters.len()==2)
        );
    }

    #[test]
    fn clear_cache_reopens_repaired_database_handle_on_retry() {
        struct Inert;
        impl Backend for Inert {
            fn load_book(
                &mut self,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<(Book, Vec<ChapterItem>)> {
                Err((Stage::Detail, WorkerError::Unavailable))
            }
            fn load_chapter(
                &mut self,
                _: &str,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<String> {
                Err((Stage::Chapter, WorkerError::Unavailable))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let blocked_path = dir.path().join("unopenable-clear.sqlite");
        let db = rusqlite::Connection::open(&blocked_path).unwrap();
        db.execute_batch(
            "CREATE TABLE reading_v1(book TEXT,item TEXT,payload BLOB,PRIMARY KEY(book,item));
             INSERT INTO reading_v1 VALUES ('100','10',CAST('临时正文' AS BLOB));",
        )
        .unwrap();
        drop(db);

        let worker = WorkerHandle::spawn_with_cache(|| Inert, || {}, Some(blocked_path.clone()));
        worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::ClearCache,
                retry_target: None,
            })
            .unwrap();
        assert!(matches!(
            worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
            WorkerEvent::Failed {
                stage: Stage::Cache,
                ..
            }
        ));
        {
            let db = rusqlite::Connection::open(&blocked_path).unwrap();
            db.execute_batch("ALTER TABLE reading_v1 ADD COLUMN touched INTEGER DEFAULT 0;")
                .unwrap();
        }
        worker
            .enqueue(WorkerRequest {
                generation: 2,
                command: WorkerCommand::ClearCache,
                retry_target: None,
            })
            .unwrap();
        assert!(
            matches!(
                worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
                WorkerEvent::CacheCleared
            ),
            "repaired cache must reopen and clear on retry"
        );
        assert!(
            ReaderCache::open(&blocked_path)
                .unwrap()
                .chapter("100", "10")
                .is_none()
        );
    }

    #[test]
    fn directory_worker_reuses_original_cache_filename_without_runtime_connection() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("runtime.json"), b"not json").unwrap();
        let book = Book {
            book_id: "100".into(),
            title: "Isolated cache".into(),
            author: "Synthetic".into(),
        };
        let chapters = vec![ChapterItem {
            item_id: "10".into(),
            title: "First".into(),
            chapter_index: 0,
        }];
        {
            let mut cache = ReaderCache::open(&dir.path().join("reader-cache.sqlite")).unwrap();
            cache.put_book(&book, &chapters);
            cache.put_chapter("100", "10", "Isolated text");
        }
        let worker = WorkerHandle::start_in_directory(dir.path().to_owned());
        worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::LoadBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(matches!(
            worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
            WorkerEvent::BookLoaded { book, chapters, .. }
                if book.title == "Isolated cache" && chapters[0].item_id == "10"
        ));
        worker
            .enqueue(WorkerRequest {
                generation: 2,
                command: WorkerCommand::LoadChapter {
                    book_id: "100".into(),
                    item_id: "10".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(matches!(
            worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
            WorkerEvent::ChapterLoaded { plaintext, .. } if plaintext == "Isolated text"
        ));
    }

    #[test]
    fn directory_worker_invalid_root_reports_config_without_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("not-a-directory");
        std::fs::write(&root, b"synthetic sentinel").unwrap();
        let worker = WorkerHandle::start_in_directory(root.clone());
        worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::Search {
                    query: "synthetic".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(matches!(
            worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
            WorkerEvent::Progress {
                stage: Stage::Search
            }
        ));
        assert!(matches!(
            worker.recv_timeout(Duration::from_secs(3)).unwrap().event,
            WorkerEvent::Failed {
                stage: Stage::Startup,
                message: WorkerError::Config
            }
        ));
        let missing = dir.path().join("missing-directory");
        let missing_worker = WorkerHandle::start_in_directory(missing.clone());
        missing_worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::Search {
                    query: "synthetic".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(matches!(
            missing_worker
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .event,
            WorkerEvent::Progress {
                stage: Stage::Search
            }
        ));
        assert!(matches!(
            missing_worker
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .event,
            WorkerEvent::Failed {
                stage: Stage::Startup,
                message: WorkerError::Config
            }
        ));
        drop(missing_worker);
        assert!(!missing.exists());
        assert_eq!(std::fs::read(root).unwrap(), b"synthetic sentinel");
    }

    #[test]
    fn online_reading_survives_worker_restart_offline() {
        struct Source(bool);
        impl Backend for Source {
            fn load_book(
                &mut self,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<(Book, Vec<ChapterItem>)> {
                if !self.0 {
                    return Err((Stage::Detail, WorkerError::Unavailable));
                }
                Ok((
                    Book {
                        book_id: "100".into(),
                        title: "Synthetic".into(),
                        author: "Author".into(),
                    },
                    vec![ChapterItem {
                        item_id: "10".into(),
                        title: "First".into(),
                        chapter_index: 0,
                    }],
                ))
            }
            fn load_chapter(
                &mut self,
                _: &str,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<String> {
                if self.0 {
                    Ok("离线阅读".into())
                } else {
                    Err((Stage::Chapter, WorkerError::Unavailable))
                }
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reader-cache.sqlite");
        let start = |online, path: PathBuf| {
            WorkerHandle::spawn_with_cache(move || Source(online), || {}, Some(path))
        };
        for online in [true, false] {
            let worker = start(online, path.clone());
            let request = |generation, command| {
                worker
                    .enqueue(WorkerRequest {
                        generation,
                        command,
                        retry_target: None,
                    })
                    .unwrap();
                worker
                    .events
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap()
                    .event
            };
            assert!(
                matches!(request(1, WorkerCommand::LoadBook { book_id: "100".into() }),
                WorkerEvent::BookLoaded { book, chapters, .. } if book.title == "Synthetic" && chapters[0].item_id == "10"),
                "catalog unavailable (online={online})"
            );
            assert!(
                matches!(request(2, WorkerCommand::LoadChapter { book_id: "100".into(), item_id: "10".into() }),
                WorkerEvent::ChapterLoaded { plaintext, .. } if plaintext == "离线阅读"),
                "chapter unavailable (online={online})"
            );
            if !online {
                assert!(matches!(
                    request(
                        3,
                        WorkerCommand::RefreshBook {
                            book_id: "100".into()
                        }
                    ),
                    WorkerEvent::Failed {
                        stage: Stage::Detail,
                        ..
                    }
                ));
                assert!(matches!(
                    request(
                        4,
                        WorkerCommand::LoadBook {
                            book_id: "100".into()
                        }
                    ),
                    WorkerEvent::BookLoaded { .. }
                ));
                assert!(matches!(
                    request(5, WorkerCommand::ClearCache),
                    WorkerEvent::CacheCleared
                ));
                assert!(matches!(
                    request(
                        6,
                        WorkerCommand::LoadChapter {
                            book_id: "100".into(),
                            item_id: "10".into()
                        }
                    ),
                    WorkerEvent::Failed {
                        stage: Stage::Chapter,
                        message: WorkerError::Unavailable
                    }
                ));
                assert!(matches!(
                    request(
                        7,
                        WorkerCommand::LoadBook {
                            book_id: "100".into()
                        }
                    ),
                    WorkerEvent::Failed {
                        stage: Stage::Detail,
                        ..
                    }
                ));
            }
        }
    }

    #[test]
    fn idle_preload_is_reused_by_foreground_chapter() {
        struct CachedBackend(Arc<std::sync::atomic::AtomicUsize>);
        impl Backend for CachedBackend {
            fn load_book(
                &mut self,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<(Book, Vec<ChapterItem>)> {
                Ok((
                    Book {
                        book_id: "100".into(),
                        title: "Synthetic".into(),
                        author: "Author".into(),
                    },
                    vec![ChapterItem {
                        item_id: "10".into(),
                        title: "First".into(),
                        chapter_index: 0,
                    }],
                ))
            }
            fn load_chapter(
                &mut self,
                _: &str,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok("Synthetic text".into())
            }
        }
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = calls.clone();
        let worker = WorkerHandle::spawn(move || CachedBackend(counter), || {});
        worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::LoadBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        worker.events.recv_timeout(Duration::from_secs(3)).unwrap();
        worker.preload(1, "100".into(), "10".into());
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while calls.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        worker
            .enqueue(WorkerRequest {
                generation: 2,
                command: WorkerCommand::LoadChapter {
                    book_id: "100".into(),
                    item_id: "10".into(),
                },
                retry_target: None,
            })
            .unwrap();
        assert!(
            matches!(worker.events.recv_timeout(Duration::from_secs(3)).unwrap().event, WorkerEvent::ChapterLoaded { plaintext, .. } if plaintext == "Synthetic text")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
    use super::*;
    use crate::model::RegisteredKey;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        time::{Duration, Instant},
    };

    #[test]
    fn browse_dispatch_and_retry_preserve_the_requested_cursor() {
        struct BrowseBackend {
            ranking_attempts: usize,
        }
        impl Backend for BrowseBackend {
            fn rank(
                &mut self,
                category_id: u64,
                kind: crate::rankings::RankKind,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<crate::rankings::RankCell> {
                assert_eq!((category_id, kind), (7, crate::rankings::RankKind::NewBook));
                self.ranking_attempts += 1;
                if self.ranking_attempts == 1 {
                    return Err((Stage::Browse, WorkerError::Unavailable));
                }
                Ok(crate::rankings::RankCell {
                    category_id,
                    kind,
                    title: kind.label().into(),
                    description: String::new(),
                    total: 0,
                    books: vec![],
                })
            }
            fn browse(
                &mut self,
                query: &BrowseQuery,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<BrowsePage> {
                Ok(serde_json::from_value(serde_json::json!({
                    "book_info": [], "offset": query.offset, "has_more": false
                }))
                .unwrap())
            }
            fn load_book(
                &mut self,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<(Book, Vec<ChapterItem>)> {
                unreachable!()
            }
            fn load_chapter(
                &mut self,
                _: &str,
                _: &str,
                _: &dyn Fn(WorkerEvent),
            ) -> Outcome<String> {
                unreachable!()
            }
        }
        let worker = WorkerHandle::spawn(
            || BrowseBackend {
                ranking_attempts: 0,
            },
            || {},
        );
        for generation in 10..=11 {
            worker
                .enqueue(WorkerRequest {
                    generation,
                    command: if generation == 10 {
                        WorkerCommand::LoadRank {
                            category_id: 7,
                            kind: crate::rankings::RankKind::NewBook,
                        }
                    } else {
                        WorkerCommand::Retry
                    },
                    retry_target: Some(WorkerCommand::LoadRank {
                        category_id: 7,
                        kind: crate::rankings::RankKind::NewBook,
                    }),
                })
                .unwrap();
            let result = worker.events.recv_timeout(Duration::from_secs(2)).unwrap();
            if generation == 10 {
                assert!(matches!(
                    result.event,
                    WorkerEvent::Failed {
                        stage: Stage::Browse,
                        ..
                    }
                ));
            } else {
                assert!(
                    matches!(result.event, WorkerEvent::RankLoaded { cell } if cell.category_id == 7 && cell.kind == crate::rankings::RankKind::NewBook)
                );
            }
        }
        let query = BrowseQuery {
            offset: 8,
            ..Default::default()
        };
        for generation in 1..=2 {
            worker
                .enqueue(WorkerRequest {
                    generation,
                    command: if generation == 1 {
                        WorkerCommand::Browse {
                            query: query.clone(),
                        }
                    } else {
                        WorkerCommand::Retry
                    },
                    retry_target: Some(WorkerCommand::Browse {
                        query: query.clone(),
                    }),
                })
                .unwrap();
            let result = worker.events.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(
                matches!(result.event, WorkerEvent::BrowseLoaded { query: returned, page } if returned == query && page.offset == 8)
            );
        }
    }

    #[test]
    fn local_runtime_config_works_without_launch_environment() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("signer.jar");
        let apk = dir.path().join("reader.apk");
        std::fs::write(
            dir.path().join("runtime.json"),
            serde_json::to_vec(&serde_json::json!({
                "HG_SIGNER_JAR": jar,
                "HG_SIGNER_APK": apk,
            }))
            .unwrap(),
        )
        .unwrap();
        let config = RuntimeConfig::from_sources(dir.path().to_owned(), |_| None).unwrap();
        assert_eq!(
            config.signer.args,
            vec![std::ffi::OsString::from("-jar"), jar.into_os_string()]
        );
        assert_eq!(
            config.signer.env.get(std::ffi::OsStr::new("HG_SIGNER_APK")),
            Some(&apk.into_os_string())
        );
    }

    #[test]
    fn launch_environment_overrides_local_runtime_paths() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("runtime.json"),
            br#"{"HG_SIGNER_APK":"/local/reader.apk"}"#,
        )
        .unwrap();
        let config = RuntimeConfig::from_sources(dir.path().to_owned(), |key| {
            (key == "HG_SIGNER_APK").then(|| "/override/reader.apk".into())
        })
        .unwrap();
        assert_eq!(
            config.signer.env.get(std::ffi::OsStr::new("HG_SIGNER_APK")),
            Some(&std::ffi::OsString::from("/override/reader.apk"))
        );
    }

    #[test]
    fn malformed_or_relative_local_runtime_paths_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        for bytes in [
            b"not json".as_slice(),
            br#"{"HG_SIGNER_APK":"relative.apk"}"#,
            br#"{"HG_DEVICE_ID":"123"}"#,
        ] {
            std::fs::write(dir.path().join("runtime.json"), bytes).unwrap();
            assert!(matches!(
                RuntimeConfig::from_sources(dir.path().to_owned(), |_| None),
                Err(WorkerError::Config)
            ));
        }
    }

    fn runtime(root: &std::path::Path, origin: Url) -> RuntimeConfig {
        let signer = SignerConfig {
            program: "python3".into(),
            args: vec![
                "-u".into(),
                "-c".into(),
                r#"
import sys,json,os
for line in sys.stdin:
 r=json.loads(line)
 from urllib.parse import urlsplit,parse_qs
 q=parse_qs(urlsplit(r['url']).query)
 if 'device_id' in q:
  assert q['device_id']==[os.environ['HG_DEVICE_ID']]
  assert q['iid']==[os.environ['HG_INSTALL_ID']]
 print(json.dumps({'id':r['id'],'headers':{'x-test':'synthetic'}}),flush=True)
"#
                .into(),
            ],
            ..SignerConfig::default()
        };
        RuntimeConfig {
            root: root.to_owned(),
            signer,
            wrapping: Some(WrappingKey::new([7; 16])),
            ca: None,
            origin: Some(origin),
        }
    }
    fn server(responses: Vec<(&'static str, String)>) -> (Url, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let thread = thread::spawn(move || {
            for (path, body) in responses {
                let end = Instant::now() + Duration::from_secs(4);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < end, "local request deadline");
                            thread::sleep(Duration::from_millis(2));
                        }
                        _ => panic!("local accept failed"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(
                    line.split_whitespace().nth(1).unwrap().starts_with(path),
                    "incorrect endpoint"
                );
                let mut length = 0;
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
                let mut request = vec![0; length];
                reader.read_exact(&mut request).unwrap();
                drop(reader);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
            thread::sleep(Duration::from_millis(100));
            assert!(listener.accept().is_err(), "unexpected additional request");
        });
        (origin, thread)
    }
    fn identity() -> DeviceIdentity {
        DeviceIdentity {
            device_id: "12345".into(),
            install_id: "67890".into(),
            cdid: "synthetic".into(),
            client_id: "synthetic".into(),
            open_id: "synthetic".into(),
            registered_at: 1,
        }
    }
    fn ciphertext(raw: &[u8], key: [u8; 16]) -> String {
        use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
        use base64::{Engine, engine::general_purpose::STANDARD};
        let mut bytes = vec![3; 16];
        bytes.extend(
            cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &[3; 16])
                .unwrap()
                .encrypt_padded_vec_mut::<Pkcs7>(raw),
        );
        STANDARD.encode(bytes)
    }
    fn chapter(version: i64) -> String {
        serde_json::json!({"code":0,"message":"ok","data":{"content":ciphertext("<p>Readable 文字</p>".as_bytes(), [9;16]),"key_version":version,"compress_status":0,"crypt_status":0,"text_type":1}}).to_string()
    }
    #[test]
    fn browse_recovers_from_one_101116_without_losing_the_cursor() {
        for codes in [vec![101116, 0], vec![101116, 101116], vec![23]] {
            let temp = tempfile::tempdir().unwrap();
            IdentityStore::new(temp.path())
                .unwrap()
                .save(&identity())
                .unwrap();
            let responses = codes.iter().map(|code| {
                let body = if *code == 0 {
                    serde_json::json!({"code":0,"message":"ok","data":{"book_info":[],"offset":8,"has_more":false}})
                } else {
                    serde_json::json!({"code":code,"message":"synthetic","data":null})
                };
                ("/reading/bookapi/new_category/landing/v/", body.to_string())
            }).collect();
            let (origin, server) = server(responses);
            let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
            let result = backend.browse(
                &BrowseQuery {
                    category_id: 6,
                    offset: 8,
                    ..Default::default()
                },
                &|_| {},
            );
            drop(backend);
            server.join().unwrap();
            if codes.last() == Some(&0) {
                assert_eq!(result.unwrap().offset, 8);
            } else {
                assert!(
                    matches!(result, Err((Stage::Browse, WorkerError::Api(ApiError::Business { code }))) if code == *codes.last().unwrap())
                );
            }
        }
    }
    #[test]
    fn ranking_uses_verified_endpoint_and_rejects_mismatched_metadata() {
        use crate::rankings::RankKind;
        for (kind, algo, code, malformed) in [
            (RankKind::HighScore, 115, 0, false),
            (RankKind::NewBook, 108, 0, false),
            (RankKind::HighScore, 108, 0, false),
            (RankKind::HighScore, 115, 101116, false),
            (RankKind::HighScore, 115, 0, true),
        ] {
            let temp = tempfile::tempdir().unwrap();
            IdentityStore::new(temp.path())
                .unwrap()
                .save(&identity())
                .unwrap();
            let mut body = serde_json::json!({"code":code,"message":"ok","data":{
                "rank_category_id":7,"rank_algo_type":algo,
                "cell_data":{"algo_type":algo,"cell_name":"高分榜","cell_abstract":"红果分类排名","rank_list_book_num":30,
                "atom_data":[{"book_data":{"book_id":"202","book_name":"第二本","author":"作者","genre_type":"0"}}, {"book_data":{"book_id":"999","book_name":"音频","author":"作者","genre_type":"3"}}, {"book_data":{"book_id":"101","book_name":"第一本","author":"作者","genre_type":"0"}}]}
            }});
            if malformed {
                body["data"]["cell_data"]["atom_data"] = serde_json::Value::Null;
            }
            let (origin, server) = server(vec![(
                "/reading/bookapi/new_category/cell/v/",
                body.to_string(),
            )]);
            let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
            assert!(matches!(
                backend.rank(0, RankKind::HighScore, &|_| {}),
                Err((Stage::Browse, WorkerError::Api(ApiError::InvalidRequest)))
            ));
            let result = backend.rank(7, kind, &|_| {});
            if code != 0 {
                assert!(matches!(
                    result,
                    Err((
                        Stage::Browse,
                        WorkerError::Api(ApiError::Business { code: 101116 })
                    ))
                ));
            } else if kind.wire_value() == algo && !malformed {
                let cell = result.expect("verified ranking must load");
                assert_eq!(
                    cell.books
                        .iter()
                        .map(|b| b.book.book_id.as_str())
                        .collect::<Vec<_>>(),
                    ["202", "101"]
                );
                assert_eq!((cell.title.as_str(), cell.total), ("高分榜", 30));
            } else {
                assert!(matches!(
                    result,
                    Err((Stage::Browse, WorkerError::Api(ApiError::InvalidShape)))
                ));
            }
            drop(backend);
            server.join().unwrap();
        }
    }
    #[test]
    fn second_text_type_uses_cached_exact_key_without_registration() {
        let temp = tempfile::tempdir().unwrap();
        IdentityStore::new(temp.path())
            .unwrap()
            .save(&identity())
            .unwrap();
        KeyStore::new(temp.path(), &identity())
            .unwrap()
            .save(&RegisteredKey {
                legacy_key: ciphertext(&[9; 16], [7; 16]),
                key_version: 42,
                key_register_ts: None,
            })
            .unwrap();
        let mut response: serde_json::Value = serde_json::from_str(&chapter(42)).unwrap();
        response["data"]["text_type"] = 2.into();
        let (origin, server) = server(vec![("/reading/reader/full/v/", response.to_string())]);
        let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
        let result = backend.load_chapter("100", "10", &|_| {});
        drop(backend);
        server.join().unwrap();
        assert_eq!(result.unwrap(), "Readable 文字");
    }
    #[test]
    fn bootstrap_is_reaped_then_saved_identity_and_state_lease_are_reused() {
        let temp = tempfile::tempdir().unwrap();
        let (origin, server) = server(vec![("/service/2/device_register/", r#"{"device_id":12345,"install_id":67890,"device_id_str":"12345","install_id_str":"67890"}"#.into())]);
        let config = runtime(temp.path(), origin);
        let session = config.connect().unwrap();
        assert!(session.identity.device_id == "12345" && session.identity.install_id == "67890");
        let saved = session.identity.clone();
        assert!(matches!(
            config.connect(),
            Err(WorkerError::Api(ApiError::Signer(
                crate::signer::SignerError::StateBusy
            )))
        ));
        drop(session);
        let again = config.connect().unwrap();
        assert_eq!(again.identity, saved);
        drop(again);
        server.join().unwrap();
    }
    #[test]
    fn chapter_uses_exact_cached_version_then_decrypts_and_missing_version_posts_once() {
        let temp = tempfile::tempdir().unwrap();
        IdentityStore::new(temp.path())
            .unwrap()
            .save(&identity())
            .unwrap();
        let registered = RegisteredKey {
            legacy_key: ciphertext(&[9; 16], [7; 16]),
            key_version: 42,
            key_register_ts: None,
        };
        KeyStore::new(temp.path(), &identity())
            .unwrap()
            .save(&registered)
            .unwrap();
        let (origin, server) = server(vec![
            ("/reading/reader/full/v/", chapter(42)),
            ("/reading/reader/full/v/", chapter(43)),
            ("/reading/crypt/registerkey", serde_json::json!({"code":0,"message":"ok","data":{"key":registered.legacy_key,"keyver":44}}).to_string()),
            ("/reading/reader/full/v/", chapter(43)),
        ]);
        let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).unwrap(),
            "Readable 文字"
        );
        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).unwrap_err(),
            (Stage::Key, WorkerError::KeyVersion)
        );
        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).unwrap_err(),
            (Stage::Key, WorkerError::KeyVersion)
        );
        drop(backend);
        server.join().unwrap();
    }
    #[test]
    fn version_mismatch_precedes_crypto_and_diagnostics_are_fixed() {
        let encrypted = EncryptedChapter {
            content: "raw-secret-invalid".into(),
            compressed: false,
            key_version: 42,
        };
        let key = RegisteredKey {
            legacy_key: "raw-secret-invalid".into(),
            key_version: 41,
            key_register_ts: None,
        };
        assert_eq!(
            decode(&encrypted, &key, &WrappingKey::new([7; 16])),
            Err(WorkerError::KeyVersion)
        );
        assert!(
            !WorkerError::Api(ApiError::InvalidJson)
                .to_string()
                .contains("raw-secret")
        );
    }
    struct SlowBackend {
        entered: SyncSender<()>,
        resume: Receiver<()>,
    }
    impl Backend for SlowBackend {
        fn load_book(
            &mut self,
            id: &str,
            _: &dyn Fn(WorkerEvent),
        ) -> Outcome<(Book, Vec<ChapterItem>)> {
            if id == "100" {
                self.entered.send(()).unwrap();
                self.resume.recv_timeout(Duration::from_secs(3)).unwrap();
            }
            Ok((
                Book {
                    book_id: id.into(),
                    title: "Synthetic".into(),
                    author: "Author".into(),
                },
                vec![],
            ))
        }
        fn load_chapter(&mut self, _: &str, _: &str, _: &dyn Fn(WorkerEvent)) -> Outcome<String> {
            unreachable!()
        }
    }
    #[test]
    fn queued_retry_keeps_explicit_target_and_suppresses_inflight_stale_results() {
        let (entered, wait) = mpsc::sync_channel(1);
        let (resume, release) = mpsc::sync_channel(1);
        let worker = WorkerHandle::spawn(
            move || SlowBackend {
                entered,
                resume: release,
            },
            || {},
        );
        worker
            .enqueue(WorkerRequest {
                generation: 1,
                command: WorkerCommand::LoadBook {
                    book_id: "100".into(),
                },
                retry_target: None,
            })
            .unwrap();
        wait.recv_timeout(Duration::from_secs(3)).unwrap();
        let target = WorkerCommand::LoadBook {
            book_id: "200".into(),
        };
        worker
            .enqueue(WorkerRequest {
                generation: 2,
                command: target.clone(),
                retry_target: None,
            })
            .unwrap();
        worker
            .enqueue(WorkerRequest {
                generation: 3,
                command: WorkerCommand::Retry,
                retry_target: Some(target),
            })
            .unwrap();
        resume.send(()).unwrap();
        let event = worker.events.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(event.generation, 3);
        assert!(
            matches!(event.event, WorkerEvent::BookLoaded { book, .. } if book.book_id == "200")
        );
        assert!(worker.events.try_recv().is_err());
    }
    #[test]
    fn duplicate_catalog_reaches_terminal_ui_failure() {
        catalog_admission_ui_failure(serde_json::json!({
            "item_data_list":[
                {"item_id":"SYNTHETIC_PRIVATE", "title":"First"},
                {"item_id":"SYNTHETIC_PRIVATE", "title":"Later"}
            ]
        }));
    }
    #[test]
    fn partial_catalog_reaches_terminal_ui_failure() {
        catalog_admission_ui_failure(serde_json::json!({
            "next_cursor":"SYNTHETIC_PRIVATE"
        }));
    }
    // Real parser -> ApiClient -> LiveBackend -> worker -> ReaderApp. Only the
    // remote service/native signer are replaced by bounded synthetic fixtures.
    fn catalog_admission_ui_failure(extra: serde_json::Value) {
        let temp = tempfile::tempdir().unwrap();
        IdentityStore::new(temp.path())
            .unwrap()
            .save(&identity())
            .unwrap();
        let mut data = serde_json::json!({
            "book_info":{"book_id":"100", "book_name":"Title", "author":"Author"},
            "item_data_list":[{"item_id":"10", "title":"First"}]
        });
        data.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let (origin, server) = server(vec![
            ("/reading/bookapi/detail/v/", r#"{"code":0,"message":"ok","data":{"book_id":"100","book_name":"Title","author":"Author"}}"#.into()),
            ("/reading/bookapi/directory/all_items/v/", serde_json::json!({"code":0,"message":"SYNTHETIC_PRIVATE","data":data}).to_string()),
        ]);
        let config = runtime(temp.path(), origin);
        let worker = WorkerHandle::spawn(
            move || LiveBackend::new(Ok(config)),
            || {},
        );
        let mut app = crate::app::ReaderApp::new(worker);
        app.book_id_input = "100".into();
        app.load_book();
        let deadline = Instant::now() + Duration::from_secs(4);
        while app.loading.is_some() {
            assert!(
                Instant::now() < deadline,
                "catalog must reach terminal UI state"
            );
            app.poll();
            thread::sleep(Duration::from_millis(2));
        }
        // Keep server cleanup ahead of assertions even on the pre-fix RED path.
        let error = app.error.clone();
        let no_content =
            app.book.is_none() && app.chapters().is_empty() && app.plaintext.is_empty();
        let loading = app.loading;
        drop(app);
        server.join().unwrap();
        assert_eq!(loading, None);
        assert_eq!(
            error.as_deref(),
            Some("Loading chapters: response has an invalid shape")
        );
        assert!(no_content, "rejected catalog must not become selectable");
    }

    #[test]
    fn book_detail_catalog_are_serialized_and_wrong_catalog_book_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        IdentityStore::new(temp.path())
            .unwrap()
            .save(&identity())
            .unwrap();
        let detail = r#"{"code":0,"message":"ok","data":{"book_id":"100","book_name":"Title","author":"Author"}}"#.to_owned();
        let catalog = |id| {
            serde_json::json!({"code":0,"message":"ok","data":{"book_info":{"book_id":id,"book_name":"Title","author":"Author"},"item_data_list":[{"item_id":"10","title":"First"},{"item_id":"11","title":"Second"}]}}).to_string()
        };
        let (origin, server) = server(vec![
            ("/reading/bookapi/detail/v/", detail.clone()),
            ("/reading/bookapi/directory/all_items/v/", catalog("100")),
            ("/reading/bookapi/detail/v/", detail),
            ("/reading/bookapi/directory/all_items/v/", catalog("200")),
        ]);
        let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
        let (book, items) = backend.load_book("100", &|_| {}).unwrap();
        assert_eq!(book.book_id, "100");
        assert_eq!(
            items.iter().map(|c| c.item_id.as_str()).collect::<Vec<_>>(),
            ["10", "11"]
        );
        assert_eq!(
            backend.load_book("100", &|_| {}).unwrap_err(),
            (Stage::Catalog, WorkerError::Api(ApiError::InvalidShape))
        );
        drop(backend);
        server.join().unwrap();
    }
    #[test]
    fn uncertain_key_registration_retry_never_sends_a_second_post() {
        let temp = tempfile::tempdir().unwrap();
        IdentityStore::new(temp.path())
            .unwrap()
            .save(&identity())
            .unwrap();
        let (origin, server) = server(vec![
            ("/reading/reader/full/v/", chapter(42)),
            (
                "/reading/crypt/registerkey",
                r#"{"code":23,"message":"secret untrusted error","data":{}}"#.into(),
            ),
            ("/reading/reader/full/v/", chapter(42)),
        ]);
        let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).unwrap_err(),
            (
                Stage::Key,
                WorkerError::Api(ApiError::Business { code: 23 })
            )
        );
        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).unwrap_err(),
            (Stage::Key, WorkerError::KeyVersion)
        );
        assert!(
            temp.path()
                .join("keys/12345-67890/registration-pending.json")
                .exists()
        );
        drop(backend);
        server.join().unwrap();
    }
    #[test]
    fn malformed_retry_returns_typed_failure_and_worker_remains_usable() {
        let (entered, _) = mpsc::sync_channel(1);
        let (_, resume) = mpsc::sync_channel(1);
        let worker = WorkerHandle::spawn(move || SlowBackend { entered, resume }, || {});
        for (generation, target) in [
            (1, None),
            (2, Some(WorkerCommand::Retry)),
            (
                3,
                Some(WorkerCommand::LoadAdjacentChapter {
                    direction: Direction::Next,
                }),
            ),
        ] {
            worker
                .enqueue(WorkerRequest {
                    generation,
                    command: WorkerCommand::Retry,
                    retry_target: target,
                })
                .unwrap();
            let event = worker
                .events
                .recv_timeout(Duration::from_secs(2))
                .expect("worker must return a typed error");
            assert_eq!(event.generation, generation);
            assert!(matches!(
                event.event,
                WorkerEvent::Failed {
                    message: WorkerError::InvalidSelection,
                    ..
                }
            ));
        }
        worker
            .enqueue(WorkerRequest {
                generation: 4,
                command: WorkerCommand::LoadBook {
                    book_id: "200".into(),
                },
                retry_target: None,
            })
            .unwrap();
        let event = worker.events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            matches!(event.event, WorkerEvent::BookLoaded { book, .. } if book.book_id == "200")
        );
    }
    #[test]
    fn registration_required_chapter_registers_once_then_requires_exact_version() {
        let temp = tempfile::tempdir().unwrap();
        IdentityStore::new(temp.path())
            .unwrap()
            .save(&identity())
            .unwrap();
        let key = ciphertext(&[9; 16], [7; 16]);
        let challenge = r#"{"code":0,"message":"ok","data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"blocked"}}"#.to_owned();
        let (origin, server) = server(vec![
            ("/reading/reader/full/v/", challenge.clone()),
            (
                "/reading/crypt/registerkey",
                serde_json::json!({"code":0,"message":"ok","data":{"key":key,"keyver":42}})
                    .to_string(),
            ),
            ("/reading/reader/full/v/", chapter(42)),
            ("/reading/reader/full/v/", challenge),
        ]);
        let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).unwrap(),
            "Readable 文字"
        );
        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).unwrap_err(),
            (Stage::Key, WorkerError::KeyVersion)
        );
        drop(backend);
        server.join().unwrap();
    }
    #[test]
    fn registration_challenge_shape_is_strict_and_never_treated_as_ciphertext() {
        for data in [
            serde_json::json!({"crypt_status":2,"compress_status":1,"text_type":1,"content":"blocked"}),
            serde_json::json!({"crypt_status":2,"compress_status":0,"text_type":1,"content":"blocked","key_version":42}),
            serde_json::json!({"crypt_status":3,"compress_status":0,"text_type":1,"content":"blocked"}),
        ] {
            let result: Result<crate::api::ChapterResponse, _> = serde_json::from_value(data);
            assert!(result.is_err());
        }
    }
    #[test]
    fn challenge_registration_version_must_match_refresh_even_if_old_key_is_cached() {
        let temp = tempfile::tempdir().unwrap();
        IdentityStore::new(temp.path())
            .unwrap()
            .save(&identity())
            .unwrap();
        let key = ciphertext(&[9; 16], [7; 16]);
        KeyStore::new(temp.path(), &identity())
            .unwrap()
            .save(&crate::model::RegisteredKey {
                legacy_key: key.clone(),
                key_version: 43,
                key_register_ts: None,
            })
            .unwrap();
        let (origin,server)=server(vec![
            ("/reading/reader/full/v/",r#"{"code":0,"message":"ok","data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"blocked"}}"#.into()),
            ("/reading/crypt/registerkey",serde_json::json!({"code":0,"message":"ok","data":{"key":key,"keyver":42}}).to_string()),
            ("/reading/reader/full/v/",chapter(43)),
        ]);
        let mut backend = LiveBackend::new(Ok(runtime(temp.path(), origin)));
        let result = backend.load_chapter("100", "10", &|_| {});
        drop(backend);
        server.join().unwrap();
        assert_eq!(result, Err((Stage::Key, WorkerError::KeyVersion)));
    }

    #[test]
    fn live_backend_routes_all_production_operations_through_novel_protocol() {
        use crate::novel_protocol::{
            ProtocolError,
            transport::{PreparedRequest, Transport, WireResponse},
        };
        use crate::rankings::RankKind;
        use std::{collections::VecDeque, sync::Mutex};

        struct ScriptedProtocolTransport {
            calls: Mutex<Vec<PreparedRequest>>,
            replies: Mutex<VecDeque<WireResponse>>,
        }
        impl Transport for ScriptedProtocolTransport {
            fn execute(&self, request: PreparedRequest) -> Result<WireResponse, ProtocolError> {
                request.validate()?;
                let url = Url::parse(&request.url).unwrap();
                let mut seen = std::collections::HashSet::new();
                for (k, _) in url.query_pairs() {
                    assert!(
                        seen.insert(k.into_owned()),
                        "duplicate query key in protocol request: {}",
                        request.url
                    );
                }
                self.calls.lock().unwrap().push(request);
                Ok(self
                    .replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("scripted protocol reply"))
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let data_dir = temp.path().canonicalize().unwrap().join("reader-data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let key_path = data_dir.join("wrapping.key");
        std::fs::write(&key_path, [7u8; 16]).unwrap();
        // Legacy HG_SIGNER_* keys in runtime.json must still parse cleanly and never spawn Java.
        std::fs::write(
            data_dir.join("runtime.json"),
            serde_json::to_vec(&serde_json::json!({
                "HG_SIGNER_JAR": data_dir.join("missing-legacy-signer.jar"),
                "HG_SIGNER_APK": data_dir.join("missing-legacy-reader.apk"),
                "HG_WRAPPING_KEY_FILE": key_path,
            }))
            .unwrap(),
        )
        .unwrap();
        let config = RuntimeConfig::from_sources(data_dir.clone(), |_| None).unwrap();
        assert!(config.origin.is_none());

        let wrapped_key = ciphertext(&[9; 16], [7; 16]);
        let mut replies = VecDeque::from([
            // 1. Guest device_register on first connect
            WireResponse {
                status: 200,
                body: br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#
                    .to_vec(),
                set_cookie: vec![
                    "ttreq=SYNTHETIC_TICKET; Path=/".into(),
                    "store-region=cn; Path=/".into(),
                    "store-region-src=did; Path=/".into(),
                ],
            },
            // 2. Rank cell GET
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {
                        "rank_category_id": 7,
                        "rank_algo_type": 115,
                        "cell_data": {
                            "algo_type": 115,
                            "cell_name": "高分榜",
                            "cell_abstract": "分类排名",
                            "rank_list_book_num": 12,
                            "atom_data": [
                                {"book_data": {"book_id": "101", "book_name": "第一本", "author": "作者", "genre_type": "0"}}
                            ]
                        }
                    }
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            // 3. Trends GET (JSON array data!)
            WireResponse {
                status: 200,
                body: r#"{"code":0,"data":[{"cell_name":"热搜榜","search_tag_data":[{"tag_title":"修仙传","tag_attached":"9.9万"}]}]}"#
                    .as_bytes()
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            // 4. Search GET
            WireResponse {
                status: 200,
                body: r#"{"code":0,"data":{"search_result":[{"book_id":"100","book_name":"修仙传","author":"作者","genre_type":"0"}],"has_more":1,"search_id":"sid-1"}}"#
                    .as_bytes()
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            // 5. SearchMore GET
            WireResponse {
                status: 200,
                body: r#"{"code":0,"data":{"search_result":[{"book_id":"101","book_name":"续集","author":"作者","genre_type":"0"}],"has_more":0,"search_id":"sid-2"}}"#
                    .as_bytes()
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            // 6-7. Single-category browse transient 101116 -> retry succeeds
            WireResponse {
                status: 200,
                body: br#"{"code":101116,"message":"transient","data":null}"#.to_vec(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: r#"{"code":0,"data":{"book_info":[{"book_id":"100","book_name":"书城书","author":"作者","genre_type":"0"}],"offset":16,"has_more":false}}"#
                    .as_bytes()
                    .to_vec(),
                set_cookie: Vec::new(),
            },
        ]);
        // 8.. AllBrowse (category_id == 0) page 1 + page 2 continuation (then replayed from cache)
        let all_requests = crate::bookstore::AllBrowse::default()
            .requests(&BrowseQuery::default())
            .unwrap();
        for (idx, req) in all_requests.iter().enumerate() {
            replies.push_back(WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {
                        "book_info": [{"book_id": req.category_id.to_string(), "book_name": "全部分类书", "author": "作者", "genre_type": "0"}],
                        "offset": 8,
                        "has_more": idx == 0
                    }
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            });
        }
        // Page 2 continuation has only category 0's active category (all_requests[0])
        replies.push_back(WireResponse {
            status: 200,
            body: serde_json::to_vec(&serde_json::json!({
                "code": 0,
                "data": {
                    "book_info": [{"book_id": "999", "book_name": "续页书", "author": "作者", "genre_type": "0"}],
                    "offset": 16,
                    "has_more": false
                }
            }))
            .unwrap(),
            set_cookie: Vec::new(),
        });
        // Book detail + catalog (with word_number)
        replies.extend([
            WireResponse {
                status: 200,
                body: r#"{"code":0,"data":{"book_id":"100","book_name":"修仙传","author":"作者","word_number":"320000"}}"#
                    .as_bytes()
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: r#"{"code":0,"data":{"book_info":{"book_id":"100","book_name":"修仙传","author":"作者"},"item_data_list":[{"item_id":"10","title":"第一章"},{"item_id":"11","title":"第二章"}]}}"#
                    .as_bytes()
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            // Chapter 10: challenge -> registerkey -> decrypted chapter
            WireResponse {
                status: 200,
                body: br#"{"code":0,"data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"blocked"}}"#
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {"key": wrapped_key, "keyver": 42}
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: chapter(42).into_bytes(),
                set_cookie: Vec::new(),
            },
            // Chapter 11: reuses persistent session & registered key without re-registering!
            WireResponse {
                status: 200,
                body: chapter(42).into_bytes(),
                set_cookie: Vec::new(),
            },
            // Reconnect after PendingRegistration reset -> Trends GET
            WireResponse {
                status: 200,
                body: r#"{"code":0,"data":[{"cell_name":"热搜榜","search_tag_data":[{"tag_title":"重连成功","tag_attached":"1.0万"}]}]}"#
                    .as_bytes()
                    .to_vec(),
                set_cookie: Vec::new(),
            },
        ]);

        let transport = Arc::new(ScriptedProtocolTransport {
            calls: Mutex::new(Vec::new()),
            replies: Mutex::new(replies),
        });
        let transport_dyn: Arc<dyn Transport> = transport.clone();
        let mut backend = LiveBackend::with_protocol_transport(config, transport_dyn);

        assert!(matches!(
            backend.rank(0, RankKind::HighScore, &|_| {}),
            Err((Stage::Browse, WorkerError::Api(ApiError::InvalidRequest)))
        ));
        let stages = Mutex::new(Vec::new());
        let record_stage = |event: WorkerEvent| {
            if let WorkerEvent::Progress { stage } = event {
                stages.lock().unwrap().push(stage);
            }
        };
        let rank = match backend.rank(7, RankKind::HighScore, &record_stage) {
            Ok(cell) => cell,
            Err((stage, err)) => panic!("pure-Rust rank failed at {stage:?}: {err:?}"),
        };
        assert_eq!(rank.title, "高分榜");
        assert_eq!(rank.books[0].book.book_id, "101");
        assert_eq!(
            *stages.lock().unwrap(),
            vec![Stage::Browse, Stage::Identity],
            "first connect must emit Stage::Identity"
        );

        stages.lock().unwrap().clear();
        let trends = backend.trends(&record_stage).expect("pure-Rust trends");
        assert_eq!(trends[0].title, "热搜榜");
        assert_eq!(
            *stages.lock().unwrap(),
            vec![Stage::Trends],
            "subsequent requests reuse persistent protocol session without re-emitting Identity"
        );

        let search_page = backend.search("修仙", &|_| {}).expect("pure-Rust search");
        assert_eq!(search_page.books[0].book.book_id, "100");
        assert_eq!(search_page.search_id, "sid-1");
        let more_page = backend
            .search_more("修仙", 1, "sid-1", &|_| {})
            .expect("pure-Rust search_more");
        assert_eq!(more_page.books[0].book.book_id, "101");

        let single_browse = backend
            .browse(
                &BrowseQuery {
                    category_id: 6,
                    offset: 8,
                    ..Default::default()
                },
                &|_| {},
            )
            .expect("single-category browse after 101116 retry");
        assert_eq!(single_browse.offset, 16);

        let partials = Mutex::new(0usize);
        let all_query = BrowseQuery::default();
        let all_page = backend
            .browse(&all_query, &|event| {
                if matches!(event, WorkerEvent::BrowsePartial { .. }) {
                    *partials.lock().unwrap() += 1;
                }
            })
            .expect("AllBrowse progressive");
        assert_eq!(*partials.lock().unwrap(), all_requests.len());
        let next_all_query = BrowseQuery {
            offset: all_page.offset,
            ..all_query
        };
        let next_all_page = backend
            .browse(&next_all_query, &|_| {})
            .expect("AllBrowse continuation");
        let calls_before_replay = transport.calls.lock().unwrap().len();
        let replayed = backend
            .browse(&next_all_query, &|_| {})
            .expect("AllBrowse replay");
        assert_eq!(replayed.books.len(), next_all_page.books.len());
        assert_eq!(
            transport.calls.lock().unwrap().len(),
            calls_before_replay,
            "AllBrowse replay must not issue network requests"
        );

        assert_eq!(
            backend.load_book_with_metadata("0", &|_| {}).unwrap_err(),
            (Stage::Detail, WorkerError::InvalidSelection)
        );
        let (book, chapters, word_number) = backend
            .load_book_with_metadata("100", &|_| {})
            .expect("pure-Rust detail + catalog + word_number");
        assert_eq!(book.book_id, "100");
        assert_eq!(chapters.len(), 2);
        assert_eq!(word_number.as_deref(), Some("320000"));

        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).expect("chapter 10"),
            "Readable 文字"
        );
        assert_eq!(
            backend.load_chapter("100", "11", &|_| {}).expect("chapter 11"),
            "Readable 文字"
        );
        let register_count = transport
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|req| req.url.contains("/service/2/device_register/"))
            .count();
        assert_eq!(register_count, 1, "must reuse persistent NovelClient across chapters");

        // Corrupting profile with a pending marker must reset self.protocol = None so recovery reconnects cleanly.
        let protocol_dir = temp.path().canonicalize().unwrap().join("reader-data-novel-protocol");
        assert!(protocol_dir.is_dir());
        let profile_path = protocol_dir.join("novel-profile.json");
        let saved_profile = std::fs::read(&profile_path).unwrap();
        let mut pending_json: serde_json::Value = serde_json::from_slice(&saved_profile).unwrap();
        pending_json["pending"] = serde_json::json!("ContentKey");
        std::fs::write(&profile_path, serde_json::to_vec(&pending_json).unwrap()).unwrap();
        assert!(matches!(
            backend.trends(&|_| {}),
            Err((Stage::Trends, WorkerError::Novel(ProtocolError::PendingRegistration)))
        ));
        std::fs::write(&profile_path, &saved_profile).unwrap();
        stages.lock().unwrap().clear();
        let recovered = match backend.trends(&record_stage) {
            Ok(cells) => cells,
            Err((stage, err)) => panic!("reconnects after protocol session reset failed at {stage:?}: {err:?}"),
        };
        assert_eq!(recovered[0].entries[0].keyword, "重连成功");
        assert_eq!(*stages.lock().unwrap(), vec![Stage::Trends, Stage::Identity]);
        assert!(transport.replies.lock().unwrap().is_empty());
    }

    #[test]
    fn protocol_chapter_refreshes_expired_or_rotated_content_key_once() {
        use crate::novel_protocol::{
            ProtocolError,
            transport::{PreparedRequest, Transport, WireResponse},
        };
        use std::collections::VecDeque;
        use std::sync::Mutex;

        fn encrypted_chapter(text: &str, content_key: [u8; 16], keyver: i64) -> Vec<u8> {
            serde_json::to_vec(&serde_json::json!({
                "code": 0,
                "data": {
                    "content": ciphertext(format!("<p>{text}</p>").as_bytes(), content_key),
                    "key_version": keyver,
                    "crypt_status": 0,
                    "compress_status": 0,
                    "text_type": 1
                }
            }))
            .unwrap()
        }

        #[derive(Clone, Default)]
        struct ScriptedTransport {
            calls: Arc<Mutex<Vec<PreparedRequest>>>,
            replies: Arc<Mutex<VecDeque<WireResponse>>>,
        }
        impl Transport for ScriptedTransport {
            fn execute(&self, request: PreparedRequest) -> Result<WireResponse, ProtocolError> {
                request.validate()?;
                self.calls.lock().unwrap().push(request);
                Ok(self
                    .replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("scripted protocol reply"))
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let data_dir = temp.path().canonicalize().unwrap().join("reader-data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let key_path = data_dir.join("wrapping.key");
        std::fs::write(&key_path, [7u8; 16]).unwrap();
        std::fs::write(
            data_dir.join("runtime.json"),
            serde_json::to_vec(&serde_json::json!({
                "HG_WRAPPING_KEY_FILE": key_path,
            }))
            .unwrap(),
        )
        .unwrap();
        let config = RuntimeConfig::from_sources(data_dir, |_| None).unwrap();

        let key_v1 = [1u8; 16];
        let key_v2 = [2u8; 16];
        let key_v3 = [3u8; 16];
        let key_v4 = [4u8; 16];

        let replies = VecDeque::from([
            // Initial connect + chapter 10 registers keyver 10
            WireResponse {
                status: 200,
                body: br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#
                    .to_vec(),
                set_cookie: vec![
                    "ttreq=SYNTHETIC_TICKET; Path=/".into(),
                    "store-region=cn; Path=/".into(),
                    "store-region-src=did; Path=/".into(),
                ],
            },
            WireResponse {
                status: 200,
                body: br#"{"code":0,"data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"blocked"}}"#
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {"key": ciphertext(&key_v1, [7u8; 16]), "keyver": 10}
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: encrypted_chapter("初始章节", key_v1, 10),
                set_cookie: Vec::new(),
            },
            // Case A (user bug!): persisted keyver 10 expired on server -> crypt_status == 2 -> refresh keyver 11 -> decrypts!
            WireResponse {
                status: 200,
                body: br#"{"code":0,"data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"expired"}}"#
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {"key": ciphertext(&key_v2, [7u8; 16]), "keyver": 11}
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: encrypted_chapter("收藏重新打开后的章节", key_v2, 11),
                set_cookie: Vec::new(),
            },
            // Case B: server rotated keyver without crypt_status=2 -> KeyVersionMismatch -> refresh keyver 12 -> decrypts!
            WireResponse {
                status: 200,
                body: encrypted_chapter("旧响应新版本", key_v3, 12),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {"key": ciphertext(&key_v3, [7u8; 16]), "keyver": 12}
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: encrypted_chapter("密钥轮换后的章节", key_v3, 12),
                set_cookie: Vec::new(),
            },
            // Case C: if server still returns crypt_status=2 after 1 refresh, stop immediately without looping
            WireResponse {
                status: 200,
                body: br#"{"code":0,"data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"still-blocked"}}"#
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {"key": ciphertext(&key_v4, [7u8; 16]), "keyver": 13}
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            WireResponse {
                status: 200,
                body: br#"{"code":0,"data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"still-blocked"}}"#
                    .to_vec(),
                set_cookie: Vec::new(),
            },
        ]);

        let transport = ScriptedTransport {
            calls: Arc::new(Mutex::new(Vec::new())),
            replies: Arc::new(Mutex::new(replies)),
        };
        let mut backend =
            LiveBackend::with_protocol_transport(config, Arc::new(transport.clone()));

        assert_eq!(
            backend.load_chapter("100", "10", &|_| {}).expect("initial chapter"),
            "初始章节"
        );
        assert_eq!(
            backend
                .load_chapter("100", "11", &|_| {})
                .expect("chapter after expired key refresh"),
            "收藏重新打开后的章节"
        );
        assert_eq!(
            backend
                .load_chapter("100", "12", &|_| {})
                .expect("chapter after key version mismatch refresh"),
            "密钥轮换后的章节"
        );
        assert_eq!(
            backend.load_chapter("100", "13", &|_| {}).unwrap_err(),
            (
                Stage::Chapter,
                WorkerError::Novel(ProtocolError::KeyRegistrationRequired)
            )
        );
        assert!(transport.replies.lock().unwrap().is_empty());
        let key_posts = transport
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|req| req.url.contains("/reading/crypt/registerkey"))
            .count();
        assert_eq!(key_posts, 4, "must refresh once per challenge without infinite loops");
    }
}

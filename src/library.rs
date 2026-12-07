//! Local metadata and reading position only. Chapter bodies never enter this schema.
use crate::{bookstore::ListingBook, model::Book, read_aloud::Voice};
use crate::reading_stats::{ReadingDelta, ReadingStats, WeeklyReport};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    path::PathBuf,
};

#[derive(Clone, Serialize, Deserialize)]
pub struct ReadingPosition {
    pub item_id: String,
    pub chapter_title: String,
    pub scroll: f32,
    #[serde(default)]
    pub text_anchor: Option<(usize, f32)>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedBook {
    pub book: Book,
    #[serde(default)]
    pub origin: BookOrigin,
    pub listing: Option<ListingBook>,
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub position: Option<ReadingPosition>,
    #[serde(default)]
    pub catalog_ids: Option<Vec<String>>,
    #[serde(default)]
    pub unread_updates: Vec<String>,
    #[serde(default)]
    pub bookmarks: Vec<ReadingPosition>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BookOrigin {
    #[default]
    Hongguo,
    Local { format: LocalFormat },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalFormat {
    Txt,
    Epub,
    Mobi,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub font_size: f32,
    pub night: bool,
    pub show_catalog: bool,
    pub preload: bool,
    pub line_height: f32,
    pub text_width: f32,
    pub paragraph_gap: f32,
    pub auto_load_lists: bool,
    pub auto_next_chapter: bool,
    pub shelf_sort: u8,
    pub read_aloud_voice: Voice,
    pub read_aloud_follow: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 21.0,
            night: false,
            show_catalog: true,
            preload: true,
            line_height: 1.8,
            text_width: 720.0,
            paragraph_gap: 12.0,
            auto_load_lists: true,
            auto_next_chapter: true,
            shelf_sort: 0,
            read_aloud_voice: Voice::default(),
            read_aloud_follow: true,
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    read_chapters: BTreeMap<String, BTreeSet<String>>,
    #[serde(skip_serializing_if = "ReadingStats::is_empty")]
    reading_stats: ReadingStats,
    pub books: Vec<SavedBook>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    groups: Vec<String>,
    pub settings: Settings,
    pub search_history: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hongguo_name: Option<String>,
    #[serde(skip)]
    path: Option<PathBuf>,
}
pub fn data_root() -> Option<PathBuf> {
    std::env::var_os("HG_READER_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join("Library/Application Support/hongguo-reader-demo"))
        })
}
impl Library {
    pub fn chapter_is_read(&self, book_id: &str, item_id: &str) -> bool {
        self.read_chapters.get(book_id).is_some_and(|ids| ids.contains(item_id))
    }

    pub fn set_chapter_read(&mut self, book_id: &str, item_id: &str, read: bool) -> bool {
        if read {
            return self.read_chapters.entry(book_id.into()).or_default().insert(item_id.into());
        }
        let Some(ids) = self.read_chapters.get_mut(book_id) else { return false };
        let changed = ids.remove(item_id);
        if ids.is_empty() {
            self.read_chapters.remove(book_id);
        }
        changed
    }

    pub fn add_reading_delta(&mut self, delta: ReadingDelta) {
        self.reading_stats.add(delta);
    }

    pub fn weekly_report(&self, date: chrono::NaiveDate) -> WeeklyReport {
        self.reading_stats.week(date)
    }

    pub fn groups(&self) -> &[String] {
        &self.groups
    }

    fn validate_group(&self, name: &str, except: Option<&str>) -> Result<(), &'static str> {
        if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
            return Err("分组名称须为 1–40 个字符，且不能包含控制字符。");
        }
        if matches!(name, "所有分组" | "未分组") {
            return Err("这是书架保留的名称，请换一个。");
        }
        if self
            .groups
            .iter()
            .any(|g| g == name && Some(g.as_str()) != except)
        {
            return Err("已有同名分组。");
        }
        Ok(())
    }

    pub fn create_group(&mut self, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        self.validate_group(name, None)?;
        self.groups.push(name.into());
        Ok(())
    }

    pub fn rename_group(&mut self, old: &str, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        self.validate_group(name, Some(old))?;
        let group = self
            .groups
            .iter_mut()
            .find(|g| g.as_str() == old)
            .ok_or("分组不存在。")?;
        *group = name.into();
        for book in &mut self.books {
            if book.group.as_deref() == Some(old) {
                book.group = Some(name.into());
            }
        }
        Ok(())
    }

    pub fn delete_group(&mut self, name: &str) -> bool {
        let Some(index) = self.groups.iter().position(|g| g == name) else {
            return false;
        };
        self.groups.remove(index);
        for book in &mut self.books {
            if book.group.as_deref() == Some(name) {
                book.group = None;
            }
        }
        true
    }

    pub fn move_to_group(&mut self, id: &str, group: Option<&str>) -> bool {
        if group.is_some_and(|name| !self.groups.iter().any(|g| g == name)) {
            return false;
        }
        let Some(book) = self.books.iter_mut().find(|b| b.book.book_id == id) else {
            return false;
        };
        book.group = group.map(str::to_owned);
        true
    }

    pub(crate) fn storage_root(&self) -> Option<PathBuf> {
        self.path.as_deref().and_then(std::path::Path::parent).map(std::path::Path::to_path_buf).or_else(data_root)
    }
    pub fn hongguo_name(&self) -> &str {
        self.custom_hongguo_name().unwrap_or("红果")
    }

    pub fn custom_hongguo_name(&self) -> Option<&str> {
        self.hongguo_name
            .as_deref()
            .filter(|name| !name.trim().is_empty() && name.chars().count() <= 80)
    }

    pub fn set_hongguo_name(&mut self, name: String) {
        let name = name.trim();
        if !name.is_empty() && name.chars().count() <= 80 {
            self.hongguo_name = Some(name.into());
        }
    }

    pub fn register_local(&mut self, book: Book, format: LocalFormat) -> bool {
        if let Some(saved) = self
            .books
            .iter_mut()
            .find(|saved| saved.book.book_id == book.book_id)
        {
            if matches!(saved.origin, BookOrigin::Local { .. }) {
                saved.pinned = true;
            }
            return false;
        }
        self.books.push(SavedBook {
            book,
            origin: BookOrigin::Local { format },
            listing: None,
            pinned: true,
            group: None,
            position: None,
            catalog_ids: None,
            unread_updates: Vec::new(),
            bookmarks: Vec::new(),
        });
        true
    }
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let mut library: Self = match std::fs::File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
                if bytes.len() > 4 * 1024 * 1024 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e),
        };
        library.settings.font_size = if library.settings.font_size.is_finite() {
            library.settings.font_size.clamp(16.0, 28.0)
        } else {
            21.0
        };
        for book in &mut library.books {
            if book
                .group
                .as_ref()
                .is_some_and(|name| !library.groups.contains(name))
            {
                book.group = None;
            }
            for p in book.position.iter_mut().chain(book.bookmarks.iter_mut()) {
                if !p.scroll.is_finite() || p.scroll < 0.0 {
                    p.scroll = 0.0;
                }
                if let Some((_, fraction)) = &mut p.text_anchor {
                    *fraction = if fraction.is_finite() {
                        fraction.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            book.bookmarks.truncate(200);
        }
        for (value, default, min, max) in [
            (&mut library.settings.line_height, 1.8, 1.3, 2.4),
            (&mut library.settings.text_width, 760.0, 400.0, 1000.0),
            (&mut library.settings.paragraph_gap, 12.0, 0.0, 32.0),
        ] {
            *value = if value.is_finite() {
                value.clamp(min, max)
            } else {
                default
            };
        }
        library.path = Some(path);
        library
            .search_history
            .retain(|q| !q.trim().is_empty() && q.chars().count() <= 100);
        library.search_history.truncate(20);
        Ok(library)
    }
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        std::fs::create_dir_all(parent)?;
        if path.exists() {
            let backups = parent.join("backups");
            std::fs::create_dir_all(&backups)?;
            // Rotate the previous complete state, never chapter content or runtime credentials.
            for index in (1..5).rev() {
                let source = backups.join(format!("library-{index}.json"));
                if source.exists() {
                    std::fs::rename(source, backups.join(format!("library-{}.json", index + 1)))?;
                }
            }
            std::fs::copy(path, backups.join("library-1.json"))?;
        }
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&bytes)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
    pub fn remember(&mut self, book: Book, listing: Option<ListingBook>) {
        if let Some(saved) = self
            .books
            .iter_mut()
            .find(|b| b.book.book_id == book.book_id)
        {
            saved.book = book;
            if listing.is_some() {
                saved.listing = listing;
            }
        } else {
            self.books.push(SavedBook {
                book,
                origin: BookOrigin::Hongguo,
                listing,
                pinned: false,
                group: None,
                position: None,
                catalog_ids: None,
                unread_updates: Vec::new(),
                bookmarks: Vec::new(),
            });
        }
    }
    pub fn pin(&mut self, id: &str, value: bool) {
        if let Some(book) = self.books.iter_mut().find(|b| b.book.book_id == id) {
            book.pinned = value;
        }
    }
    pub fn set_position(&mut self, id: &str, position: ReadingPosition) {
        if let Some(i) = self.books.iter().position(|b| b.book.book_id == id) {
            let mut book = self.books.remove(i);
            book.unread_updates.retain(|item| item != &position.item_id);
            book.position = Some(position);
            self.books.insert(0, book);
        }
    }
    pub fn remove(&mut self, id: &str) {
        self.books.retain(|book| book.book.book_id != id);
    }
    pub fn update_catalog(&mut self, id: &str, ids: Vec<String>) {
        if let Some(book) = self.books.iter_mut().find(|book| book.book.book_id == id) {
            if let Some(previous) = &book.catalog_ids {
                let previous: std::collections::HashSet<_> = previous.iter().collect();
                for item in &ids {
                    if !previous.contains(item) && !book.unread_updates.contains(item) {
                        book.unread_updates.push(item.clone());
                    }
                }
            }
            book.unread_updates.retain(|item| ids.contains(item));
            book.catalog_ids = Some(ids);
        }
    }
    pub fn record_search(&mut self, query: &str) {
        let query = query.trim();
        if query.is_empty() || query.chars().count() > 100 {
            return;
        }
        self.search_history.retain(|q| q != query);
        self.search_history.insert(0, query.into());
        self.search_history.truncate(20);
    }
    pub fn add_bookmark(&mut self, id: &str, position: ReadingPosition) {
        if let Some(book) = self.books.iter_mut().find(|book| book.book.book_id == id) {
            if !book
                .bookmarks
                .iter()
                .any(|p| p.item_id == position.item_id && p.text_anchor == position.text_anchor)
            {
                book.bookmarks.push(position);
                if book.bookmarks.len() > 200 {
                    book.bookmarks.remove(0);
                }
            }
        }
    }
    pub fn export_backup(&self, path: &std::path::Path) -> io::Result<()> {
        let value = serde_json::json!({"format":"qidu-library","version":1,"library":self});
        let bytes = serde_json::to_vec_pretty(&value).map_err(io::Error::other)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
    pub fn import_backup(&mut self, path: &std::path::Path) -> io::Result<()> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData)?;
        let payload = if value["format"] == "qidu-library" && value["version"] == 1 {
            value["library"].clone()
        } else if value.get("format").is_none()
            && value["books"].is_array()
            && value["settings"].is_object()
        {
            value
        } else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        if !payload["books"].is_array() || !payload["settings"].is_object() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut imported: Library =
            serde_json::from_value(payload).map_err(|_| io::ErrorKind::InvalidData)?;
        // Reuse the normal loader's validation/normalization before replacing anything.
        let temp = tempfile::tempdir()?;
        imported.path = Some(temp.path().join("library.json"));
        imported.save()?;
        imported = Library::open(imported.path.clone().unwrap())?;
        imported.path = self.path.clone();
        imported.save()?;
        *self = imported;
        Ok(())
    }
}

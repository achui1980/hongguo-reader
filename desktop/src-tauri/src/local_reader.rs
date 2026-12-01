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
}
use hongguo_reader_demo::{
    library::{BookOrigin, Library, ReadingPosition, Settings},
    local_books::{ParsedBook, open_local_book},
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

pub struct PreviewLibrary {
    root: Option<PathBuf>,
    parsed: Mutex<Option<(String, ParsedBook)>>,
}

#[derive(Serialize)]
pub struct ShelfBook {
    id: String,
    title: String,
    author: String,
    pinned: bool,
    position: Option<ReadingPosition>,
}

#[derive(Serialize)]
pub struct Shelf {
    books: Vec<ShelfBook>,
    settings: Settings,
}

#[derive(Serialize)]
struct ChapterEntry {
    id: String,
    title: String,
}

#[derive(Serialize)]
pub struct ReaderChapter {
    book_id: String,
    book_title: String,
    chapter_id: String,
    chapter_text: String,
    catalog: Vec<ChapterEntry>,
    position: Option<ReadingPosition>,
}

impl PreviewLibrary {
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
        Ok(Self {
            root,
            parsed: Mutex::default(),
        })
    }

    fn library(&self) -> Result<Library, String> {
        match &self.root {
            Some(root) => Library::open(root.join("library.json"))
                .map_err(|error| format!("无法读取预览书库：{error}")),
            None => Ok(Library::default()),
        }
    }

    fn shelf(&self) -> Result<Shelf, String> {
        let library = self.library()?;
        let books = library
            .books
            .into_iter()
            .filter(|saved| matches!(saved.origin, BookOrigin::Local { .. }))
            .map(|saved| ShelfBook {
                id: saved.book.book_id,
                title: saved.book.title,
                author: saved.book.author,
                pinned: saved.pinned,
                position: saved.position,
            })
            .collect();
        Ok(Shelf {
            books,
            settings: library.settings,
        })
    }

    fn read(&self, id: &str, chapter_id: Option<&str>) -> Result<ReaderChapter, String> {
        let root = self.root.as_ref().ok_or("尚未连接预览书库")?;
        let saved = self
            .library()?
            .books
            .into_iter()
            .find(|saved| saved.book.book_id == id)
            .ok_or("书库中没有找到这本书")?;
        let BookOrigin::Local { format } = saved.origin else {
            return Err("这不是本地书籍".into());
        };
        let mut cache = self.parsed.lock().map_err(|_| "无法访问章节缓存")?;
        if cache.as_ref().is_none_or(|(cached_id, _)| cached_id != id) {
            let parsed = open_local_book(root, id, format).map_err(|error| error.to_string())?;
            *cache = Some((id.into(), parsed));
        }
        let chapters = &cache.as_ref().expect("book was cached").1.chapters;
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
            .filter(|position| position.item_id == chapter.item_id);
        Ok(ReaderChapter {
            book_id: id.into(),
            book_title: saved.book.title,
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
        })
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
    tauri::async_runtime::spawn_blocking(move || library.read(&book_id, chapter_id.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

use crate::library::LocalFormat;
use percent_encoding::percent_decode_str;
use roxmltree::{Document, Node, ParsingOptions};
use std::{collections::HashMap, io::{Cursor, Read}, path::Path};
use zip::ZipArchive;
use crate::{import_http::download, model::Book};
use sha2::{Digest, Sha256};
use std::{fs::{self, File}, io::Write, path::PathBuf};

pub const BOOK_LIMIT: usize = 32 * 1024 * 1024;
const EPUB_LIMIT: usize = 64 * 1024 * 1024;
const ENTRY_LIMIT: usize = 2048;

#[path = "local_mobi.rs"]
mod mobi;

#[derive(Debug)]
pub enum LocalBookError {
    TooLarge,
    InvalidFormat,
    Empty,
    UnsupportedMobi,
    ProtectedMobi,
}

impl std::fmt::Display for LocalBookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "书籍超过大小限制",
            Self::InvalidFormat => "仅支持有效的 UTF-8 TXT、文本 EPUB 或 MOBI",
            Self::Empty => "书籍没有可阅读的正文",
            Self::UnsupportedMobi => "此 MOBI 版本、压缩方式或编码暂不支持",
            Self::ProtectedMobi => "无法导入受 DRM 保护的 MOBI",
        })
    }
}

impl std::error::Error for LocalBookError {}

pub struct ParsedBook {
    pub format: LocalFormat,
    pub title: String,
    pub author: String,
    pub chapters: Vec<LocalChapter>,
}

impl ParsedBook {
    pub fn word_count(&self) -> u64 {
        self.chapters
            .iter()
            .map(|c| c.text.chars().filter(|ch| !ch.is_whitespace()).count() as u64)
            .sum()
    }
}

pub struct LocalChapter {
    pub item_id: String,
    pub title: String,
    pub text: String,
}

pub enum ImportInput {
    File(PathBuf),
    Url(String),
}

pub struct PreparedBook {
    pub parsed: ParsedBook,
    bytes: Vec<u8>,
    id: String,
}

pub struct CommittedBook {
    pub book: Book,
    pub format: LocalFormat,
    pub word_count: u64,
    pub new_original: Option<PathBuf>,
}

#[derive(Debug)]
pub enum ImportError {
    Format(LocalBookError),
    TooLarge,
    Url,
    Download,
    Storage,
    OriginalConflict,
    MissingBook,
    InvalidName,
    SourceConfig,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Format(error) => return error.fmt(f),
            Self::TooLarge => "导入内容超过大小限制",
            Self::Url => "请输入有效的 HTTP 或 HTTPS 链接",
            Self::Download => "下载失败，请检查链接后重试",
            Self::Storage => "无法读取或保存本地文件",
            Self::OriginalConflict => "本地书库已有同路径文件，但内容不同。请检查本地文件后重试",
            Self::MissingBook => "本地书籍文件缺失，请重新导入同一个文件以恢复阅读",
            Self::InvalidName => "请输入有效的名称",
            Self::SourceConfig => "书源配置无效或不受支持，仅支持红果 v1 配置",
        })
    }
}

impl std::error::Error for ImportError {}

fn read_book_file(path: &Path) -> Result<Vec<u8>, ImportError> {
    let file = File::open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound { ImportError::MissingBook } else { ImportError::Storage }
    })?;
    if !file.metadata().map_err(|_| ImportError::Storage)?.is_file() { return Err(ImportError::Storage); }
    let mut bytes = Vec::new();
    file.take(BOOK_LIMIT as u64 + 1).read_to_end(&mut bytes).map_err(|_| ImportError::Storage)?;
    if bytes.len() > BOOK_LIMIT { return Err(ImportError::TooLarge); }
    Ok(bytes)
}

fn content_id(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut id = String::from("local:");
    for byte in Sha256::digest(bytes) {
        write!(&mut id, "{byte:02x}").expect("writing to String cannot fail");
    }
    id
}

pub fn prepare_book(input: ImportInput) -> Result<PreparedBook, ImportError> {
    let (bytes, name) = match input {
        ImportInput::File(path) => (read_book_file(&path)?, path.file_name().unwrap_or_default().to_string_lossy().into_owned()),
        ImportInput::Url(url) => {
            let file = download(&url, BOOK_LIMIT)?;
            (file.bytes, file.name)
        }
    };
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let start = start.trim_start_matches('\u{feff}').trim_start().to_ascii_lowercase();
    if start.starts_with("<!doctype html") || start.starts_with("<html") {
        return Err(ImportError::Format(INVALID));
    }
    let parsed = parse_book(&bytes, &name).map_err(ImportError::Format)?;
    Ok(PreparedBook { id: content_id(&bytes), parsed, bytes })
}

fn storage_path(root: &Path, id: &str, format: LocalFormat) -> Result<PathBuf, ImportError> {
    let hash = id.strip_prefix("local:").filter(|hash| {
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    }).ok_or(ImportError::Storage)?;
    let extension = match format { LocalFormat::Txt => "txt", LocalFormat::Epub => "epub", LocalFormat::Mobi => "mobi" };
    Ok(root.join("local-books").join(format!("{hash}.{extension}")))
}

pub fn commit_book(root: &Path, draft: PreparedBook, title: String) -> Result<CommittedBook, ImportError> {
    commit_prepared_book(root, &draft, &title)
}

pub fn commit_prepared_book(root: &Path, draft: &PreparedBook, title: &str) -> Result<CommittedBook, ImportError> {
    let title = title.trim();
    if title.is_empty() { return Err(ImportError::InvalidName); }
    let format = draft.parsed.format;
    let path = storage_path(root, &draft.id, format)?;
    let dir = path.parent().ok_or(ImportError::Storage)?;
    fs::create_dir_all(dir).map_err(|_| ImportError::Storage)?;
    if !fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.is_dir()) { return Err(ImportError::Storage); }
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| ImportError::Storage)?;
    file.write_all(&draft.bytes).and_then(|_| file.as_file().sync_all()).map_err(|_| ImportError::Storage)?;
    let new_original = match file.persist_noclobber(&path) {
        Ok(_) => Some(path),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            if read_book_file(&path)? != draft.bytes {
                return Err(ImportError::OriginalConflict);
            }
            None
        }
        Err(_) => return Err(ImportError::Storage),
    };
    Ok(CommittedBook {
        book: Book { book_id: draft.id.clone(), title: title.into(), author: draft.parsed.author.clone() },
        format,
        word_count: draft.parsed.word_count(),
        new_original,
    })
}

pub fn open_local_book(root: &Path, id: &str, format: LocalFormat) -> Result<ParsedBook, ImportError> {
    let path = storage_path(root, id, format)?;
    let bytes = read_book_file(&path)?;
    if content_id(&bytes) != id { return Err(ImportError::Storage); }
    let name = match format { LocalFormat::Txt => "正文.txt", LocalFormat::Epub => "正文.epub", LocalFormat::Mobi => "正文.mobi" };
    let parsed = parse_book(&bytes, name).map_err(ImportError::Format)?;
    if parsed.format != format { return Err(ImportError::Storage); }
    Ok(parsed)
}

type ParseResult<T> = Result<T, LocalBookError>;
const INVALID: LocalBookError = LocalBookError::InvalidFormat;

pub fn parse_book(bytes: &[u8], fallback_name: &str) -> ParseResult<ParsedBook> {
    if bytes.len() > BOOK_LIMIT {
        return Err(LocalBookError::TooLarge);
    }
    let path = Path::new(fallback_name);
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().trim();
    let title = if title.is_empty() { "未命名书籍" } else { title };
    if bytes.get(60..68) == Some(b"BOOKMOBI") || extension.eq_ignore_ascii_case("mobi") {
        mobi::parse(bytes, title)
    } else if bytes.starts_with(b"PK\x03\x04") || extension.eq_ignore_ascii_case("epub") {
        parse_epub(bytes, title)
    } else {
        parse_txt(bytes, title)
    }
}

fn push_chapter(chapters: &mut Vec<LocalChapter>, title: &str, text: &str) {
    let text = text.trim();
    if !text.is_empty() {
        chapters.push(LocalChapter {
            item_id: format!("local-chapter:{}", chapters.len()),
            title: title.to_owned(),
            text: text.to_owned(),
        });
    }
}

fn is_heading(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('第') else { return false };
    if line.chars().count() > 80 { return false; }
    let mut digits = 0;
    for ch in rest.chars() {
        if matches!(ch, '章' | '节' | '回' | '卷') { return digits > 0; }
        if !(ch.is_ascii_digit() || "零〇一二两三四五六七八九十百千万".contains(ch)) { return false; }
        digits += 1;
    }
    false
}

fn parse_txt(bytes: &[u8], title: &str) -> ParseResult<ParsedBook> {
    let text = std::str::from_utf8(bytes).map_err(|_| INVALID)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains('\0') { return Err(INVALID); }
    finish(LocalFormat::Txt, title, "未知作者", split_text(text, title))
}

fn split_text(text: &str, title: &str) -> Vec<LocalChapter> {
    let mut chapters = Vec::new();
    let mut current_title = title;
    let mut body = String::new();
    for line in text.lines() {
        if is_heading(line.trim()) {
            push_chapter(&mut chapters, current_title, &body);
            current_title = line.trim();
            body.clear();
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    push_chapter(&mut chapters, current_title, &body);
    chapters
}

fn finish(format: LocalFormat, title: &str, author: &str, chapters: Vec<LocalChapter>) -> ParseResult<ParsedBook> {
    if chapters.is_empty() { return Err(LocalBookError::Empty); }
    Ok(ParsedBook { format, title: title.to_owned(), author: author.to_owned(), chapters })
}

fn safe_path(path: &str, base: &str) -> ParseResult<String> {
    if path.is_empty() || path.starts_with('/') || path.contains(['\\', ':', '\0', '?', '#']) {
        return Err(INVALID);
    }
    let mut parts: Vec<_> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {},
            ".." => { parts.pop().ok_or(INVALID)?; },
            _ => parts.push(part),
        }
    }
    if parts.is_empty() { return Err(INVALID); }
    Ok(parts.join("/"))
}

fn xml(bytes: &[u8]) -> ParseResult<Document<'_>> {
    let text = std::str::from_utf8(bytes).map_err(|_| INVALID)?;
    Document::parse_with_options(text, ParsingOptions { nodes_limit: 250_000, ..ParsingOptions::default() }).map_err(|_| INVALID)
}

fn element<'a, 'b>(node: Node<'a, 'b>, name: &str) -> ParseResult<Node<'a, 'b>> {
    node.children().find(|child| child.has_tag_name(name)).ok_or(INVALID)
}

fn parse_epub(bytes: &[u8], fallback: &str) -> ParseResult<ParsedBook> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALID)?;
    if zip.len() > ENTRY_LIMIT { return Err(LocalBookError::TooLarge); }
    if zip.has_duplicate_names() { return Err(INVALID); }
    let mut files = HashMap::new();
    let mut remaining = EPUB_LIMIT;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| INVALID)?;
        let raw_name = entry.name().map_err(|_| INVALID)?;
        let name = safe_path(&raw_name, "")?;
        if entry.is_symlink() || name != raw_name.trim_end_matches('/') { return Err(INVALID); }
        if entry.is_dir() { continue; }
        if entry.size() > remaining as u64 { return Err(LocalBookError::TooLarge); }
        let mut body = Vec::new();
        (&mut entry).take(remaining as u64 + 1).read_to_end(&mut body).map_err(|_| INVALID)?;
        remaining = remaining.checked_sub(body.len()).ok_or(LocalBookError::TooLarge)?;
        if files.insert(name, body).is_some() { return Err(INVALID); }
    }
    let mime = files.get("mimetype").ok_or(INVALID)?;
    // Some EPUB exporters write this marker as a line of text.
    if !matches!(mime.as_slice(), b"application/epub+zip" | b"application/epub+zip\n" | b"application/epub+zip\r\n") {
        return Err(INVALID);
    }
    let container = xml(files.get("META-INF/container.xml").ok_or(INVALID)?)?;
    let rootfile = element(element(container.root_element(), "rootfiles")?, "rootfile")?;
    let package = safe_path(rootfile.attribute("full-path").ok_or(INVALID)?, "")?;
    let base = package.rsplit_once('/').map_or("", |(base, _)| base);
    let opf = xml(files.get(&package).ok_or(INVALID)?)?;
    let package = opf.root_element();
    let metadata = element(package, "metadata")?;
    let field = |key| element(metadata, key).ok().and_then(|node| node.text()).map(str::trim).filter(|s| !s.is_empty());
    let mut manifest = HashMap::new();
    for item in element(package, "manifest")?.children().filter(|n| n.has_tag_name("item")) {
        let id = item.attribute("id").ok_or(INVALID)?;
        if manifest.insert(id, item).is_some() { return Err(INVALID); }
    }
    let mut chapters = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in element(package, "spine")?.children().filter(|n| n.has_tag_name("itemref")) {
        let item = manifest.get(item.attribute("idref").ok_or(INVALID)?).ok_or(INVALID)?;
        if item.attribute("media-type") != Some("application/xhtml+xml") { return Err(INVALID); }
        let href = percent_decode_str(item.attribute("href").ok_or(INVALID)?).decode_utf8().map_err(|_| INVALID)?;
        let name = safe_path(&href, base)?;
        if !seen.insert(name.clone()) { return Err(INVALID); }
        let chapter = xml(files.get(&name).ok_or(INVALID)?)?;
        let body = element(chapter.root_element(), "body")?;
        let mut text = String::new();
        let mut heading = None;
        let mut stack = vec![(body, false)];
        while let Some((node, closing)) = stack.pop() {
            let tag = node.tag_name().name();
            if matches!(tag, "script" | "style" | "svg" | "template") { continue; }
            if !closing && node.is_element() {
                stack.push((node, true));
                stack.extend(node.children().rev().map(|child| (child, false)));
            }
            match closing {
                false if node.is_text() => {
                    for ch in node.text().unwrap_or_default().chars() {
                        if ch.is_ascii_whitespace() {
                            if !text.is_empty() && !text.ends_with([' ', '\n']) { text.push(' '); }
                        } else { text.push(ch); }
                    }
                }
                false if matches!(tag, "h1" | "h2" | "h3") && heading.is_none() => {
                    heading = node.text().map(str::trim).filter(|s| !s.is_empty());
                }
                false if tag == "br" => text.push('\n'),
                true if matches!(tag, "p" | "div" | "li" | "h1" | "h2" | "h3" | "blockquote") => {
                    text.truncate(text.trim_end_matches(' ').len());
                    if !text.is_empty() && !text.ends_with("\n\n") { text.push_str("\n\n"); }
                }
                _ => {}
            }
        }
        let generated = format!("第 {} 章", chapters.len() + 1);
        push_chapter(&mut chapters, heading.unwrap_or(&generated), &text);
    }
    finish(LocalFormat::Epub, field("title").unwrap_or(fallback), field("creator").unwrap_or("未知作者"), chapters)
}

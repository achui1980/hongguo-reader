use hongguo_reader_demo::{library::LocalFormat, local_books::parse_book};
use std::io::{Cursor, Write};

fn mobi_fixture(record: &[u8], compression: u16, text_len: u32) -> Vec<u8> {
    let first = 94u32;
    let second = first + 40;
    let mut bytes = vec![0; second as usize];
    bytes[60..68].copy_from_slice(b"BOOKMOBI");
    bytes[76..78].copy_from_slice(&2u16.to_be_bytes());
    bytes[78..82].copy_from_slice(&first.to_be_bytes());
    bytes[86..90].copy_from_slice(&second.to_be_bytes());
    let header = &mut bytes[first as usize..];
    header[..2].copy_from_slice(&compression.to_be_bytes());
    header[4..8].copy_from_slice(&text_len.to_be_bytes());
    header[8..10].copy_from_slice(&1u16.to_be_bytes());
    header[10..12].copy_from_slice(&4096u16.to_be_bytes());
    header[16..20].copy_from_slice(b"MOBI");
    header[20..24].copy_from_slice(&24u32.to_be_bytes());
    header[28..32].copy_from_slice(&65001u32.to_be_bytes());
    header[36..40].copy_from_slice(&6u32.to_be_bytes());
    bytes.extend_from_slice(record);
    bytes
}

#[test]
fn mobi_decodes_palmdoc_and_renders_inert_text() {
    let book = parse_book(&mobi_fixture(b"<p>ab\x80\x10</p>", 2, 12), "book.mobi").unwrap();
    assert_eq!(book.format, LocalFormat::Mobi);
    assert_eq!(book.chapters[0].text, "ababa");
    assert!(parse_book(&mobi_fixture(b"\x80\x13", 2, 3), "book.mobi").is_err());
    let mut encrypted = mobi_fixture(b"secret", 1, 6);
    encrypted[107] = 2;
    assert!(parse_book(&encrypted, "book.mobi").is_err());
}

#[test]
#[ignore = "requires a user-supplied EPUB path in QIDU_TEST_EPUB"]
fn external_epub_import_and_reopen() {
    external_import_and_reopen("QIDU_TEST_EPUB", LocalFormat::Epub);
}

#[test]
#[ignore = "requires a user-supplied MOBI path in QIDU_TEST_MOBI"]
fn external_mobi_import_and_reopen() {
    external_import_and_reopen("QIDU_TEST_MOBI", LocalFormat::Mobi);
}

fn external_import_and_reopen(env: &str, format: LocalFormat) {
    use hongguo_reader_demo::local_books::{ImportInput, commit_book, open_local_book, prepare_book};
    let path = std::env::var_os(env).expect("provide a book path");
    let root = tempfile::tempdir().unwrap();
    let draft = prepare_book(ImportInput::File(path.into())).unwrap();
    let title = draft.parsed.title.clone();
    let count = draft.parsed.chapters.len();
    let saved = commit_book(root.path(), draft, title).unwrap();
    let reopened = open_local_book(root.path(), &saved.book.book_id, saved.format).unwrap();
    assert_eq!(saved.format, format);
    assert_eq!(reopened.chapters.len(), count);
    println!("Verified {count} readable sections");
}

fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn txt_bom_and_heading_or_single_chapter() {
    let book = parse_book("\u{feff}序言文字\r\n第一章 开始\r\n正文\r\n第2回 后来\n结尾".as_bytes(), "样书.txt").unwrap();
    assert_eq!(book.title, "样书");
    assert_eq!(book.format, LocalFormat::Txt);
    assert_eq!(book.chapters.len(), 3);
    assert_eq!(book.chapters[0].text, "序言文字");
    assert_eq!(book.chapters[1].title, "第一章 开始");
    assert_eq!(book.chapters[2].item_id, "local-chapter:2");
    assert_eq!(parse_book(b"hello", "sample.txt").unwrap().chapters.len(), 1);
}

#[test]
fn epub_spine_controls_order_and_text_stays_offline() {
    let bytes = archive(&[
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", "<container><rootfiles><rootfile full-path='OPS/book.opf'/></rootfiles></container>"),
        ("OPS/book.opf", "<package xmlns:dc='http://purl.org/dc/elements/1.1/'><metadata><dc:title>虚构书</dc:title><dc:creator>作者</dc:creator></metadata><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/><item id='b' href='b.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/><itemref idref='b'/></spine></package>"),
        ("OPS/b.xhtml", "<html><body><p>第二章</p></body></html>"),
        ("OPS/a.xhtml", "<html><body><h1>第一章</h1><p>甲</p><p>乙</p><script>do not display</script><img src='https://invalid.example/a.png'/></body></html>"),
    ]);
    let book = parse_book(&bytes, "epub.epub").unwrap();
    assert_eq!(book.title, "虚构书");
    assert_eq!(book.chapters[0].title, "第一章");
    assert!(book.chapters[0].text.contains("甲\n\n乙"));
    assert!(!book.chapters[0].text.contains("do not display"));
    assert_eq!(book.chapters[1].text, "第二章");
}

#[test]
fn epub_accepts_trailing_line_endings_in_mimetype() {
    let entries = [
        ("META-INF/container.xml", "<container><rootfiles><rootfile full-path='book.opf'/></rootfiles></container>"),
        ("book.opf", "<package><metadata/><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/></spine></package>"),
        ("a.xhtml", "<html><body><p>正文</p></body></html>"),
    ];
    let build = |mime| archive(&[("mimetype", mime), entries[0], entries[1], entries[2]]);
    let book = parse_book(&build("application/epub+zip\r\n"), "sample.epub").unwrap();
    assert_eq!(book.chapters[0].text, "正文");
    assert!(parse_book(&build("application/epub+zip\r\nother"), "sample.epub").is_err());
}

#[test]
fn malformed_and_oversized_books_are_rejected() {
    for (bytes, name) in [
        (b"not an epub".to_vec(), "test.epub"),
        (vec![0xff], "test.txt"),
        (b" \n".to_vec(), "test.txt"),
        (archive(&[("../escape", "data")]), "test.epub"),
        (vec![b'a'; 32 * 1024 * 1024 + 1], "test.txt"),
    ] {
        assert!(parse_book(&bytes, name).is_err());
    }
}

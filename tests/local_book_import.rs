use hongguo_reader_demo::local_books::{commit_book, open_local_book, prepare_book, ImportError, ImportInput};
use std::{io::{Read, Write}, net::TcpListener};

fn serve(response: &'static [u8]) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/sample.txt", listener.local_addr().unwrap());
    let job = std::thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let _ = client.read(&mut [0; 4096]).unwrap();
        client.write_all(response).unwrap();
    });
    (url, job)
}

#[test]
fn file_and_loopback_url_reopen_without_origin() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("sample.txt");
    std::fs::write(&input, b"sample text").unwrap();
    let local = prepare_book(ImportInput::File(input.clone())).unwrap();
    let (url, server) = serve(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 11\r\n\r\nsample text");
    let remote = prepare_book(ImportInput::Url(url)).unwrap();
    server.join().unwrap();
    let first = commit_book(root.path(), local, "本地样书".into()).unwrap();
    let second = commit_book(root.path(), remote, "另一个标题".into()).unwrap();
    assert_eq!(first.book.book_id, second.book.book_id);
    std::fs::remove_file(input).unwrap();
    let reopened = open_local_book(root.path(), &first.book.book_id, first.format).unwrap();
    assert_eq!(reopened.chapters[0].text, "sample text");
    let other = tempfile::tempdir().unwrap();
    assert!(matches!(open_local_book(other.path(), &first.book.book_id, first.format), Err(ImportError::MissingBook)));
}

#[test]
fn cancel_and_reject_leave_no_book_file() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("sample.txt");
    std::fs::write(&input, b"sample text").unwrap();
    drop(prepare_book(ImportInput::File(input)).unwrap());
    let (url, server) = serve(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 4\r\n\r\noops");
    assert!(prepare_book(ImportInput::Url(url)).is_err());
    server.join().unwrap();
    assert!(prepare_book(ImportInput::Url("file:///tmp/sample.txt".into())).is_err());
    assert!(!root.path().join("local-books").exists());
}

fn sample_epub_two_chapters() -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, body) in [
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            "<container><rootfiles><rootfile full-path='OPS/book.opf'/></rootfiles></container>",
        ),
        (
            "OPS/book.opf",
            "<package xmlns:dc='http://purl.org/dc/elements/1.1/'><metadata><dc:title>双章样本</dc:title><dc:creator>作者</dc:creator></metadata><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/><item id='b' href='b.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/><itemref idref='b'/></spine></package>",
        ),
        (
            "OPS/a.xhtml",
            "<html><body><h1>首章</h1><p>EPUB 正文 🚀\u{3000}段落。</p></body></html>",
        ),
        (
            "OPS/b.xhtml",
            "<html><body><p>尾声\n\tOK!</p><script>ignored()</script></body></html>",
        ),
    ] {
        zip.start_file(name, opts).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn word_count_sums_non_whitespace_scalars_across_txt_and_epub_chapters() {
    let root = tempfile::tempdir().unwrap();

    let txt_path = root.path().join("multi.txt");
    std::fs::write(
        &txt_path,
        "第一章 起点\n\n甲 😀 AB\u{3000}乙\n\n第二章 续\n\n丙\t丁！\n",
    )
    .unwrap();
    let txt_draft = prepare_book(ImportInput::File(txt_path)).unwrap();
    assert_eq!(txt_draft.parsed.chapters.len(), 2);
    assert_eq!(txt_draft.parsed.word_count(), 8);
    let txt_committed = commit_book(root.path(), txt_draft, "多章TXT".into()).unwrap();
    assert_eq!(txt_committed.word_count, 8);
    let txt_reopened = open_local_book(root.path(), &txt_committed.book.book_id, txt_committed.format).unwrap();
    assert_eq!(txt_reopened.word_count(), 8);

    let epub_path = root.path().join("multi.epub");
    std::fs::write(&epub_path, sample_epub_two_chapters()).unwrap();
    let epub_draft = prepare_book(ImportInput::File(epub_path)).unwrap();
    assert_eq!(epub_draft.parsed.chapters.len(), 2);
    assert_eq!(epub_draft.parsed.word_count(), 17);
    let epub_committed = commit_book(root.path(), epub_draft, "多章EPUB".into()).unwrap();
    assert_eq!(epub_committed.word_count, 17);
    let epub_reopened = open_local_book(root.path(), &epub_committed.book.book_id, epub_committed.format).unwrap();
    assert_eq!(epub_reopened.word_count(), 17);
}

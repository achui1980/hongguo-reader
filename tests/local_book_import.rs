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

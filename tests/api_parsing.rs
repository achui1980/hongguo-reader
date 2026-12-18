use hongguo_reader_demo::api::EndpointBuilder;
use hongguo_reader_demo::model::KeyRegisterRequest;
use hongguo_reader_demo::model::{ParseError, parse_catalog, parse_detail};
use serde_json::{Value, json};

#[test]
fn endpoint_urls_match_verified_queries_without_invented_pagination() {
    let endpoints = EndpointBuilder::new("synthetic-device", "synthetic-install", 1234).unwrap();
    let common = "device_platform=android&os=android&ssmix=a&_rticket=1234&channel=huawei_8662_64&aid=8662&app_name=novelread&version_code=74332&version_name=7.4.3.32&device_type=sdk_gphone64_arm64&os_api=34&os_version=14&host_abi=arm64-v8a&device_id=synthetic-device&iid=synthetic-install";
    for (url, path, query) in [
        (
            endpoints.book_detail_url("book /+").unwrap(),
            "/reading/bookapi/detail/v/",
            "book_id=book+%2F%2B&book_type=0&need_version=false",
        ),
        (
            endpoints.catalog_url("book /+", None).unwrap(),
            "/reading/bookapi/directory/all_items/v/",
            "book_id=book+%2F%2B&book_type=0&need_version=false",
        ),
        (
            endpoints.key_register_url().unwrap(),
            "/reading/crypt/registerkey",
            "",
        ),
        (
            endpoints.chapter_url("book", "item", 0).unwrap(),
            "/reading/reader/full/v/",
            "book_id=book&item_id=item&key_register_ts=0&req_type=1&unlock_mode=1",
        ),
    ] {
        let suffix = if query.is_empty() {
            String::new()
        } else {
            format!("&{query}")
        };
        assert_eq!(
            url.as_str(),
            format!("https://reading.snssdk.com{path}?{common}{suffix}")
        );
    }
    assert!(
        endpoints
            .catalog_url("book", Some("unverified-cursor"))
            .is_err()
    );
    assert!(endpoints.book_detail_url(" ").is_err());
    assert!(endpoints.chapter_url("book", "", 0).is_err());
    assert!(EndpointBuilder::new("", "install", 1234).is_err());
}

#[test]
fn registration_body_contains_only_m0_wrapped_content_and_key_version() {
    let body = KeyRegisterRequest {
        content: "synthetic-wrapped-content".into(),
        keyver: 1,
    };
    assert_eq!(
        serde_json::to_string(&body).unwrap(),
        r#"{"content":"synthetic-wrapped-content","keyver":1}"#
    );
    assert!(!format!("{body:?}").contains("synthetic-wrapped-content"));
}

const DETAIL: &str = include_str!("fixtures/detail.json");
const CATALOG: &str = include_str!("fixtures/catalog.json");

#[test]
fn detail_reads_metadata_directly_from_data_and_preserves_numeric_strings() {
    let detail = parse_detail(DETAIL).unwrap();
    assert_eq!(detail.book.book_id, "90000000000000000001");
    assert_eq!(detail.book.title, "Synthetic Book");
    assert_eq!(detail.book.author, "Synthetic Author");
    assert_eq!(detail.word_number.as_deref(), Some("1200"));
    assert_eq!(detail.serial_count.as_deref(), Some("2"));
    assert_eq!(detail.creation_status.as_deref(), Some("1"));
}

#[test]
fn catalog_uses_item_data_list_and_preserves_server_order_with_zero_based_indices() {
    let catalog = parse_catalog(CATALOG).unwrap();
    assert_eq!(catalog.book.book_id, "90000000000000000001");
    assert_eq!(catalog.book.title, "Synthetic Book");
    assert_eq!(catalog.book.author, "Synthetic Author");
    let chapters: Vec<_> = catalog
        .chapters
        .iter()
        .map(|chapter| {
            (
                chapter.item_id.as_str(),
                chapter.title.as_str(),
                chapter.chapter_index,
            )
        })
        .collect();
    assert_eq!(
        chapters,
        vec![
            ("90000000000000000009", "Synthetic Chapter A", 0),
            ("90000000000000000002", "Synthetic Chapter B", 1),
        ]
    );
}

#[test]
fn detail_allows_missing_or_null_optional_fields_and_ignores_ancillary_fields() {
    for data in [
        json!({"book_id":"synthetic-book", "book_name":"Title", "author":"Author"}),
        json!({"book_id":"synthetic-book", "book_name":"Title", "author":"Author",
            "word_number":null, "serial_count":null, "creation_status":null,
            "author_info":{"user_name":"Synthetic"}}),
    ] {
        let detail =
            parse_detail(&json!({"code":0,"message":"ok","data":data}).to_string()).unwrap();
        assert_eq!(detail.word_number, None);
        assert_eq!(detail.serial_count, None);
        assert_eq!(detail.creation_status, None);
    }
}

#[test]
fn catalog_rejects_duplicate_string_ids_without_echoing_rows() {
    let mut value: Value = serde_json::from_str(CATALOG).unwrap();
    value["data"]["item_data_list"] = json!([
        {"item_id":"SYNTHETIC_PRIVATE", "title":"First"},
        {"item_id":"other", "title":"Middle"},
        {"item_id":"SYNTHETIC_PRIVATE", "title":"Later"}
    ]);
    let error = parse_catalog(&value.to_string()).unwrap_err();
    assert_eq!(error, ParseError::InvalidShape);
    assert!(!format!("{error} {error:?}").contains("SYNTHETIC_PRIVATE"));
}

#[test]
fn catalog_rejects_explicit_continuation_at_root_or_data_without_token_semantics() {
    for field in [
        "has_more",
        "has_next",
        "cursor",
        "next_cursor",
        "next_page",
        "page_token",
        "next_page_token",
        "continuation_token",
    ] {
        for metadata in [
            json!(true),
            json!(false),
            json!(0),
            json!(""),
            Value::Null,
            json!("SYNTHETIC_PRIVATE"),
            json!({"token":"SYNTHETIC_PRIVATE"}),
        ] {
            for at_root in [true, false] {
                let mut value: Value = serde_json::from_str(CATALOG).unwrap();
                let object = if at_root {
                    &mut value
                } else {
                    &mut value["data"]
                };
                object[field] = metadata.clone();
                let error = parse_catalog(&value.to_string()).unwrap_err();
                assert_eq!(error, ParseError::InvalidShape);
                assert!(!format!("{error} {error:?}").contains("SYNTHETIC_PRIVATE"));
            }
        }
    }
}

#[test]
fn catalog_without_continuation_keeps_ancillary_metadata_and_exact_distinct_ids() {
    let mut value: Value = serde_json::from_str(CATALOG).unwrap();
    value["ban_recover"] = json!(false);
    value["data"]["additional_item_data_list"] = Value::Null;
    value["data"]["catalog_data"] = json!([]);
    value["data"]["origin_chapter_ad_status"] = json!(0);
    value["data"]["book_info"]["serial_count"] = json!("2");
    // Only exact keys at envelope/catalog-data level are admission signals.
    value["data"]["book_info"]["cursor"] = json!("ancillary");
    value["data"]["cursor_description"] = json!("ancillary");
    value["data"]["item_data_list"][0]["item_id"] = json!("01");
    value["data"]["item_data_list"][1]["item_id"] = json!("1");
    let catalog = parse_catalog(&value.to_string()).unwrap();
    assert_eq!(catalog.chapters[0].item_id, "01");
    assert_eq!(catalog.chapters[1].item_id, "1");
}

#[test]
fn catalog_accepts_secondary_catalog_rows_without_using_them_as_chapters() {
    let mut value: Value = serde_json::from_str(CATALOG).unwrap();
    value["data"]["catalog_data"] = json!([
        {"catalog_id":"synthetic-volume", "catalog_title":"Volume", "item_id":"other-item"}
    ]);
    let catalog = parse_catalog(&value.to_string()).unwrap();
    assert_eq!(catalog.chapters.len(), 2);
    assert_eq!(catalog.chapters[0].item_id, "90000000000000000009");
}

#[test]
fn business_code_is_checked_before_success_data_shape_and_diagnostics_are_sanitized() {
    type Parser = fn(&str) -> Result<(), ParseError>;
    let parsers: [Parser; 2] = [
        |input| parse_detail(input).map(|_| ()),
        |input| parse_catalog(input).map(|_| ()),
    ];
    for parse in parsers {
        let error = parse(r#"{"code":101104,"message":"SYNTHETIC_PRIVATE","next_cursor":"SYNTHETIC_PRIVATE","data":{"item_list":[],"book_info":{}}}"#).unwrap_err();
        assert_eq!(error, ParseError::Business { code: 101104 });
        assert!(!format!("{error} {error:?}").contains("SYNTHETIC_PRIVATE"));
    }
}

#[test]
fn malformed_json_is_distinct_from_invalid_envelope() {
    assert_eq!(parse_detail("{broken"), Err(ParseError::InvalidJson));
    for value in [
        json!(null),
        json!([]),
        json!({"code":"0","message":"ok","data":{}}),
        json!({"code":false,"message":"ok","data":{}}),
        json!({"code":0.0,"message":"ok","data":{}}),
        json!({"message":"ok","data":{}}),
        json!({"code":0,"data":{}}),
        json!({"code":0,"message":"ok"}),
    ] {
        assert_eq!(
            parse_detail(&value.to_string()),
            Err(ParseError::InvalidShape)
        );
    }
}

#[test]
fn detail_rejects_missing_blank_or_wrongly_typed_required_metadata() {
    for field in ["book_id", "book_name", "author"] {
        for invalid in [Value::Null, json!(123), json!(""), json!("  ")] {
            let mut value: Value = serde_json::from_str(DETAIL).unwrap();
            value["data"][field] = invalid;
            assert_eq!(
                parse_detail(&value.to_string()),
                Err(ParseError::InvalidShape)
            );
        }
        let mut value: Value = serde_json::from_str(DETAIL).unwrap();
        value["data"].as_object_mut().unwrap().remove(field);
        assert_eq!(
            parse_detail(&value.to_string()),
            Err(ParseError::InvalidShape)
        );
    }
    let mut value: Value = serde_json::from_str(DETAIL).unwrap();
    value["data"]["word_number"] = json!(1200);
    assert_eq!(
        parse_detail(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
    value["data"] =
        json!({"book_info":{"book_id":"synthetic-book","book_name":"Title","author":"Author"}});
    assert_eq!(
        parse_detail(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
}

#[test]
fn catalog_rejects_missing_primary_list_or_invalid_rows_instead_of_falling_back() {
    for invalid in [
        Value::Null,
        json!({}),
        json!([{"item_id":12,"title":"Title"}]),
        json!([{"item_id":"synthetic-item","title":" "}]),
        json!([{"item_id":"","title":"Title"}]),
        json!([{"item_id":"synthetic-item"}]),
    ] {
        let mut value: Value = serde_json::from_str(CATALOG).unwrap();
        value["data"]["item_data_list"] = invalid;
        assert_eq!(
            parse_catalog(&value.to_string()),
            Err(ParseError::InvalidShape)
        );
    }
    let mut value: Value = serde_json::from_str(CATALOG).unwrap();
    value["data"]
        .as_object_mut()
        .unwrap()
        .remove("item_data_list");
    assert_eq!(
        parse_catalog(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
    value["data"]["item_data_list"] = json!([]);
    assert!(
        parse_catalog(&value.to_string())
            .unwrap()
            .chapters
            .is_empty()
    );
    value["data"]["book_info"] = json!({});
    assert_eq!(
        parse_catalog(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
}

#[test]
fn shape_errors_do_not_echo_response_values() {
    let error = parse_detail(r#"{"code":0,"message":"SYNTHETIC_PRIVATE","data":{"book_id":"SYNTHETIC_PRIVATE","book_name":{},"author":"Author"}}"#).unwrap_err();
    assert_eq!(error, ParseError::InvalidShape);
    assert!(!format!("{error} {error:?}").contains("SYNTHETIC_PRIVATE"));
}

// These tests catch URL/header/body mutation after signing, implicit retries or
// redirects, unbounded responses/deadlines, and unsafe diagnostics. Only the
// external native signer is replaced; HTTP dispatch uses a real loopback socket.
mod transport {
    use super::*;
    use hongguo_reader_demo::{
        api::{ApiClient, ApiConfig, ApiError, Url},
        model::{BookDetail, CatalogPage},
        signer::{HeaderMap, Signer, SignerConfig, SignerError},
    };
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    const FAKE_SIGNER: &str = r#"
import sys, json
mode = sys.argv[1]
count = 0
for line in sys.stdin:
    r = json.loads(line)
    count += 1
    if mode == 'error':
        out = {'id':r['id'], 'error':{'kind':'sign','message':'PRIVATE_MARKER'}}
    else:
        # Return exact inputs in a hex frame, decoded only inside local tests.
        payload = json.dumps({'url':r['url'], 'headers':r['headers']}, separators=(',',':')).encode().hex()
        headers = {'X-Test-Signed':payload, 'X-Test-Sequence':str(count), 'X-Gorgon':'synthetic-security-result'}
        if mode == 'collision': headers['User-Agent'] = 'PRIVATE_MARKER'
        if mode == 'framing': headers['Content-Length'] = '999'
        if mode.startswith('encoding:'): headers['Content-Encoding'] = mode.split(':', 1)[1]
        out = {'id':r['id'], 'headers':headers}
    print(json.dumps(out), flush=True)
"#;

    fn client(mode: &str, max_response_bytes: usize, timeout: Duration) -> ApiClient {
        let signer = Signer::start(SignerConfig {
            program: "python3".into(),
            args: vec!["-u".into(), "-c".into(), FAKE_SIGNER.into(), mode.into()],
            env: [
                ("HG_DEVICE_ID".into(), "12345".into()),
                ("HG_INSTALL_ID".into(), "67890".into()),
            ]
            .into(),
            ..SignerConfig::default()
        })
        .unwrap();
        ApiClient::new(
            signer,
            ApiConfig {
                connect_timeout: Duration::from_secs(1),
                request_timeout: timeout,
                max_response_bytes,
                ..ApiConfig::default()
            },
        )
        .unwrap()
    }

    struct Wire {
        method: String,
        target: String,
        headers: HeaderMap,
        body: Vec<u8>,
    }

    fn read_request(stream: &mut TcpStream) -> Wire {
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let parts: Vec<_> = line.split_whitespace().collect();
        let (method, target) = (parts[0].to_owned(), parts[1].to_owned());
        let mut headers = HeaderMap::new();
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.trim_end().split_once(':').unwrap();
            headers.append(
                http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.trim().parse().unwrap(),
            );
        }
        let length = headers
            .get("content-length")
            .map_or(0, |v| v.to_str().unwrap().parse().unwrap());
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        Wire {
            method,
            target,
            headers,
            body,
        }
    }

    fn accept_request(listener: &TcpListener) -> TcpStream {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    return stream;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "mock server received no request before accept deadline"
                    );
                    thread::sleep(Duration::from_millis(2));
                }
                Err(error) => panic!("mock server accept failed: {}", error.kind()),
            }
        }
    }

    fn server(
        response: Vec<u8>,
        delay: Duration,
    ) -> (Url, mpsc::Receiver<Wire>, thread::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!(
            "http://{}/a?x=%2f&x=2+3&device_id=12345&iid=67890",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let mut stream = accept_request(&listener);
            tx.send(read_request(&mut stream)).unwrap();
            thread::sleep(delay);
            let _ = stream.write_all(&response);
            drop(stream);
            listener.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + Duration::from_millis(150);
            let mut extras = 0;
            while Instant::now() < deadline {
                if let Ok((mut stream, _)) = listener.accept() {
                    extras += 1;
                    let _ = stream.write_all(
                        b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
                thread::sleep(Duration::from_millis(2));
            }
            extras
        });
        (url, rx, handle)
    }

    fn response(status: u16, body: &[u8]) -> Vec<u8> {
        let mut bytes = format!(
            "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }

    #[test]
    fn mock_server_fails_within_deadline_when_no_request_arrives() {
        let (_url, rx, handle) = server(response(200, b"{}"), Duration::ZERO);
        let start = Instant::now();
        // This watchdog also keeps this regression test bounded if initial
        // accept accidentally becomes blocking again.
        assert!(
            matches!(
                rx.recv_timeout(Duration::from_secs(3)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            ),
            "mock server did not fail before the watchdog deadline"
        );
        assert!(start.elapsed() < Duration::from_secs(3));
        let panic = handle
            .join()
            .expect_err("missing request must fail the mock server");
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(message.contains("mock server received no request before accept deadline"));
    }

    fn assert_signed_wire(wire: &Wire, url: &Url) {
        let encoded = wire.headers["x-test-signed"].to_str().unwrap();
        let bytes: Vec<u8> = encoded
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect();
        let signed: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(signed["url"] == url.as_str(), "signed URL changed");
        assert_eq!(wire.target, "/a?x=%2f&x=2+3&device_id=12345&iid=67890");
        let mut sent = serde_json::Map::new();
        for (name, value) in &wire.headers {
            if !name.as_str().starts_with("x-test-") && name != "x-gorgon" {
                sent.insert(name.to_string(), json!(value.to_str().unwrap()));
            }
        }
        assert!(
            signed["headers"] == Value::Object(sent),
            "signed headers changed on wire"
        );
        assert!(
            wire.headers["x-gorgon"] == "synthetic-security-result",
            "security header was not merged"
        );
    }

    #[test]
    fn get_signs_the_exact_wire_request_and_decodes_detail_and_catalog() {
        let mut api = client("ok", 8192, Duration::from_secs(2));
        let (url, rx, server) = server(response(200, DETAIL.as_bytes()), Duration::ZERO);
        let mut headers = HeaderMap::new();
        headers.insert("x-input", "synthetic input spaces".parse().unwrap());
        let detail: BookDetail = api.get_json(url.clone(), headers).unwrap();
        assert_eq!(detail.book.title, "Synthetic Book");
        let wire = rx.recv().unwrap();
        assert_eq!(wire.method, "GET");
        assert!(wire.body.is_empty());
        assert_signed_wire(&wire, &url);
        assert_eq!(wire.headers["x-input"], "synthetic input spaces");
        assert_eq!(wire.headers["x-test-sequence"], "1");
        assert_eq!(server.join().unwrap(), 0);

        let (url, rx, server) = self::server(response(200, CATALOG.as_bytes()), Duration::ZERO);
        let catalog: CatalogPage = api.get_json(url.clone(), HeaderMap::new()).unwrap();
        assert_eq!(catalog.chapters.len(), 2);
        assert_eq!(catalog.chapters[1].chapter_index, 1);
        let wire = rx.recv().unwrap();
        assert_signed_wire(&wire, &url);
        assert_eq!(wire.headers["x-test-sequence"], "2");
        assert_eq!(server.join().unwrap(), 0);
    }

    #[test]
    fn post_serializes_once_and_signs_stub_type_and_length_before_send() {
        let (url, rx, server) = server(
            response(
                200,
                br#"{"code":0,"message":"ok","data":{"accepted":true}}"#,
            ),
            Duration::ZERO,
        );
        let mut api = client("ok", 8192, Duration::from_secs(2));
        let body = KeyRegisterRequest {
            content: "synthetic-wrapped-content".into(),
            keyver: 1,
        };
        let result: Value = api.post_json(url.clone(), HeaderMap::new(), &body).unwrap();
        assert_eq!(result, json!({"accepted":true}));
        let wire = rx.recv().unwrap();
        assert_eq!(wire.method, "POST");
        assert_eq!(
            wire.body,
            br#"{"content":"synthetic-wrapped-content","keyver":1}"#
        );
        assert_eq!(
            wire.headers["content-type"],
            "application/json; charset=utf-8"
        );
        // Independently computed from the literal M0-shape synthetic bytes.
        assert_eq!(
            wire.headers["x-ss-stub"],
            "CE83C4114E9F22C13D7B833250FEA41E"
        );
        assert_signed_wire(&wire, &url);
        assert_eq!(server.join().unwrap(), 0);
    }

    #[test]
    fn empty_success_responses_report_upstream_failure_without_retries() {
        for reply in [
            response(200, b""),
            response(204, b""),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n"
                .to_vec(),
            b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec(),
        ] {
            let (url, rx, server) = server(reply, Duration::ZERO);
            let mut api = client("ok", 1024, Duration::from_secs(2));
            let error = api
                .get_json::<hongguo_reader_demo::api::ChapterResponse>(url, HeaderMap::new())
                .err()
                .expect("an empty chapter response must fail");
            assert_eq!(
                error.to_string(),
                "server returned an empty response; the request may have been rejected upstream"
            );
            assert!(error.source().is_none());
            assert_eq!(rx.recv().unwrap().method, "GET");
            assert_eq!(server.join().unwrap(), 0);
        }
    }

    #[test]
    fn response_errors_are_distinct_bounded_and_redacted_without_retries() {
        let cases = [
            (response(503, b"PRIVATE_MARKER"), ApiError::Http { status: 503 }),
            (response(200, br#"{"code":101104,"message":"PRIVATE_MARKER","data":{}}"#), ApiError::Business { code: 101104 }),
            (response(200, b"PRIVATE_MARKER"), ApiError::InvalidJson),
            (response(200, br#"{"code":"0","message":"PRIVATE_MARKER","data":{}}"#), ApiError::InvalidShape),
            (response(200, br#"{"code":0,"message":"ok","data":{}}"#), ApiError::InvalidShape),
            (response(200, br#"{"code":0,"message":"ok","data":{"book_id":" ","book_name":"Title","author":"Author"}}"#), ApiError::InvalidShape),
            (response(200, &[b'x'; 1025]), ApiError::ResponseTooLarge),
            (b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n401\r\n".iter().copied().chain([b'x'; 1025]).chain(b"\r\n0\r\n\r\n".iter().copied()).collect(), ApiError::ResponseTooLarge),
            (b"HTTP/1.1 302 Found\r\nLocation: /redirect?PRIVATE_MARKER\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(), ApiError::Http { status: 302 }),
        ];
        for (response, expected) in cases {
            let (url, rx, server) = server(response, Duration::ZERO);
            let mut api = client("ok", 1024, Duration::from_secs(2));
            let error = api
                .get_json::<BookDetail>(url, HeaderMap::new())
                .unwrap_err();
            assert_eq!(error, expected);
            assert!(!format!("{error} {error:?}").contains("PRIVATE_MARKER"));
            assert!(error.source().is_none());
            let _ = rx.recv().unwrap();
            assert_eq!(server.join().unwrap(), 0);
        }
    }

    #[test]
    fn slow_response_times_out_and_post_is_never_replayed() {
        let (url, rx, server) = server(response(200, b"{}"), Duration::from_millis(300));
        let mut api = client("ok", 1024, Duration::from_millis(100));
        let start = Instant::now();
        assert_eq!(
            api.post_json::<Value, _>(url, HeaderMap::new(), &json!({})),
            Err(ApiError::Timeout)
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(rx.recv().unwrap().method, "POST");
        assert_eq!(server.join().unwrap(), 0);
    }

    #[test]
    fn signing_failure_or_header_mutation_sends_nothing() {
        for (mode, expected) in [
            ("error", ApiError::Signer(SignerError::Sign)),
            ("collision", ApiError::SignatureHeaders),
            ("framing", ApiError::SignatureHeaders),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = Url::parse(&format!(
                "http://{}/?PRIVATE_MARKER&device_id=12345&iid=67890",
                listener.local_addr().unwrap()
            ))
            .unwrap();
            let mut api = client(mode, 1024, Duration::from_secs(1));
            assert_eq!(api.get_json::<Value>(url, HeaderMap::new()), Err(expected));
            listener.set_nonblocking(true).unwrap();
            assert!(listener.accept().is_err());
        }
    }

    #[test]
    fn caller_payload_encoding_is_rejected_before_signing_or_http() {
        for encoding in ["gzip", "br", "identity", "gzip, br", ""] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = Url::parse(&format!(
                "http://{}/?device_id=12345&iid=67890",
                listener.local_addr().unwrap()
            ))
            .unwrap();
            // Any sign invocation returns Signer(Sign), distinguishing early
            // validation from a failure after signing was attempted.
            let mut api = client("error", 1024, Duration::from_millis(100));
            let mut headers = HeaderMap::new();
            headers.insert("content-encoding", encoding.parse().unwrap());
            assert_eq!(
                api.post_json::<Value, _>(url, headers, &json!({"synthetic":true})),
                Err(ApiError::InvalidRequest)
            );
            listener.set_nonblocking(true).unwrap();
            assert!(
                matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
            );
        }
    }

    #[test]
    fn signer_cannot_introduce_payload_encoding_or_send_http() {
        for encoding in ["gzip", "br", "identity"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = Url::parse(&format!(
                "http://{}/?device_id=12345&iid=67890",
                listener.local_addr().unwrap()
            ))
            .unwrap();
            let mut api = client(
                &format!("encoding:{encoding}"),
                1024,
                Duration::from_millis(100),
            );
            assert_eq!(
                api.post_json::<Value, _>(url, HeaderMap::new(), &json!({"synthetic":true})),
                Err(ApiError::SignatureHeaders)
            );
            listener.set_nonblocking(true).unwrap();
            assert!(
                matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
            );
        }
    }

    #[test]
    fn invalid_urls_and_unsafe_input_headers_are_rejected_locally() {
        let mut api = client("error", 1024, Duration::from_secs(1));
        for raw in [
            "http://example.invalid/",
            "https://user:PRIVATE_MARKER@example.invalid/",
            "https://example.invalid/#PRIVATE_MARKER",
        ] {
            assert_eq!(
                api.get_json::<Value>(Url::parse(raw).unwrap(), HeaderMap::new()),
                Err(ApiError::InvalidRequest)
            );
        }
        for (name, value) in [
            ("host", "wrong.invalid"),
            ("transfer-encoding", "chunked"),
            ("x-gorgon", "stale"),
            ("accept-encoding", "gzip"),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(
                http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
            assert_eq!(
                api.get_json::<Value>(Url::parse("http://127.0.0.1:1/").unwrap(), headers),
                Err(ApiError::InvalidRequest)
            );
        }
    }

    #[test]
    fn configuration_rejects_unbounded_limits() {
        for config in [
            ApiConfig {
                request_timeout: Duration::ZERO,
                ..ApiConfig::default()
            },
            ApiConfig {
                connect_timeout: Duration::ZERO,
                ..ApiConfig::default()
            },
            ApiConfig {
                max_response_bytes: 0,
                ..ApiConfig::default()
            },
            ApiConfig {
                max_response_bytes: 64 * 1024 * 1024 + 1,
                ..ApiConfig::default()
            },
            ApiConfig {
                request_timeout: Duration::from_secs(301),
                ..ApiConfig::default()
            },
            ApiConfig {
                root_certificate_pem: Some(b"PRIVATE_MARKER".to_vec()),
                ..ApiConfig::default()
            },
        ] {
            let signer = Signer::start(SignerConfig {
                program: "python3".into(),
                args: vec!["-c".into(), "pass".into()],
                ..SignerConfig::default()
            })
            .unwrap();
            assert!(matches!(
                ApiClient::new(signer, config),
                Err(ApiError::Config)
            ));
        }
    }

    #[test]
    fn body_deadline_and_truncated_body_are_safe_transport_failures() {
        for (raw, expected) in [
            (b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nPRIVATE_MARKER".to_vec(), ApiError::Transport),
            (b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\n".to_vec(), ApiError::Timeout),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = Url::parse(&format!("http://{}/?device_id=12345&iid=67890", listener.local_addr().unwrap())).unwrap();
            let stall = expected == ApiError::Timeout;
            let handle = thread::spawn(move || {
                let mut stream = accept_request(&listener);
                let _ = read_request(&mut stream);
                stream.write_all(&raw).unwrap();
                if stall { thread::sleep(Duration::from_millis(300)); }
            });
            let mut api = client("ok", 1024, Duration::from_millis(100));
            let error = api.get_json::<Value>(url, HeaderMap::new()).unwrap_err();
            assert_eq!(error, expected);
            assert!(!format!("{error} {error:?}").contains("PRIVATE_MARKER"));
            handle.join().unwrap();
        }
    }

    #[test]
    fn response_at_exact_limit_is_accepted() {
        let body = br#"{"code":0,"message":"ok","data":42}"#;
        let (url, rx, server) = server(response(200, body), Duration::ZERO);
        let mut api = client("ok", body.len(), Duration::from_secs(2));
        assert_eq!(api.get_json::<u32>(url, HeaderMap::new()), Ok(42));
        let _ = rx.recv().unwrap();
        assert_eq!(server.join().unwrap(), 0);
    }

    #[test]
    fn dropped_post_connection_is_not_replayed() {
        let (url, rx, server) = server(Vec::new(), Duration::ZERO);
        let mut api = client("ok", 1024, Duration::from_secs(2));
        assert_eq!(
            api.post_json::<Value, _>(url, HeaderMap::new(), &json!({"synthetic":true})),
            Err(ApiError::Transport)
        );
        assert_eq!(rx.recv().unwrap().method, "POST");
        assert_eq!(server.join().unwrap(), 0);
    }

    #[test]
    fn serialization_error_is_redacted_before_any_sign_or_send() {
        struct BadBody;
        impl serde::Serialize for BadBody {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("PRIVATE_MARKER"))
            }
        }
        let mut api = client("error", 1024, Duration::from_secs(1));
        assert_eq!(
            api.post_json::<Value, _>(
                Url::parse("http://127.0.0.1:1/").unwrap(),
                HeaderMap::new(),
                &BadBody
            ),
            Err(ApiError::InvalidRequest)
        );
    }

    #[test]
    fn post_body_is_serialized_only_once_before_signing() {
        struct Once(std::cell::Cell<bool>);
        impl serde::Serialize for Once {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                if self.0.replace(true) {
                    return Err(serde::ser::Error::custom("body serialized twice"));
                }
                serializer.serialize_str("synthetic-once")
            }
        }
        let (url, rx, server) = server(
            response(200, br#"{"code":0,"message":"ok","data":true}"#),
            Duration::ZERO,
        );
        let mut api = client("ok", 1024, Duration::from_secs(2));
        assert_eq!(
            api.post_json::<bool, _>(
                url.clone(),
                HeaderMap::new(),
                &Once(std::cell::Cell::new(false))
            ),
            Ok(true)
        );
        let wire = rx.recv().unwrap();
        assert_eq!(wire.body, br#""synthetic-once""#);
        assert_signed_wire(&wire, &url);
        assert_eq!(server.join().unwrap(), 0);
    }
    use std::error::Error;
}

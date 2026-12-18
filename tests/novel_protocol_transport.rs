use hongguo_reader_demo::novel_protocol::{ProtocolError, transport::*};
use http::{HeaderMap, Method};
fn request() -> PreparedRequest {
    let mut headers = HeaderMap::new();
    headers.insert("host", API_HOST.parse().unwrap());
    PreparedRequest {
        method: Method::GET,
        url: format!("https://{API_HOST}/reading/reader/full/v?item_id=123"),
        headers,
        body: None,
    }
}
#[test]
fn transport_accepts_only_approved_final_requests() {
    assert!(request().validate().is_ok());
    for url in [
        "http://api5-normal-sinfonlinea.fqnovel.com/reading/reader/full/v",
        "https://user:password@api5-normal-sinfonlinea.fqnovel.com/reading/reader/full/v",
        "https://example.org/reading/reader/full/v",
        "https://api5-normal-sinfonlinea.fqnovel.com/unknown",
        "https://api5-normal-sinfonlinea.fqnovel.com/reading/reader/full/v#secret",
    ] {
        let mut r = request();
        r.url = url.into();
        assert_eq!(r.validate().err(), Some(ProtocolError::InvalidInput));
    }
}
#[test]
fn transport_rejects_accounts_and_body_header_mismatches() {
    for (name, value) in [
        ("authorization", "Bearer PRIVATE_MARKER"),
        ("cookie", "sessionid=PRIVATE_MARKER"),
        ("host", "example.org"),
        ("content-length", "100"),
    ] {
        let mut r = request();
        r.headers.insert(
            http::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
            value.parse().unwrap(),
        );
        assert_eq!(r.validate().err(), Some(ProtocolError::InvalidInput));
    }
    let mut r = request();
    r.body = Some(vec![0; MAX_BYTES + 1]);
    assert_eq!(r.validate().err(), Some(ProtocolError::TooLarge));
}

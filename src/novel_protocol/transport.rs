use super::ProtocolError;
use http::{HeaderMap, Method};
use std::{io::Read, time::Duration};

pub const API_HOST: &str = "api5-normal-sinfonlinea.fqnovel.com";
pub const REGISTER_HOST: &str = "log5-applog-lq.fqnovel.com";
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub struct PreparedRequest {
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    pub body: Option<Vec<u8>>,
}
pub struct WireResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub set_cookie: Vec<String>,
}
pub trait Transport: Send + Sync {
    fn execute(&self, request: PreparedRequest) -> Result<WireResponse, ProtocolError>;
}
pub struct HttpTransport {
    client: reqwest::blocking::Client,
    #[cfg(test)]
    origin: Option<String>,
}
impl HttpTransport {
    pub fn with_ca(ca: Option<&[u8]>) -> Result<Self, ProtocolError> {
        let mut builder = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .http1_only()
            .no_proxy();
        if let Some(bytes) = ca {
            if bytes.len() > 65536 {
                return Err(ProtocolError::TooLarge);
            }
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            let text = std::str::from_utf8(bytes)
                .map_err(|_| ProtocolError::InvalidInput)?
                .trim();
            let encoded = text
                .strip_prefix("-----BEGIN CERTIFICATE-----")
                .and_then(|v| v.strip_suffix("-----END CERTIFICATE-----"))
                .ok_or(ProtocolError::InvalidInput)?;
            let encoded: String = encoded
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            let der = STANDARD
                .decode(encoded)
                .map_err(|_| ProtocolError::InvalidInput)?;
            if der.len() < 64 || der.first() != Some(&0x30) {
                return Err(ProtocolError::InvalidInput);
            }
            let certificate =
                reqwest::Certificate::from_der(&der).map_err(|_| ProtocolError::InvalidInput)?;
            builder = builder.add_root_certificate(certificate);
        }
        let client = builder.build().map_err(|_| {
            if ca.is_some() {
                ProtocolError::InvalidInput
            } else {
                ProtocolError::Transport
            }
        })?;
        Ok(Self {
            client,
            #[cfg(test)]
            origin: None,
        })
    }
    #[cfg(test)]
    pub(crate) fn for_test(origin: String) -> Result<Self, ProtocolError> {
        let mut transport = Self::new()?;
        transport.origin = Some(origin);
        Ok(transport)
    }
    pub fn new() -> Result<Self, ProtocolError> {
        let ca = std::env::var_os("HG_NOVEL_CA_CERT")
            .map(|path| {
                let path = std::path::PathBuf::from(path);
                if !path.is_absolute() {
                    return Err(ProtocolError::InvalidInput);
                }
                let mut options = std::fs::OpenOptions::new();
                options.read(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
                }
                let file = options.open(path).map_err(|_| ProtocolError::Storage)?;
                if !file
                    .metadata()
                    .map_err(|_| ProtocolError::Storage)?
                    .is_file()
                {
                    return Err(ProtocolError::InvalidInput);
                }
                let mut bytes = Vec::new();
                file.take(65537)
                    .read_to_end(&mut bytes)
                    .map_err(|_| ProtocolError::Storage)?;
                if bytes.len() > 65536 {
                    return Err(ProtocolError::TooLarge);
                }
                Ok(bytes)
            })
            .transpose()?;
        Self::with_ca(ca.as_deref())
    }
}
impl PreparedRequest {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.body.as_ref().is_some_and(|b| b.len() > MAX_BYTES) || self.url.len() > 1024 * 1024 {
            return Err(ProtocolError::TooLarge);
        }
        let url = url::Url::parse(&self.url).map_err(|_| ProtocolError::InvalidInput)?;
        let host = url.host_str().ok_or(ProtocolError::InvalidInput)?;
        let permitted = match (host, url.path(), &self.method) {
            (REGISTER_HOST, "/service/2/device_register/", &Method::POST) => true,
            (API_HOST, "/reading/crypt/registerkey", &Method::POST) => true,
            (
                API_HOST,
                "/reading/bookapi/detail/v/"
                | "/reading/bookapi/search/rank_list/v/"
                | "/reading/bookapi/search/search/v/"
                | "/reading/bookapi/new_category/landing/v/"
                | "/reading/bookapi/new_category/cell/v/"
                | "/reading/bookapi/directory/all_items/v/"
                | "/reading/reader/full/v",
                &Method::GET,
            ) => true,
            _ => false,
        };
        if !permitted
            || url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.port().is_some()
            || url.as_str() != self.url
        {
            return Err(ProtocolError::InvalidInput);
        }
        if self.headers.get_all("host").iter().count() != 1
            || self.headers.get("host").and_then(|v| v.to_str().ok()) != Some(host)
        {
            return Err(ProtocolError::InvalidInput);
        }
        if (self.method == Method::GET && self.body.is_some())
            || (self.method == Method::POST && self.body.as_ref().is_none_or(|b| b.is_empty()))
        {
            return Err(ProtocolError::InvalidInput);
        }
        for name in self.headers.keys() {
            if !matches!(
                name.as_str(),
                "host"
                    | "user-agent"
                    | "accept"
                    | "accept-encoding"
                    | "content-type"
                    | "content-length"
                    | "content-encoding"
                    | "cookie"
                    | "log-encode-type"
                    | "tt-data"
                    | "sdk-version"
                    | "passport-sdk-version"
                    | "x-vc-bdturing-sdk-version"
                    | "x-ss-dp"
                    | "x-ss-stub"
                    | "x-ss-req-ticket"
                    | "x-reading-request"
                    | "x-xs-from-web"
                    | "lc"
                    | "x-tt-dt"
                    | "x-tt-request-tag"
                    | "x-khronos"
                    | "x-ladon"
                    | "x-argus"
                    | "x-gorgon"
                    | "x-helios"
                    | "x-medusa"
            ) || self.headers.get_all(name).iter().count() != 1
            {
                return Err(ProtocolError::InvalidInput);
            }
        }
        if let Some(length) = self.headers.get("content-length") {
            if length.to_str().ok().and_then(|v| v.parse::<usize>().ok())
                != Some(self.body.as_ref().map_or(0, Vec::len))
            {
                return Err(ProtocolError::InvalidInput);
            }
        }
        if let Some(cookie) = self.headers.get("cookie") {
            let cookie = cookie.to_str().map_err(|_| ProtocolError::InvalidInput)?;
            if cookie.len() > 16384 {
                return Err(ProtocolError::TooLarge);
            }
            for component in cookie.split(';') {
                let (name, value) = component
                    .trim()
                    .split_once('=')
                    .ok_or(ProtocolError::InvalidInput)?;
                let allowed = match name {
                    "passport_csrf_token" | "passport_csrf_token_default" => value.is_empty(),
                    "ttreq" | "store-region" | "store-region-src" => {
                        super::profile::safe_cookie(value)
                    }
                    "install_id" => {
                        super::client_id(value)
                            && url
                                .query_pairs()
                                .find(|(k, _)| k == "iid")
                                .is_none_or(|(_, iid)| iid == value)
                    }
                    _ => false,
                };
                if !allowed {
                    return Err(ProtocolError::InvalidInput);
                }
            }
        }
        Ok(())
    }
}
impl Transport for HttpTransport {
    fn execute(&self, request: PreparedRequest) -> Result<WireResponse, ProtocolError> {
        request.validate()?;
        let target = request.url;
        #[cfg(test)]
        let target = if let Some(origin) = &self.origin {
            let url = url::Url::parse(&target).map_err(|_| ProtocolError::InvalidInput)?;
            format!(
                "{}{}{}",
                origin,
                url.path(),
                url.query().map(|q| format!("?{q}")).unwrap_or_default()
            )
        } else {
            target
        };
        let mut builder = self
            .client
            .request(request.method, &target)
            .headers(request.headers);
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let mut response = builder.send().map_err(|e| {
            if e.is_timeout() {
                ProtocolError::Timeout
            } else {
                ProtocolError::Transport
            }
        })?;
        let status = response.status().as_u16();
        if !response.status().is_success() {
            return Err(ProtocolError::Http(status));
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_BYTES as u64)
        {
            return Err(ProtocolError::TooLarge);
        }
        let set_cookie = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|v| {
                v.to_str()
                    .map(str::to_owned)
                    .map_err(|_| ProtocolError::InvalidResponse)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let coding = response
            .headers()
            .get("content-encoding")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("identity")
            .to_owned();
        let mut body = Vec::new();
        response
            .by_ref()
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut body)
            .map_err(read_error)?;
        if body.len() > MAX_BYTES {
            return Err(ProtocolError::TooLarge);
        }
        if coding == "gzip" {
            let mut decoded = Vec::new();
            flate2::read::GzDecoder::new(body.as_slice())
                .take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut decoded)
                .map_err(|_| ProtocolError::InvalidResponse)?;
            body = decoded;
        } else if coding != "identity" {
            return Err(ProtocolError::InvalidResponse);
        }
        if body.len() > MAX_BYTES {
            return Err(ProtocolError::TooLarge);
        }
        if body.is_empty() {
            return Err(ProtocolError::EmptyResponse);
        }
        Ok(WireResponse {
            status,
            body,
            set_cookie,
        })
    }
}
fn read_error(e: std::io::Error) -> ProtocolError {
    if e.kind() == std::io::ErrorKind::TimedOut
        || e.get_ref()
            .and_then(|e| e.downcast_ref::<reqwest::Error>())
            .is_some_and(|e| e.is_timeout())
    {
        ProtocolError::Timeout
    } else {
        ProtocolError::Transport
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn explicit_ca_rejects_malformed_and_oversized_certificates() {
        assert_eq!(
            HttpTransport::with_ca(Some(b"PRIVATE_MARKER")).err(),
            Some(ProtocolError::InvalidInput)
        );
        assert_eq!(
            HttpTransport::with_ca(Some(&vec![0; 65537])).err(),
            Some(ProtocolError::TooLarge)
        );
    }
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::mpsc,
        thread,
        time::Instant,
    };
    fn request() -> PreparedRequest {
        let mut headers = HeaderMap::new();
        headers.insert("host", API_HOST.parse().unwrap());
        headers.insert("content-type", "application/json".parse().unwrap());
        headers.insert("cookie", "passport_csrf_token=; passport_csrf_token_default=; store-region=cn; store-region-src=did; install_id=2234567890123456; ttreq=guest".parse().unwrap());
        PreparedRequest {
            method: Method::POST,
            url: format!(
                "https://{API_HOST}/reading/crypt/registerkey?a=%2f&b=hello%20world&a=%2B"
            ),
            headers,
            body: Some(b"{\"synthetic\":true}".to_vec()),
        }
    }
    fn server(response: &[u8]) -> (String, mpsc::Receiver<Vec<u8>>, thread::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        let response = response.to_vec();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut data = Vec::new();
            let mut chunk = [0u8; 2048];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&chunk[..n]);
                if let Some(p) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let text = String::from_utf8_lossy(&data[..p]);
                    let length = text
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length: ")
                                .and_then(|n| n.parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if data.len() >= p + 4 + length {
                        break;
                    }
                }
            }
            tx.send(data).unwrap();
            let _ = stream.write_all(&response);
            drop(stream);
            listener.set_nonblocking(true).unwrap();
            let end = Instant::now() + Duration::from_millis(100);
            let mut extras = 0;
            while Instant::now() < end {
                if listener.accept().is_ok() {
                    extras += 1;
                }
                thread::yield_now();
            }
            extras
        });
        (origin, rx, handle)
    }
    #[test]
    fn post_wire_is_exact_and_never_retried() {
        let (origin,rx,server)=server(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nSet-Cookie: ttreq=guest\r\nSet-Cookie: sessionid=PRIVATE_MARKER\r\nConnection: close\r\n\r\n{}");
        let mut t = HttpTransport::new().unwrap();
        t.origin = Some(origin);
        let r = t.execute(request()).ok().unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"{}");
        assert_eq!(r.set_cookie.len(), 2);
        let wire = rx.recv().unwrap();
        let text = String::from_utf8_lossy(&wire);
        assert!(text.starts_with(
            "POST /reading/crypt/registerkey?a=%2f&b=hello%20world&a=%2B HTTP/1.1\r\n"
        ));
        assert!(text.contains(&format!("host: {API_HOST}\r\n")));
        assert!(wire.ends_with(b"{\"synthetic\":true}"));
        assert!(text.contains("content-length: 18\r\n"));
        assert_eq!(server.join().unwrap(), 0);
    }
    #[test]
    fn empty_oversize_redirect_and_http_failures_are_distinct() {
        for (response, expected) in [
            (
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ProtocolError::EmptyResponse,
            ),
            (
                "HTTP/1.1 200 OK\r\nContent-Length: 8388609\r\nConnection: close\r\n\r\n",
                ProtocolError::TooLarge,
            ),
            (
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ProtocolError::Http(302),
            ),
            (
                "HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ProtocolError::Http(503),
            ),
        ] {
            let (origin, rx, s) = server(response.as_bytes());
            let mut t = HttpTransport::new().unwrap();
            t.origin = Some(origin);
            assert_eq!(t.execute(request()).err(), Some(expected));
            rx.recv().unwrap();
            assert_eq!(s.join().unwrap(), 0);
        }
    }
    #[test]
    fn undeclared_response_size_is_bounded() {
        let mut response = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        response.resize(response.len() + MAX_BYTES + 1, b'x');
        let (origin, rx, s) = server(&response);
        let mut t = HttpTransport::new().unwrap();
        t.origin = Some(origin);
        assert_eq!(t.execute(request()).err(), Some(ProtocolError::TooLarge));
        rx.recv().unwrap();
        assert_eq!(s.join().unwrap(), 0);
    }
    #[test]
    fn stalled_response_maps_timeout_without_post_retry() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut b = [0u8; 4096];
            let n = stream.read(&mut b).unwrap();
            assert!(n > 0);
            thread::sleep(Duration::from_millis(100));
        });
        let mut t = HttpTransport::new().unwrap();
        t.origin = Some(origin);
        t.client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_millis(30))
            .retry(reqwest::retry::never())
            .no_proxy()
            .build()
            .unwrap();
        assert_eq!(t.execute(request()).err(), Some(ProtocolError::Timeout));
        server.join().unwrap();
    }
}

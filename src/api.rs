//! Verified endpoint shapes and bounded, freshly signed synchronous HTTP.

use std::{error::Error, fmt, io::Read, time::Duration};

use http::{HeaderMap, HeaderValue, Method, header};
use md5::{Digest, Md5};
use reqwest::blocking::{Client, Request};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    model::{
        DeviceIdentity, DeviceRegisterRequest, DeviceRegisterResponse, KeyRegisterRequest,
        KeyRegisterResponse, ParseError, RegisteredKey, parse_data,
    },
    signer::{Signer, SignerError},
};

pub use reqwest::Url;

/// Ciphertext only. Metadata is required and restricted to the verified Java
/// branch: crypt_status=0 and text_type=1/2 carry encrypted HTML in the two
/// live-verified books. Neither text type permits plaintext bypass.
#[derive(serde::Deserialize)]
#[serde(try_from = "ChapterWire")]
pub struct EncryptedChapter {
    pub content: String,
    pub compressed: bool,
    pub key_version: i64,
}

/// A current live no-key registration challenge is not encrypted chapter data.
/// It may trigger one guarded registration, followed by a new exact-version GET.
pub enum ChapterResponse {
    Encrypted(EncryptedChapter),
    RegistrationRequired,
}
impl<'de> serde::Deserialize<'de> for ChapterResponse {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if value
            .get("crypt_status")
            .and_then(serde_json::Value::as_u64)
            == Some(2)
        {
            if value
                .get("compress_status")
                .and_then(serde_json::Value::as_u64)
                != Some(0)
                || !matches!(
                    value.get("text_type").and_then(serde_json::Value::as_u64),
                    Some(1 | 2)
                )
                || value.get("key_version").is_some()
                || value
                    .get("content")
                    .and_then(serde_json::Value::as_str)
                    .is_none_or(|s| s.is_empty() || s.len() > 1024)
            {
                return Err(serde::de::Error::custom("invalid chapter challenge"));
            }
            Ok(Self::RegistrationRequired)
        } else {
            serde_json::from_value(value)
                .map(Self::Encrypted)
                .map_err(|_| serde::de::Error::custom("invalid encrypted chapter"))
        }
    }
}

impl fmt::Debug for EncryptedChapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EncryptedChapter [redacted]")
    }
}

#[derive(serde::Deserialize)]
struct ChapterWire {
    content: String,
    compress_status: u8,
    key_version: i64,
    crypt_status: u8,
    text_type: u8,
}

impl TryFrom<ChapterWire> for EncryptedChapter {
    type Error = ParseError;

    fn try_from(wire: ChapterWire) -> Result<Self, Self::Error> {
        if wire.content.is_empty()
            || wire.content.len() > crate::crypto::MAX_CONTENT_B64_BYTES
            || wire.compress_status > 1
            || wire.key_version <= 0
            || wire.crypt_status != 0
            || !matches!(wire.text_type, 1 | 2)
        {
            return Err(ParseError::InvalidShape);
        }
        Ok(Self {
            content: wire.content,
            compressed: wire.compress_status == 1,
            key_version: wire.key_version,
        })
    }
}

/// Offline parsing with the same envelope/error semantics as signed sends.
pub fn parse_chapter(input: &str) -> Result<EncryptedChapter, ApiError> {
    if input.len() > crate::crypto::MAX_CONTENT_B64_BYTES + 64 * 1024 {
        return Err(ApiError::ResponseTooLarge);
    }
    parse_data(input).map_err(|error| match error {
        ParseError::InvalidJson => ApiError::InvalidJson,
        ParseError::InvalidShape => ApiError::InvalidShape,
        ParseError::Business { code } => ApiError::Business { code },
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiError {
    Config,
    InvalidRequest,
    IdentityMismatch,
    UnsupportedPagination,
    Signer(SignerError),
    SignatureHeaders,
    Transport,
    Timeout,
    Http { status: u16 },
    ResponseTooLarge,
    EmptyResponse,
    InvalidJson,
    InvalidShape,
    Business { code: i64 },
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signer(error) => return write!(f, "signing unavailable: {error}"),
            Self::Http { status } => return write!(f, "HTTP error (status {status})"),
            Self::Business { code } => return write!(f, "API business error (code {code})"),
            _ => {}
        }
        f.write_str(match self {
            Self::Config => "invalid HTTP client configuration",
            Self::InvalidRequest => "invalid API request",
            Self::IdentityMismatch => {
                "signer startup identity does not match request; restart required"
            }
            Self::UnsupportedPagination => "catalog pagination is not verified",
            Self::SignatureHeaders => "signer returned conflicting or unsafe headers",
            Self::Transport => "HTTP transport failed",
            Self::Timeout => "HTTP request deadline exceeded",
            Self::ResponseTooLarge => "response exceeds byte limit",
            Self::EmptyResponse => {
                "server returned an empty response; the request may have been rejected upstream"
            }
            Self::InvalidJson => "response is not valid JSON",
            Self::InvalidShape => "response has an invalid shape",
            Self::Signer(_) | Self::Http { .. } | Self::Business { .. } => unreachable!(),
        })
    }
}
impl Error for ApiError {}

/// TLS verification is always enabled. Optional extra PEM roots augment the
/// rustls trust store (e.g. a locally trusted enterprise CA).
pub struct ApiConfig {
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub max_response_bytes: usize,
    pub root_certificate_pem: Option<Vec<u8>>,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(30),
            max_response_bytes: 8 * 1024 * 1024,
            root_certificate_pem: None,
        }
    }
}

/// Owns the persistent signer and transport. No Debug: neither identity URLs,
/// security headers nor sensitive bodies may enter diagnostics.
pub struct ApiClient {
    signer: Signer,
    http: Client,
    max_response_bytes: usize,
    device_origin: Url,
    reading_origin: Url,
    bootstrap_used: bool,
}

/// Only register_device can select the bootstrap exception; public generic
/// methods cannot gain it by choosing a URL path or hostname.
enum SendIdentity {
    Registered,
    Bootstrap,
}

impl ApiClient {
    pub fn new(signer: Signer, config: ApiConfig) -> Result<Self, ApiError> {
        Self::with_registration_origins(
            signer,
            config,
            Url::parse("https://log.snssdk.com").map_err(|_| ApiError::Config)?,
            Url::parse("https://reading.snssdk.com").map_err(|_| ApiError::Config)?,
        )
    }

    /// Alternate registration origins for controlled service deployments/tests.
    /// Non-default origins are restricted to literal loopback HTTP(S).
    pub fn with_registration_origins(
        signer: Signer,
        config: ApiConfig,
        device_origin: Url,
        reading_origin: Url,
    ) -> Result<Self, ApiError> {
        for (origin, expected) in [
            (&device_origin, "log.snssdk.com"),
            (&reading_origin, "reading.snssdk.com"),
        ] {
            let local = matches!(origin.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback())
                || matches!(origin.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback());
            if !((origin.scheme() == "https"
                && origin.host_str() == Some(expected)
                && origin.port().is_none())
                || (local && matches!(origin.scheme(), "http" | "https")))
                || origin.path() != "/"
                || origin.query().is_some()
                || origin.fragment().is_some()
                || !origin.username().is_empty()
                || origin.password().is_some()
            {
                return Err(ApiError::Config);
            }
        }
        if config.connect_timeout.is_zero()
            || config.request_timeout.is_zero()
            || config.connect_timeout > Duration::from_secs(300)
            || config.request_timeout > Duration::from_secs(300)
            || config.max_response_bytes == 0
            || config.max_response_bytes > 64 * 1024 * 1024
        {
            return Err(ApiError::Config);
        }
        let mut builder = Client::builder()
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            // HTTP/1 avoids hidden HTTP/2 replay behavior and framing differences.
            .http1_only()
            .no_proxy();
        if let Some(pem) = config.root_certificate_pem {
            let certificates =
                reqwest::Certificate::from_pem_bundle(&pem).map_err(|_| ApiError::Config)?;
            if certificates.is_empty() {
                return Err(ApiError::Config);
            }
            for certificate in certificates {
                builder = builder.add_root_certificate(certificate);
            }
        }
        let http = builder.build().map_err(|_| ApiError::Config)?;
        Ok(Self {
            signer,
            http,
            max_response_bytes: config.max_response_bytes,
            device_origin,
            reading_origin,
            bootstrap_used: false,
        })
    }

    /// Signed once, sent once. Bootstrap is not a reading API envelope.
    pub fn register_device(
        &mut self,
        body: &DeviceRegisterRequest,
        request_id: &str,
    ) -> Result<DeviceRegisterResponse, ApiError> {
        let mut url = self.device_origin.clone();
        url.set_path("/service/2/device_register/");
        url.query_pairs_mut().extend_pairs([
            ("aid", "8662"),
            ("app_name", "novelread"),
            ("device_platform", "android"),
            ("version_code", "74332"),
            ("channel", "huawei_8662_64"),
            ("req_id", request_id),
        ]);
        let bytes = serde_json::to_vec(body).map_err(|_| ApiError::InvalidRequest)?;
        let request = self.prepare(Method::POST, url, HeaderMap::new(), Some(bytes))?;
        let result = self.send_bytes(request, SendIdentity::Bootstrap);
        // Once bootstrap has been dispatched, even an ambiguous outcome requires
        // a fresh child. It cannot adopt the returned identity in place.
        self.bootstrap_used = true;
        let bytes = result?;
        let response: DeviceRegisterResponse =
            serde_json::from_slice(&bytes).map_err(|_| ApiError::InvalidShape)?;
        if response.device_id == 0
            || response.install_id == 0
            || !crate::identity::positive_id(&response.device_id_str)
            || !crate::identity::positive_id(&response.install_id_str)
            || response.device_id_str.parse::<u64>().ok() != Some(response.device_id)
            || response.install_id_str.parse::<u64>().ok() != Some(response.install_id)
        {
            return Err(ApiError::InvalidShape);
        }
        Ok(response)
    }

    /// Persists neither request nor response; KeyStore owns that lifecycle.
    pub fn register_key(
        &mut self,
        identity: &DeviceIdentity,
        body: &KeyRegisterRequest,
        ticket_ms: u64,
    ) -> Result<RegisteredKey, ApiError> {
        crate::identity::validate_identity(identity).map_err(|_| ApiError::InvalidRequest)?;
        self.ensure_identity(identity)?;
        let observed = EndpointBuilder::new(&identity.device_id, &identity.install_id, ticket_ms)?
            .key_register_url()?;
        let mut url = self.reading_origin.clone();
        url.set_path(observed.path());
        url.set_query(observed.query());
        let response: KeyRegisterResponse = self.post_json(url, HeaderMap::new(), body)?;
        let key = RegisteredKey {
            legacy_key: response.key,
            key_version: response.keyver,
            key_register_ts: None,
        };
        crate::identity::validate_key(&key).map_err(|_| ApiError::InvalidShape)?;
        Ok(key)
    }

    pub(crate) fn ensure_identity(&self, identity: &DeviceIdentity) -> Result<(), ApiError> {
        if self.bootstrap_used
            || !self
                .signer
                .matches_identity(&identity.device_id, &identity.install_id)
        {
            return Err(ApiError::IdentityMismatch);
        }
        Ok(())
    }

    /// Returns the envelope's `data`, after checking business code independently
    /// of its success shape. No response body or upstream error is retained.
    pub fn get_json<T: DeserializeOwned>(
        &mut self,
        url: Url,
        headers: HeaderMap,
    ) -> Result<T, ApiError> {
        let request = self.prepare(Method::GET, url, headers, None)?;
        self.send(request)
    }

    /// Serialize exactly once; M0's uppercase MD5 stub covers those same bytes.
    /// No automatic retry is performed, including after an ambiguous POST error.
    pub fn post_json<T: DeserializeOwned, B: Serialize>(
        &mut self,
        url: Url,
        headers: HeaderMap,
        body: &B,
    ) -> Result<T, ApiError> {
        let body = serde_json::to_vec(body).map_err(|_| ApiError::InvalidRequest)?;
        let request = self.prepare(Method::POST, url, headers, Some(body))?;
        self.send(request)
    }

    fn prepare(
        &self,
        method: Method,
        url: Url,
        mut headers: HeaderMap,
        body: Option<Vec<u8>>,
    ) -> Result<Request, ApiError> {
        let loopback = matches!(url.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback())
            || matches!(url.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback());
        if !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.host().is_none()
        {
            return Err(ApiError::InvalidRequest);
        }
        for (name, value) in &headers {
            if headers.get_all(name).iter().count() != 1
                || value.to_str().is_err()
                || reserved_header(name.as_str())
                || security_header(name.as_str())
                || name == header::HOST
                || name == header::CONTENT_LENGTH
                // Bodies are sent as plain bytes; no request content coding
                // (including an explicit identity declaration) is supported.
                || name == header::CONTENT_ENCODING
                || name == "x-ss-stub"
                || (name == header::ACCEPT_ENCODING && value != "identity")
            {
                return Err(ApiError::InvalidRequest);
            }
        }
        headers
            .entry(header::USER_AGENT)
            .or_insert(HeaderValue::from_static(
                "com.phoenix.read/74332 (Linux; Android 14)",
            ));
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("identity"),
        );
        headers
            .entry(header::ACCEPT)
            .or_insert(HeaderValue::from_static("*/*"));
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        headers.insert(
            header::HOST,
            HeaderValue::from_str(host).map_err(|_| ApiError::InvalidRequest)?,
        );
        let mut builder = self.http.request(method, url.clone());
        if let Some(body) = body {
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            );
            headers.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&body.len().to_string())
                    .map_err(|_| ApiError::InvalidRequest)?,
            );
            headers.insert(
                "x-ss-stub",
                HeaderValue::from_str(&format!("{:X}", Md5::digest(&body)))
                    .map_err(|_| ApiError::InvalidRequest)?,
            );
            builder = builder.body(body);
        }
        builder
            .headers(headers)
            .build()
            .map_err(|_| ApiError::InvalidRequest)
    }

    fn send<T: DeserializeOwned>(&mut self, request: Request) -> Result<T, ApiError> {
        let bytes = self.send_bytes(request, SendIdentity::Registered)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| ApiError::InvalidJson)?;
        parse_data(text).map_err(|error| match error {
            ParseError::InvalidJson => ApiError::InvalidJson,
            ParseError::InvalidShape => ApiError::InvalidShape,
            ParseError::Business { code } => ApiError::Business { code },
        })
    }

    fn send_bytes(
        &mut self,
        mut request: Request,
        identity: SendIdentity,
    ) -> Result<Vec<u8>, ApiError> {
        if self.bootstrap_used {
            return Err(ApiError::IdentityMismatch);
        }
        if matches!(identity, SendIdentity::Registered) {
            let mut device = None;
            let mut install = None;
            for (name, value) in request.url().query_pairs() {
                let slot = match name.as_ref() {
                    "device_id" => &mut device,
                    "iid" => &mut install,
                    _ => continue,
                };
                if slot.replace(value).is_some() {
                    return Err(ApiError::IdentityMismatch);
                }
            }
            let (Some(device), Some(install)) = (device, install) else {
                return Err(ApiError::IdentityMismatch);
            };
            if !self.signer.matches_identity(&device, &install) {
                return Err(ApiError::IdentityMismatch);
            }
        }
        let signed = self
            .signer
            .sign(request.url().as_str(), request.headers())
            .map_err(ApiError::Signer)?;
        for name in signed.keys() {
            if request.headers().contains_key(name)
                || reserved_header(name.as_str())
                || matches!(
                    name.as_str(),
                    "host"
                        | "content-length"
                        | "content-type"
                        | "content-encoding"
                        | "accept"
                        | "accept-encoding"
                        | "user-agent"
                        | "x-ss-stub"
                )
            {
                return Err(ApiError::SignatureHeaders);
            }
        }
        request.headers_mut().extend(signed);
        // The already-built request is executed directly: no URL, body, default
        // header, serialization or request-builder changes after this point.
        let response = self.http.execute(request).map_err(transport_error)?;
        if !response.status().is_success() {
            return Err(ApiError::Http {
                status: response.status().as_u16(),
            });
        }
        if response
            .content_length()
            .is_some_and(|length| length > self.max_response_bytes as u64)
        {
            return Err(ApiError::ResponseTooLarge);
        }
        let mut bytes = Vec::new();
        response
            .take(self.max_response_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::TimedOut
                    || error
                        .get_ref()
                        .and_then(|e| e.downcast_ref::<reqwest::Error>())
                        .is_some_and(reqwest::Error::is_timeout)
                {
                    ApiError::Timeout
                } else {
                    ApiError::Transport
                }
            })?;
        if bytes.len() > self.max_response_bytes {
            return Err(ApiError::ResponseTooLarge);
        }
        if bytes.is_empty() {
            return Err(ApiError::EmptyResponse);
        }
        Ok(bytes)
    }
}

fn transport_error(error: reqwest::Error) -> ApiError {
    if error.is_timeout() {
        ApiError::Timeout
    } else {
        ApiError::Transport
    }
}

fn reserved_header(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "transfer-encoding"
            | "te"
            | "trailer"
            | "upgrade"
            | "expect"
            | "proxy-authorization"
            | "proxy-connection"
    )
}

fn security_header(name: &str) -> bool {
    matches!(
        name,
        "x-gorgon" | "x-argus" | "x-helios" | "x-khronos" | "x-ladon" | "x-medusa" | "x-neptune"
    )
}

/// Snapshot common parameters immediately before each call. Callers supply the
/// current millisecond ticket and existing identity; no identity is generated.
/// Deliberately has no Debug implementation because it retains identity values.
pub struct EndpointBuilder {
    device_id: String,
    install_id: String,
    ticket_ms: u64,
}

impl EndpointBuilder {
    pub fn new(device_id: &str, install_id: &str, ticket_ms: u64) -> Result<Self, ApiError> {
        if device_id.trim().is_empty() || install_id.trim().is_empty() {
            return Err(ApiError::InvalidRequest);
        }
        Ok(Self {
            device_id: device_id.into(),
            install_id: install_id.into(),
            ticket_ms,
        })
    }

    fn url(&self, path: &str, parameters: &[(&str, &str)]) -> Result<Url, ApiError> {
        if parameters.iter().any(|(_, value)| value.trim().is_empty()) {
            return Err(ApiError::InvalidRequest);
        }
        let mut url =
            Url::parse("https://reading.snssdk.com").map_err(|_| ApiError::InvalidRequest)?;
        url.set_path(path);
        url.query_pairs_mut()
            .extend_pairs([
                ("device_platform", "android"),
                ("os", "android"),
                ("ssmix", "a"),
                ("_rticket", &self.ticket_ms.to_string()),
                ("channel", "huawei_8662_64"),
                ("aid", "8662"),
                ("app_name", "novelread"),
                ("version_code", "74332"),
                ("version_name", "7.4.3.32"),
                ("device_type", "sdk_gphone64_arm64"),
                ("os_api", "34"),
                ("os_version", "14"),
                ("host_abi", "arm64-v8a"),
                ("device_id", &self.device_id),
                ("iid", &self.install_id),
            ])
            .extend_pairs(parameters.iter().copied());
        Ok(url)
    }

    pub fn book_detail_url(&self, book_id: &str) -> Result<Url, ApiError> {
        self.url(
            "/reading/bookapi/detail/v/",
            &[
                ("book_id", book_id),
                ("book_type", "0"),
                ("need_version", "false"),
            ],
        )
    }

    pub fn search_url(&self, query: &str) -> Result<Url, ApiError> {
        self.search_page_url(query, 0, "")
    }

    pub fn trends_url(&self) -> Result<Url, ApiError> {
        self.url("/reading/bookapi/search/rank_list/v/", &[])
    }

    pub fn search_page_url(
        &self,
        query: &str,
        offset: usize,
        search_id: &str,
    ) -> Result<Url, ApiError> {
        let query = query.trim();
        if query.is_empty() || query.chars().count() > 100 {
            return Err(ApiError::InvalidRequest);
        }
        let offset = offset.to_string();
        let mut parameters = vec![("q", query), ("offset", offset.as_str())];
        if !search_id.is_empty() {
            parameters.push(("search_id", search_id));
        }
        self.url("/reading/bookapi/search/search/v/", &parameters)
    }

    pub fn browse_url(&self, query: &crate::bookstore::BrowseQuery) -> Result<Url, ApiError> {
        if query.category_id == 0 {
            return Err(ApiError::InvalidRequest);
        }
        query.validate()?;
        let category_id = query.category_id.to_string();
        let offset = query.offset.to_string();
        let book_status = query.effective_book_status().to_string();
        let sort_by = query.effective_sort_by().to_string();
        let sub_category_id = query.sub_category_id.to_string();
        let word_type = query.word_type.to_string();
        let mut params = vec![
            ("category_id", category_id.as_str()),
            ("genre_type", "0"),
            ("query_gender", "1"),
            ("limit", "8"),
            ("offset", offset.as_str()),
            ("book_status", book_status.as_str()),
            ("sort_by", sort_by.as_str()),
        ];
        if query.sub_category_id != 0 {
            params.push(("sub_category_id", sub_category_id.as_str()));
        }
        if query.word_type != 0 {
            params.push(("word_type", word_type.as_str()));
        }
        self.url("/reading/bookapi/new_category/landing/v/", &params)
    }

    pub fn category_cell_url(
        &self,
        category_id: u64,
        kind: crate::rankings::RankKind,
    ) -> Result<Url, ApiError> {
        if !crate::bookstore::CATEGORIES
            .iter()
            .any(|(id, _)| *id == category_id)
        {
            return Err(ApiError::InvalidRequest);
        }
        self.url(
            "/reading/bookapi/new_category/cell/v/",
            &[
                ("new_category_tab", "7"),
                ("rank_algo_type", &kind.wire_value().to_string()),
                ("rank_category_id", &category_id.to_string()),
                ("req_type", "0"),
                ("client_req_type", "7"),
            ],
        )
    }

    /// Only the all-items, single-response contract was observed. Fail closed
    /// rather than introducing guessed cursor/page query names.
    pub fn catalog_url(&self, book_id: &str, pagination: Option<&str>) -> Result<Url, ApiError> {
        if pagination.is_some() {
            return Err(ApiError::UnsupportedPagination);
        }
        self.url(
            "/reading/bookapi/directory/all_items/v/",
            &[
                ("book_id", book_id),
                ("book_type", "0"),
                ("need_version", "false"),
            ],
        )
    }

    pub fn key_register_url(&self) -> Result<Url, ApiError> {
        self.url("/reading/crypt/registerkey", &[])
    }

    pub fn chapter_url(
        &self,
        book_id: &str,
        item_id: &str,
        key_register_ts: u64,
    ) -> Result<Url, ApiError> {
        self.url(
            "/reading/reader/full/v/",
            &[
                ("book_id", book_id),
                ("item_id", item_id),
                ("key_register_ts", &key_register_ts.to_string()),
                ("req_type", "1"),
                ("unlock_mode", "1"),
            ],
        )
    }
}

//! Minimal Task-1-observed wire models and sanitized, offline response parsing.

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt,
};

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;

/// Local schema, not the device_register response. No tokens are retained.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeviceIdentity {
    pub device_id: String,
    pub install_id: String,
    pub cdid: String,
    /// M0's `clientudid` installation parameter.
    pub client_id: String,
    /// M0's `openudid` installation parameter.
    pub open_id: String,
    pub registered_at: i64,
}

impl fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceIdentity [redacted]")
    }
}

/// Retains the server's AES-wrapped legacy key, not its decrypted chapter key.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RegisteredKey {
    pub legacy_key: String,
    pub key_version: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_register_ts: Option<u64>,
}

impl fmt::Debug for RegisteredKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RegisteredKey [redacted]")
    }
}

/// Top-level bootstrap response (unlike the reading API's code/data envelope).
/// Unknown response fields, including tokens, are discarded.
#[derive(Deserialize)]
pub struct DeviceRegisterResponse {
    pub device_id: u64,
    pub install_id: u64,
    pub device_id_str: String,
    pub install_id_str: String,
}

#[derive(Serialize)]
pub struct DeviceRegisterRequest {
    pub header: InstallationHeader,
    pub magic_tag: &'static str,
    #[serde(rename = "_gen_time")]
    pub generated_at_ms: u64,
}

#[derive(Serialize)]
pub struct InstallationHeader {
    pub aid: u32,
    pub app_name: &'static str,
    pub package: &'static str,
    pub app_version: &'static str,
    pub version_code: u32,
    pub manifest_version_code: u32,
    pub update_version_code: u32,
    pub channel: &'static str,
    pub os: &'static str,
    pub os_version: &'static str,
    pub os_api: u32,
    pub device_model: &'static str,
    pub device_brand: &'static str,
    pub device_manufacturer: &'static str,
    pub cpu_abi: &'static str,
    pub density_dpi: u32,
    pub display_density: &'static str,
    pub resolution: &'static str,
    pub language: &'static str,
    pub timezone: u32,
    pub access: &'static str,
    pub cdid: String,
    pub clientudid: String,
    pub openudid: String,
}

#[derive(Deserialize)]
pub(crate) struct KeyRegisterResponse {
    pub key: String,
    pub keyver: i64,
}

impl fmt::Debug for DeviceRegisterRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceRegisterRequest [redacted]")
    }
}
impl fmt::Debug for DeviceRegisterResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceRegisterResponse [redacted]")
    }
}

/// Already-wrapped content; encryption and identity persistence belong to Task 5.
#[derive(Serialize)]
pub struct KeyRegisterRequest {
    pub content: String,
    pub keyver: i64,
}

impl fmt::Debug for KeyRegisterRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyRegisterRequest [redacted]")
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct ApiEnvelope<T> {
    pub code: i64,
    pub message: String,
    pub data: T,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "BookWire")]
pub struct Book {
    pub book_id: String,
    #[serde(rename = "book_name")]
    pub title: String,
    pub author: String,
}

#[derive(Deserialize)]
struct BookWire {
    book_id: String,
    book_name: String,
    author: String,
}

impl TryFrom<BookWire> for Book {
    type Error = ParseError;

    fn try_from(wire: BookWire) -> Result<Self, Self::Error> {
        let book = Self {
            book_id: wire.book_id,
            title: wire.book_name,
            author: wire.author,
        };
        validate_book(&book)?;
        Ok(book)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChapterItem {
    pub item_id: String,
    pub title: String,
    /// Zero-based position in item_data_list, derived locally, never a wire field.
    pub chapter_index: u32,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct BookDetail {
    #[serde(flatten)]
    pub book: Book,
    pub word_number: Option<String>,
    pub serial_count: Option<String>,
    pub creation_status: Option<String>,
}

/// Application-facing single-response catalog. Explicit continuation is unsupported.
#[derive(Debug, PartialEq, Eq)]
pub struct CatalogPage {
    pub book: Book,
    pub chapters: Vec<ChapterItem>,
}

#[derive(Deserialize)]
struct CatalogData {
    book_info: Book,
    item_data_list: Vec<CatalogItem>,
    #[serde(flatten)]
    extra: HashMap<String, serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct CatalogItem {
    item_id: String,
    title: String,
}

/// Diagnostics deliberately retain no server message, response body or serde error.
#[derive(Debug, PartialEq, Eq)]
pub enum ParseError {
    InvalidJson,
    InvalidShape,
    Business { code: i64 },
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson => formatter.write_str("response is not valid JSON"),
            Self::InvalidShape => formatter.write_str("response has an invalid shape"),
            Self::Business { code } => write!(formatter, "API business error (code {code})"),
        }
    }
}

impl Error for ParseError {}

pub(crate) fn parse_data<T: DeserializeOwned>(input: &str) -> Result<T, ParseError> {
    let value: Value = serde_json::from_str(input).map_err(|_| ParseError::InvalidJson)?;
    let continuation = value
        .as_object()
        .is_some_and(|object| object.keys().any(|key| is_continuation_field(key)));
    // Decode the envelope independently: business errors need not have success data.
    let envelope: ApiEnvelope<Value> =
        serde_json::from_value(value).map_err(|_| ParseError::InvalidShape)?;
    if envelope.code != 0 {
        return Err(ParseError::Business {
            code: envelope.code,
        });
    }
    // Success envelopes cannot silently discard an explicit unsupported
    // continuation marker. Business errors still take precedence.
    if continuation {
        return Err(ParseError::InvalidShape);
    }
    serde_json::from_value(envelope.data).map_err(|_| ParseError::InvalidShape)
}

// Presence-only admission rule, not a guessed pagination protocol. Even null,
// false or empty values have unverified semantics. Do not scan arbitrary nested
// book/item metadata or match substrings of unknown field names.
fn is_continuation_field(key: &str) -> bool {
    matches!(
        key,
        "has_more"
            | "has_next"
            | "cursor"
            | "next_cursor"
            | "next_page"
            | "page_token"
            | "next_page_token"
            | "continuation_token"
    )
}

fn validate_book(book: &Book) -> Result<(), ParseError> {
    if [&book.book_id, &book.title, &book.author]
        .iter()
        .any(|value| value.trim().is_empty())
    {
        return Err(ParseError::InvalidShape);
    }
    Ok(())
}

pub fn parse_detail(input: &str) -> Result<BookDetail, ParseError> {
    let detail: BookDetail = parse_data(input)?;
    validate_book(&detail.book)?;
    Ok(detail)
}

pub fn parse_catalog(input: &str) -> Result<CatalogPage, ParseError> {
    parse_data(input)
}

impl<'de> Deserialize<'de> for CatalogPage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let data = CatalogData::deserialize(deserializer)?;
        catalog_page(data).map_err(serde::de::Error::custom)
    }
}

fn catalog_page(data: CatalogData) -> Result<CatalogPage, ParseError> {
    validate_book(&data.book_info)?;
    if data.extra.keys().any(|key| is_continuation_field(key)) {
        return Err(ParseError::InvalidShape);
    }
    let mut ids = HashSet::new();
    let chapters = data
        .item_data_list
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            if item.item_id.trim().is_empty()
                || item.title.trim().is_empty()
                || !ids.insert(item.item_id.clone())
            {
                return Err(ParseError::InvalidShape);
            }
            Ok(ChapterItem {
                item_id: item.item_id,
                title: item.title,
                chapter_index: u32::try_from(index).map_err(|_| ParseError::InvalidShape)?,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(CatalogPage {
        book: data.book_info,
        chapters,
    })
}

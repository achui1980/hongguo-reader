//! Minimal Task-1-observed wire models and sanitized, offline response parsing.

use std::{error::Error, fmt};

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;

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

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "BookWire")]
pub struct Book {
    pub book_id: String,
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

#[derive(Debug, PartialEq, Eq)]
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

/// Application-facing catalog projection. No pagination fields were observed.
#[derive(Debug, PartialEq, Eq)]
pub struct CatalogPage {
    pub book: Book,
    pub chapters: Vec<ChapterItem>,
}

#[derive(Deserialize)]
struct CatalogData {
    book_info: Book,
    item_data_list: Vec<CatalogItem>,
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
    // Decode the envelope independently: business errors need not have success data.
    let envelope: ApiEnvelope<Value> =
        serde_json::from_value(value).map_err(|_| ParseError::InvalidShape)?;
    if envelope.code != 0 {
        return Err(ParseError::Business {
            code: envelope.code,
        });
    }
    serde_json::from_value(envelope.data).map_err(|_| ParseError::InvalidShape)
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
    let chapters = data
        .item_data_list
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            if item.item_id.trim().is_empty() || item.title.trim().is_empty() {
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

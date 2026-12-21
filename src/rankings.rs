//! Category-scoped novel ranking cells observed from the bookstore cell API.

use crate::{api::ApiError, bookstore::{CATEGORIES, ListingBook}};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RankKind {
    HighScore,
    NewBook,
    Completed,
    Chase,
    Read,
    Popular,
    Recommend,
    DarkHorse,
    HotComment,
}

impl RankKind {
    pub const ALL: [Self; 9] = [
        Self::HighScore,
        Self::NewBook,
        Self::Completed,
        Self::Chase,
        Self::Read,
        Self::Popular,
        Self::Recommend,
        Self::DarkHorse,
        Self::HotComment,
    ];

    pub const fn wire_value(self) -> u64 {
        match self {
            Self::HighScore => 115,
            Self::NewBook => 108,
            Self::Completed => 100,
            Self::Chase => 109,
            Self::Read => 111,
            Self::Popular => 146,
            Self::Recommend => 101,
            Self::DarkHorse => 102,
            Self::HotComment => 110,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::HighScore => "高分榜",
            Self::NewBook => "新书榜",
            Self::Completed => "完本榜",
            Self::Chase => "追更榜",
            Self::Read => "阅读榜",
            Self::Popular => "人气榜",
            Self::Recommend => "推荐榜",
            Self::DarkHorse => "黑马榜",
            Self::HotComment => "热评榜",
        }
    }
}

pub struct RankCell {
    pub category_id: u64,
    pub kind: RankKind,
    pub title: String,
    pub description: String,
    pub total: usize,
    pub books: Vec<ListingBook>,
}

impl RankCell {
    /// Parse only the nine verified novel ranking algorithms. Unknown media rows
    /// are discarded individually so a mixed cell cannot erase valid novels.
    pub fn parse(category_id: u64, kind: RankKind, response: Value) -> Result<Self, ApiError> {
        if !CATEGORIES.iter().any(|(id, _)| *id == category_id) {
            return Err(ApiError::InvalidRequest);
        }
        let response = response.as_object().ok_or(ApiError::InvalidShape)?;
        if number(response.get("rank_category_id")) != Some(category_id)
            || number(response.get("rank_algo_type")) != Some(kind.wire_value())
        {
            return Err(ApiError::InvalidShape);
        }
        let cell = response
            .get("cell_data")
            .and_then(Value::as_object)
            .ok_or(ApiError::InvalidShape)?;
        if number(cell.get("algo_type")) != Some(kind.wire_value()) {
            return Err(ApiError::InvalidShape);
        }

        let title = cell
            .get("cell_name")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or(ApiError::InvalidShape)?;
        let description = cell
            .get("cell_abstract")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let total = number(cell.get("rank_list_book_num"))
            .and_then(|value| usize::try_from(value).ok())
            .ok_or(ApiError::InvalidShape)?;
        let atoms = cell
            .get("atom_data")
            .and_then(Value::as_array)
            .ok_or(ApiError::InvalidShape)?;
        let books = atoms
            .iter()
            .filter_map(|atom| atom.get("book_data"))
            .filter(|book| is_novel(book))
            .filter_map(|book| serde_json::from_value::<ListingBook>(book.clone()).ok())
            .collect();

        Ok(Self {
            category_id,
            kind,
            title: title.to_owned(),
            description: description.to_owned(),
            total,
            books,
        })
    }
}

fn number(value: Option<&Value>) -> Option<u64> {
    value
        .and_then(Value::as_u64)
        .or_else(|| value.and_then(Value::as_str)?.parse().ok())
}

fn is_novel(book: &Value) -> bool {
    matches!(book.get("genre_type"), Some(Value::String(value)) if value == "0")
}

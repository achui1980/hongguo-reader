//! Verified novel landing contract and transactional, query-bound pagination.
use crate::{api::ApiError, model::Book};
use serde::{Deserialize, Deserializer, Serialize};

/// Category IDs and labels verified against novel landing responses.
pub const CATEGORIES: &[(u64, &str)] = &[
    (1, "都市"),
    (10, "悬疑"),
    (1139, "古风世情"),
    (5, "古代言情"),
    (7, "玄幻"),
    (6, "奇幻"),
    (9, "仙侠"),
    (16, "武侠"),
    (258, "传统玄幻"),
    (259, "奇幻仙侠"),
    (511, "东方玄幻"),
    (512, "异世大陆"),
    (1141, "西方奇幻"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseQuery {
    pub category_id: u64,
    pub sub_category_id: u64,
    pub completed: bool,
    pub hot: bool,
    pub book_status: Option<u8>,
    pub sort_by: Option<u8>,
    pub word_type: u8,
    pub offset: u64,
}
impl Default for BrowseQuery {
    fn default() -> Self {
        Self {
            category_id: 0,
            sub_category_id: 0,
            completed: false,
            hot: true,
            book_status: None,
            sort_by: None,
            word_type: 0,
            offset: 0,
        }
    }
}
impl BrowseQuery {
    pub fn effective_book_status(&self) -> u8 {
        self.book_status.unwrap_or(if self.completed { 0 } else { 2 })
    }

    pub fn effective_sort_by(&self) -> u8 {
        self.sort_by.unwrap_or(if self.hot { 24 } else { 0 })
    }

    pub fn validate(&self) -> Result<(), ApiError> {
        let valid_category = (self.category_id == 0 && self.sub_category_id == 0)
            || CATEGORIES.iter().any(|(id, _)| *id == self.category_id);
        let valid_status = matches!(self.book_status, None | Some(0 | 1 | 2 | 3));
        let valid_sort = matches!(self.sort_by, None | Some(0 | 12 | 24 | 76));
        let valid_words = matches!(self.word_type, 0..=3);
        if valid_category && valid_status && valid_sort && valid_words {
            Ok(())
        } else {
            Err(ApiError::InvalidRequest)
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ListingBook {
    #[serde(flatten)]
    pub book: Book,
    #[serde(default, rename = "abstract")]
    pub description: String,
    #[serde(default)]
    pub word_number: String,
    #[serde(default, rename = "creation_status")]
    pub status: String,
    #[serde(default)]
    pub score: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub read_count: String,
    #[serde(default)]
    pub thumb_url: String,
    #[serde(
        deserialize_with = "novel_only",
        serialize_with = "serialize_novel",
        rename = "genre_type"
    )]
    _genre: (),
}
fn serialize_novel<S: serde::Serializer>(_: &(), s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str("0")
}
impl ListingBook {
    pub fn rating_label(&self) -> String {
        match self.score.parse::<f32>() {
            Ok(n) if n.is_finite() && n > 0.0 && n <= 10.0 => format!("{n:.1} 分"),
            _ => "暂无评分".into(),
        }
    }
    pub fn status_label(&self) -> &'static str {
        match self.status.as_str() {
            "0" => "完结",
            "1" => "连载中",
            _ => "状态未知",
        }
    }
    pub fn readers_label(&self) -> String {
        match self.read_count.parse::<u64>() {
            Ok(n) => format!("近14天阅读人数：{n}"),
            Err(_) => "近14天阅读人数：暂无数据".into(),
        }
    }
    pub fn category_label(&self) -> &str {
        if self.category.trim().is_empty() {
            "分类暂无"
        } else {
            &self.category
        }
    }
}
fn novel_only<'de, D: Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    let value = String::deserialize(d)?;
    if value == "0" {
        Ok(())
    } else {
        Err(serde::de::Error::custom("unsupported media"))
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SubCategory {
    pub id: u64,
    pub label: String,
}

fn sub_categories<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<SubCategory>, D::Error> {
    let rule = serde_json::Value::deserialize(d)?;
    Ok(rule.get("sub_category").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|item| {
        let label = item.get("name")?.as_str()?.trim();
        let id = item.get("value")?.as_str()?.parse().ok()?;
        (!label.is_empty()).then(|| SubCategory { id, label: label.to_owned() })
    }).collect())
}

#[derive(Clone, Deserialize)]
pub struct BrowsePage {
    #[serde(rename = "book_info")]
    pub books: Vec<ListingBook>,
    pub offset: u64,
    pub has_more: bool,
    #[serde(default, rename = "rule", deserialize_with = "sub_categories")]
    pub sub_categories: Vec<SubCategory>,
}
impl BrowsePage {
    pub fn validate(&self, query: &BrowseQuery) -> Result<(), ApiError> {
        query.validate()?;
        if self.books.len()
            > if query.category_id == 0 {
                CATEGORIES.len() * 8
            } else {
                8
            }
            || (self.has_more && (self.offset <= query.offset || self.books.is_empty()))
            || self.offset < query.offset
            || self
                .books
                .iter()
                .any(|b| !crate::identity::positive_id(&b.book.book_id))
        {
            return Err(ApiError::InvalidRequest);
        }
        Ok(())
    }
}

/// Local federation, not a server-wide ranking. Offset is a committed batch token.
#[derive(Default)]
pub struct AllBrowse {
    state: Option<(u8, u8, u8, u64, Vec<BrowseQuery>)>,
    last_continuation: Option<(BrowseQuery, BrowsePage)>,
}
impl AllBrowse {
    /// Same interleaving for provisional snapshots and the committed final page.
    pub fn preview(pages: &[BrowsePage]) -> Vec<ListingBook> {
        let mut books: Vec<ListingBook> = Vec::new();
        for index in 0..8 {
            for page in pages {
                if let Some(book) = page.books.get(index) {
                    if !books.iter().any(|b| b.book.book_id == book.book.book_id) {
                        books.push(book.clone());
                    }
                }
            }
        }
        books
    }
    /// Recover the last committed continuation when delivery was interrupted.
    pub fn replay(&self, query: &BrowseQuery) -> Option<BrowsePage> {
        self.last_continuation
            .as_ref()
            .and_then(|(previous, page)| {
                (query.offset > 0 && query == previous).then(|| page.clone())
            })
    }
    pub fn requests(&self, query: &BrowseQuery) -> Result<Vec<BrowseQuery>, ApiError> {
        if query.category_id != 0 || query.sub_category_id != 0 {
            return Err(ApiError::InvalidRequest);
        }
        query.validate()?;
        if query.offset == 0 {
            return Ok(CATEGORIES
                .iter()
                .map(|(id, _)| *id)
                .filter(|category_id| {
                    query.effective_sort_by() != 24 || ![512, 1141].contains(category_id)
                })
                .map(|category_id| BrowseQuery {
                    category_id,
                    ..query.clone()
                })
                .collect());
        }
        match &self.state {
            Some((status, sort, words, token, requests))
                if (*status, *sort, *words, *token)
                    == (
                        query.effective_book_status(),
                        query.effective_sort_by(),
                        query.word_type,
                        query.offset,
                    ) =>
            {
                Ok(requests.clone())
            }
            _ => Err(ApiError::InvalidRequest),
        }
    }
    pub fn apply(
        &mut self,
        query: &BrowseQuery,
        pages: Vec<BrowsePage>,
    ) -> Result<BrowsePage, ApiError> {
        let requests = self.requests(query)?;
        if pages.len() != requests.len() || requests.is_empty() {
            return Err(ApiError::InvalidRequest);
        }
        for (request, page) in requests.iter().zip(&pages) {
            page.validate(request)?;
        }
        let books = Self::preview(&pages);
        let next: Vec<_> = requests
            .into_iter()
            .zip(pages)
            .filter_map(|(mut request, page)| {
                if !page.has_more {
                    return None;
                }
                request.offset = page.offset;
                Some(request)
            })
            .collect();
        let offset = query
            .offset
            .checked_add(1)
            .ok_or(ApiError::InvalidRequest)?;
        let has_more = !next.is_empty();
        self.state = Some((
            query.effective_book_status(),
            query.effective_sort_by(),
            query.word_type,
            offset,
            next,
        ));
        let page = BrowsePage {
            books,
            offset,
            has_more,
            sub_categories: Vec::new(),
        };
        self.last_continuation = (query.offset > 0).then(|| (query.clone(), page.clone()));
        Ok(page)
    }
}
#[derive(Default)]
pub struct BrowseState {
    pub query: BrowseQuery,
    pub books: Vec<ListingBook>,
    pub exhausted: bool,
}
impl BrowseState {
    pub fn next_query(&self) -> Option<BrowseQuery> {
        (!self.exhausted).then(|| self.query.clone())
    }
    pub fn reset(&mut self, category_id: u64, completed: bool, hot: bool) {
        *self = Self {
            query: BrowseQuery {
                category_id,
                sub_category_id: 0,
                completed,
                hot,
                offset: 0,
                ..BrowseQuery::default()
            },
            ..Self::default()
        };
    }
    pub fn apply(&mut self, query: &BrowseQuery, page: BrowsePage) -> Result<(), ApiError> {
        if query != &self.query || self.exhausted {
            return Err(ApiError::InvalidRequest);
        }
        page.validate(query)?;
        for book in page.books {
            if !self
                .books
                .iter()
                .any(|b| b.book.book_id == book.book.book_id)
            {
                self.books.push(book);
            }
        }
        self.query.offset = page.offset;
        self.exhausted = !page.has_more;
        Ok(())
    }
}

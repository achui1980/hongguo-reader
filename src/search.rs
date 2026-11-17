//! Search pages can contain other media and overlapping relevance results.
use crate::bookstore::ListingBook;

/// Public presentation fields only; server order supplies the displayed rank.
#[derive(Clone, serde::Deserialize)]
pub struct TrendCell {
    #[serde(rename = "cell_name")]
    pub title: String,
    #[serde(rename = "search_tag_data", default)]
    pub entries: Vec<TrendEntry>,
}
#[derive(Clone, serde::Deserialize)]
pub struct TrendEntry {
    #[serde(rename = "tag_title")]
    pub keyword: String,
    #[serde(rename = "tag_attached", default)]
    pub heat: String,
}
#[derive(Clone)]
pub struct SearchPage {
    pub books: Vec<ListingBook>,
    pub raw_count: usize,
    pub search_id: String,
    has_more: u8,
}
impl<'de> serde::Deserialize<'de> for SearchPage {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Wire {
            search_result: Vec<serde_json::Value>,
            has_more: u8,
            #[serde(default)]
            search_id: String,
        }
        let wire = Wire::deserialize(deserializer)?;
        let raw_count = wire.search_result.len();
        let mut books = Vec::new();
        for value in wire.search_result {
            if value.get("genre_type").and_then(|v| v.as_str()) != Some("0") {
                continue;
            }
            books.push(serde_json::from_value(value).map_err(serde::de::Error::custom)?);
        }
        Ok(Self {
            books,
            raw_count,
            search_id: wire.search_id,
            has_more: wire.has_more,
        })
    }
}
impl SearchPage {
    pub fn has_more(&self) -> bool {
        self.has_more != 0
    }
}

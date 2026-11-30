use hongguo_reader_demo::{api::EndpointBuilder, rankings::{RankCell, RankKind}};

#[test]
fn category_rank_cell_url_uses_only_verified_novel_contract() {
    let endpoint = EndpointBuilder::new("1", "2", 100).unwrap();
    let url = endpoint.category_cell_url(7, RankKind::HighScore).unwrap();
    let query = url.query_pairs().collect::<std::collections::HashMap<_, _>>();
    assert!(url.path().ends_with("/reading/bookapi/new_category/cell/v/"));
    assert_eq!(query.get("new_category_tab").map(|v| v.as_ref()), Some("7"));
    assert_eq!(query.get("rank_algo_type").map(|v| v.as_ref()), Some("115"));
    assert_eq!(query.get("rank_category_id").map(|v| v.as_ref()), Some("7"));
    assert_eq!(query.get("req_type").map(|v| v.as_ref()), Some("0"));
    assert_eq!(query.get("client_req_type").map(|v| v.as_ref()), Some("7"));
    assert!(endpoint.category_cell_url(0, RankKind::HighScore).is_err());
}

fn cell(algo: u64, category: u64, books: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({
        "rank_algo_type": algo,
        "rank_category_id": category,
        "cell_data": {
            "algo_type": algo,
            "cell_name": if algo == 115 { "高分榜" } else { "新书榜" },
            "cell_abstract": if algo == 115 { "根据红果评分排行" } else { "根据新书人气排行" },
            "rank_list_book_num": 30,
            "atom_data": books.into_iter().map(|book| serde_json::json!({"book_data": book})).collect::<Vec<_>>()
        }
    })
}

fn novel(id: &str, genre: &str) -> serde_json::Value {
    serde_json::json!({
        "book_id": id,
        "book_name": "榜单小说",
        "author": "作者",
        "genre_type": genre,
        "score": "9.8"
    })
}

#[test]
fn ranking_cell_parses_verified_metadata_and_filters_non_novels() {
    let response = cell(115, 7, vec![novel("101", "0"), novel("202", "3")]);
    let parsed = RankCell::parse(7, RankKind::HighScore, response).unwrap();
    assert_eq!(parsed.title, "高分榜");
    assert_eq!(parsed.description, "根据红果评分排行");
    assert_eq!(parsed.total, 30);
    assert_eq!(parsed.books.len(), 1);
    assert_eq!(parsed.books[0].book.book_id, "101");
}

#[test]
fn ranking_cell_rejects_mismatched_category_or_algorithm() {
    assert!(RankCell::parse(1, RankKind::HighScore, cell(115, 7, vec![novel("101", "0")])).is_err());
    assert!(RankCell::parse(7, RankKind::HighScore, cell(108, 7, vec![novel("101", "0")])).is_err());
}

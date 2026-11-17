use hongguo_reader_demo::{api::EndpointBuilder, search::SearchPage};
#[test]
fn search_contract_has_explicit_first_page_and_novel_results() {
    let url = EndpointBuilder::new("1", "2", 100)
        .unwrap()
        .search_url(" 柳江南 ")
        .unwrap();
    assert!(url.query_pairs().any(|(k, v)| k == "q" && v == "柳江南"));
    assert!(
        EndpointBuilder::new("1", "2", 100)
            .unwrap()
            .search_url("  ")
            .is_err()
    );
    let page: SearchPage =
        serde_json::from_value(serde_json::json!({"search_result":[],"has_more":1})).unwrap();
    assert!(page.has_more());
}

#[test]
fn mixed_search_pages_keep_raw_cursor_count_but_only_accept_novels() {
    let page: SearchPage = serde_json::from_value(serde_json::json!({"search_result":[
        {"genre_type":"3","book_id":"1","book_name":"非小说","author":"a"},
        {"genre_type":"0","book_id":"2","book_name":"小说","author":"a"}
    ],"has_more":1,"search_id":"synthetic-session"}))
    .unwrap();
    assert_eq!(page.raw_count, 2);
    assert_eq!(page.books.len(), 1);
    assert_eq!(page.search_id, "synthetic-session");
    let url = EndpointBuilder::new("1", "2", 100)
        .unwrap()
        .search_page_url("测试", 2, "synthetic-session")
        .unwrap();
    assert!(url.query_pairs().any(|(k, v)| k == "offset" && v == "2"));
}
#[test]
fn trends_keep_server_order_and_public_display_fields_only() {
    let cells: Vec<hongguo_reader_demo::search::TrendCell> =
        serde_json::from_value(serde_json::json!([
            {"cell_name":"番茄热搜榜","search_tag_data":[
                {"tag_title":"修仙","tag_attached":"123热搜值","search_source_id":"ignored"},
                {"tag_title":"柳江南","tag_attached":""}
            ]}
        ]))
        .unwrap();
    assert_eq!(cells[0].title, "番茄热搜榜");
    assert_eq!(cells[0].entries[0].keyword, "修仙");
    assert_eq!(cells[0].entries[0].heat, "123热搜值");
    assert_eq!(cells[0].entries[1].keyword, "柳江南");
}

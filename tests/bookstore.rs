use hongguo_reader_demo::{api::EndpointBuilder, bookstore::*};

#[test]
fn landing_subcategories_are_parsed_in_server_order_and_bad_rules_do_not_hide_books() {
    let response = serde_json::json!({"book_info":[{"book_id":"123","book_name":"示例","author":"作者","genre_type":"0"}],"offset":8,"has_more":true,"rule":{"sub_category":[{"name":"全部","value":"0"},{"name":"同人","value":"538"},{"name":"衍生","value":"1079"},{"name":"无效","value":"bad"}]}});
    let page: BrowsePage = serde_json::from_value(response).unwrap();
    assert_eq!(page.books.len(), 1);
    assert_eq!(page.sub_categories.iter().map(|x| (x.id, x.label.as_str())).collect::<Vec<_>>(), vec![(0,"全部"),(538,"同人"),(1079,"衍生")]);
    for rule in [serde_json::Value::Null, serde_json::json!({"sub_category":"invalid"})] {
        let page: BrowsePage = serde_json::from_value(serde_json::json!({"book_info":[{"book_id":"123","book_name":"示例","author":"作者","genre_type":"0"}],"offset":8,"has_more":true,"rule":rule})).unwrap();
        assert_eq!(page.books.len(), 1);
        assert!(page.sub_categories.is_empty());
    }
}

#[test]
fn subcategory_is_sent_and_is_not_allowed_for_local_aggregate() {
    let query = BrowseQuery { category_id: 16, sub_category_id: 538, ..Default::default() };
    let url = EndpointBuilder::new("123", "456", 100).unwrap().browse_url(&query).unwrap();
    assert_eq!(url.query_pairs().find(|(k, _)| k == "sub_category_id").unwrap().1, "538");
    assert!(BrowseQuery { category_id: 0, ..query }.validate().is_err());
}

fn page(offset: u64, more: bool, ids: &[&str]) -> BrowsePage {
    let rows: Vec<_> = ids.iter().map(|id| serde_json::json!({"book_id":id,"book_name":"示例小说","author":"作者","abstract":"简介","genre_type":"0","creation_status":"0","word_number":"120000"})).collect();
    serde_json::from_value(serde_json::json!({"book_info":rows,"offset":offset,"has_more":more}))
        .unwrap()
}

#[test]
fn bookstore_parses_verified_wire_types_and_rejects_other_media() {
    let p = page(8, true, &["123"]);
    assert_eq!(p.books[0].book.title, "示例小说");
    assert_eq!(p.books[0].description, "简介");
    let bad = serde_json::json!({"book_info":[{"book_id":"1","book_name":"x","author":"a","genre_type":"1"}],"offset":8,"has_more":true});
    assert!(serde_json::from_value::<BrowsePage>(bad).is_err());
    assert!(
        serde_json::from_value::<BrowsePage>(
            serde_json::json!({"book_info":[],"offset":"8","has_more":"1"})
        )
        .is_err()
    );
}

#[test]
fn bookstore_follows_cursor_deduplicates_and_rejects_stale_pages() {
    let mut state = BrowseState::default();
    let first = state.next_query().unwrap();
    state.apply(&first, page(8, true, &["1", "2"])).unwrap();
    let next = state.next_query().unwrap();
    assert_eq!(next.offset, 8);
    assert!(state.apply(&next, page(8, true, &["3"])).is_err());
    assert_eq!(state.books.len(), 2);
    state.apply(&next, page(16, false, &["2", "3"])).unwrap();
    assert_eq!(state.books.len(), 3);
    assert!(state.next_query().is_none());
    state.reset(6, true, true);
    assert!(state.books.is_empty());
    assert!(state.apply(&next, page(24, true, &["4"])).is_err());
}

#[test]
fn bookstore_endpoint_uses_verified_parameters() {
    let q = BrowseQuery {
        category_id: 6,
        sub_category_id: 0,
        completed: true,
        hot: true,
        offset: 8,
    };
    let url = EndpointBuilder::new("123", "456", 100)
        .unwrap()
        .browse_url(&q)
        .unwrap();
    let pairs: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
    assert_eq!(url.path(), "/reading/bookapi/new_category/landing/v/");
    for (key, value) in [
        ("category_id", "6"),
        ("genre_type", "0"),
        ("query_gender", "1"),
        ("limit", "8"),
        ("offset", "8"),
        ("book_status", "0"),
        ("sort_by", "24"),
    ] {
        assert_eq!(pairs.get(key).unwrap(), value);
    }
    let invalid = BrowseQuery {
        category_id: 0,
        ..q
    };
    assert!(
        EndpointBuilder::new("123", "456", 100)
            .unwrap()
            .browse_url(&invalid)
            .is_err()
    );
}
#[test]
fn listing_metadata_preserves_meaning_and_missing_values() {
    let b: hongguo_reader_demo::bookstore::ListingBook =
        serde_json::from_value(serde_json::json!({
            "book_id":"100", "book_name":"测试书", "author":"作者", "genre_type":"0",
            "score":"9.3", "category":"传统玄幻", "creation_status":"0",
            "read_count":"192140", "thumb_url":"https://example.com/cover.jpg"
        }))
        .unwrap();
    assert_eq!(b.rating_label(), "9.3 分");
    assert_eq!(b.status_label(), "完结");
    assert_eq!(b.readers_label(), "近14天阅读人数：192140");
    assert_eq!(b.category_label(), "传统玄幻");
    let b: hongguo_reader_demo::bookstore::ListingBook =
        serde_json::from_value(serde_json::json!({
            "book_id":"100", "book_name":"测试书", "author":"作者", "genre_type":"0",
            "score":"0", "creation_status":"7", "read_count":"invalid"
        }))
        .unwrap();
    assert_eq!(b.rating_label(), "暂无评分");
    assert_eq!(b.status_label(), "状态未知");
    assert_eq!(b.readers_label(), "近14天阅读人数：暂无数据");
    assert_eq!(b.category_label(), "分类暂无");
}
#[test]
fn additional_verified_novel_categories_are_accepted() {
    for category_id in [1, 10, 1139, 5, 259, 1141, 512, 9, 16, 258, 511] {
        let query = hongguo_reader_demo::bookstore::BrowseQuery {
            category_id,
            ..Default::default()
        };
        assert!(query.validate().is_ok());
    }
}

#[test]
fn default_all_hot_aggregates_category_cursors_transactionally() {
    let query = BrowseQuery::default();
    assert_eq!(query.category_id, 0);
    assert!(query.hot);
    let mut all = AllBrowse::default();
    let requests = all.requests(&query).unwrap();
    assert_eq!(requests.len(), 11);
    assert!(requests.iter().any(|q| q.category_id == 1));
    assert!(requests.iter().any(|q| q.category_id == 10));
    assert!(requests.iter().any(|q| q.category_id == 1139));
    assert!(requests.iter().any(|q| q.category_id == 5));
    assert!(
        requests
            .iter()
            .all(|q| ![512, 1141].contains(&q.category_id))
    );
    assert!(requests.iter().all(|q| q.category_id != 0 && q.hot));
    let pages = requests
        .iter()
        .enumerate()
        .map(|(i, _)| page(8, i != 0, &["123"]))
        .collect();
    let merged = all.apply(&query, pages).unwrap();
    assert_eq!(merged.books.len(), 1);
    assert_eq!(merged.offset, 1);
    let next = BrowseQuery {
        offset: 1,
        ..query.clone()
    };
    let requests = all.requests(&next).unwrap();
    assert_eq!(requests.len(), 10);
    assert!(requests.iter().all(|q| q.offset == 8));
    assert!(all.apply(&next, Vec::new()).is_err());
    assert_eq!(all.requests(&next).unwrap(), requests);
    all.apply(
        &next,
        requests.iter().map(|_| page(16, false, &["456"])).collect(),
    )
    .unwrap();
    assert!(all.requests(&next).is_err());
}

#[test]
fn lost_aggregate_continuation_can_be_replayed_without_skipping_the_committed_page() {
    let first = BrowseQuery::default();
    let mut all = AllBrowse::default();
    let pages = all
        .requests(&first)
        .unwrap()
        .iter()
        .map(|_| page(8, true, &["123"]))
        .collect();
    all.apply(&first, pages).unwrap();
    let second = BrowseQuery {
        offset: 1,
        ..first.clone()
    };
    let pages = all
        .requests(&second)
        .unwrap()
        .iter()
        .map(|_| page(16, true, &["456"]))
        .collect();
    all.apply(&second, pages).unwrap();
    // The consumer timed out and discarded this response after the producer committed.
    let recovered = all
        .replay(&second)
        .expect("retry must recover the lost batch");
    assert_eq!(recovered.books[0].book.book_id, "456");
    assert_eq!(recovered.offset, 2);
    assert!(recovered.has_more);
    assert_eq!(all.replay(&second).unwrap().offset, 2);
    let next = BrowseQuery {
        offset: 2,
        ..first.clone()
    };
    assert!(all.requests(&next).unwrap().iter().all(|q| q.offset == 16));
    assert!(
        all.replay(&BrowseQuery {
            completed: true,
            ..second
        })
        .is_none()
    );
    assert!(
        all.replay(&first).is_none(),
        "a first-page request must refresh rather than replay"
    );
}

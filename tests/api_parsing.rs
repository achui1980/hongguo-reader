use hongguo_reader_demo::model::{ParseError, parse_catalog, parse_detail};
use serde_json::{Value, json};

const DETAIL: &str = include_str!("fixtures/detail.json");
const CATALOG: &str = include_str!("fixtures/catalog.json");

#[test]
fn detail_reads_metadata_directly_from_data_and_preserves_numeric_strings() {
    let detail = parse_detail(DETAIL).unwrap();
    assert_eq!(detail.book.book_id, "90000000000000000001");
    assert_eq!(detail.book.title, "Synthetic Book");
    assert_eq!(detail.book.author, "Synthetic Author");
    assert_eq!(detail.word_number.as_deref(), Some("1200"));
    assert_eq!(detail.serial_count.as_deref(), Some("2"));
    assert_eq!(detail.creation_status.as_deref(), Some("1"));
}

#[test]
fn catalog_uses_item_data_list_and_preserves_server_order_with_zero_based_indices() {
    let catalog = parse_catalog(CATALOG).unwrap();
    assert_eq!(catalog.book.book_id, "90000000000000000001");
    assert_eq!(catalog.book.title, "Synthetic Book");
    assert_eq!(catalog.book.author, "Synthetic Author");
    let chapters: Vec<_> = catalog
        .chapters
        .iter()
        .map(|chapter| {
            (
                chapter.item_id.as_str(),
                chapter.title.as_str(),
                chapter.chapter_index,
            )
        })
        .collect();
    assert_eq!(
        chapters,
        vec![
            ("90000000000000000009", "Synthetic Chapter A", 0),
            ("90000000000000000002", "Synthetic Chapter B", 1),
        ]
    );
}

#[test]
fn detail_allows_missing_or_null_optional_fields_and_ignores_ancillary_fields() {
    for data in [
        json!({"book_id":"synthetic-book", "book_name":"Title", "author":"Author"}),
        json!({"book_id":"synthetic-book", "book_name":"Title", "author":"Author",
            "word_number":null, "serial_count":null, "creation_status":null,
            "author_info":{"user_name":"Synthetic"}}),
    ] {
        let detail =
            parse_detail(&json!({"code":0,"message":"ok","data":data}).to_string()).unwrap();
        assert_eq!(detail.word_number, None);
        assert_eq!(detail.serial_count, None);
        assert_eq!(detail.creation_status, None);
    }
}

#[test]
fn catalog_accepts_secondary_catalog_rows_without_using_them_as_chapters() {
    let mut value: Value = serde_json::from_str(CATALOG).unwrap();
    value["data"]["catalog_data"] = json!([
        {"catalog_id":"synthetic-volume", "catalog_title":"Volume", "item_id":"other-item"}
    ]);
    let catalog = parse_catalog(&value.to_string()).unwrap();
    assert_eq!(catalog.chapters.len(), 2);
    assert_eq!(catalog.chapters[0].item_id, "90000000000000000009");
}

#[test]
fn business_code_is_checked_before_success_data_shape_and_diagnostics_are_sanitized() {
    type Parser = fn(&str) -> Result<(), ParseError>;
    let parsers: [Parser; 2] = [
        |input| parse_detail(input).map(|_| ()),
        |input| parse_catalog(input).map(|_| ()),
    ];
    for parse in parsers {
        let error = parse(r#"{"code":101104,"message":"SYNTHETIC_PRIVATE","data":{"item_list":[],"book_info":{}}}"#).unwrap_err();
        assert_eq!(error, ParseError::Business { code: 101104 });
        assert!(!format!("{error} {error:?}").contains("SYNTHETIC_PRIVATE"));
    }
}

#[test]
fn malformed_json_is_distinct_from_invalid_envelope() {
    assert_eq!(parse_detail("{broken"), Err(ParseError::InvalidJson));
    for value in [
        json!(null),
        json!([]),
        json!({"code":"0","message":"ok","data":{}}),
        json!({"code":false,"message":"ok","data":{}}),
        json!({"code":0.0,"message":"ok","data":{}}),
        json!({"message":"ok","data":{}}),
        json!({"code":0,"data":{}}),
        json!({"code":0,"message":"ok"}),
    ] {
        assert_eq!(
            parse_detail(&value.to_string()),
            Err(ParseError::InvalidShape)
        );
    }
}

#[test]
fn detail_rejects_missing_blank_or_wrongly_typed_required_metadata() {
    for field in ["book_id", "book_name", "author"] {
        for invalid in [Value::Null, json!(123), json!(""), json!("  ")] {
            let mut value: Value = serde_json::from_str(DETAIL).unwrap();
            value["data"][field] = invalid;
            assert_eq!(
                parse_detail(&value.to_string()),
                Err(ParseError::InvalidShape)
            );
        }
        let mut value: Value = serde_json::from_str(DETAIL).unwrap();
        value["data"].as_object_mut().unwrap().remove(field);
        assert_eq!(
            parse_detail(&value.to_string()),
            Err(ParseError::InvalidShape)
        );
    }
    let mut value: Value = serde_json::from_str(DETAIL).unwrap();
    value["data"]["word_number"] = json!(1200);
    assert_eq!(
        parse_detail(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
    value["data"] =
        json!({"book_info":{"book_id":"synthetic-book","book_name":"Title","author":"Author"}});
    assert_eq!(
        parse_detail(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
}

#[test]
fn catalog_rejects_missing_primary_list_or_invalid_rows_instead_of_falling_back() {
    for invalid in [
        Value::Null,
        json!({}),
        json!([{"item_id":12,"title":"Title"}]),
        json!([{"item_id":"synthetic-item","title":" "}]),
        json!([{"item_id":"","title":"Title"}]),
        json!([{"item_id":"synthetic-item"}]),
    ] {
        let mut value: Value = serde_json::from_str(CATALOG).unwrap();
        value["data"]["item_data_list"] = invalid;
        assert_eq!(
            parse_catalog(&value.to_string()),
            Err(ParseError::InvalidShape)
        );
    }
    let mut value: Value = serde_json::from_str(CATALOG).unwrap();
    value["data"]
        .as_object_mut()
        .unwrap()
        .remove("item_data_list");
    assert_eq!(
        parse_catalog(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
    value["data"]["item_data_list"] = json!([]);
    assert!(
        parse_catalog(&value.to_string())
            .unwrap()
            .chapters
            .is_empty()
    );
    value["data"]["book_info"] = json!({});
    assert_eq!(
        parse_catalog(&value.to_string()),
        Err(ParseError::InvalidShape)
    );
}

#[test]
fn shape_errors_do_not_echo_response_values() {
    let error = parse_detail(r#"{"code":0,"message":"SYNTHETIC_PRIVATE","data":{"book_id":"SYNTHETIC_PRIVATE","book_name":{},"author":"Author"}}"#).unwrap_err();
    assert_eq!(error, ParseError::InvalidShape);
    assert!(!format!("{error} {error:?}").contains("SYNTHETIC_PRIVATE"));
}

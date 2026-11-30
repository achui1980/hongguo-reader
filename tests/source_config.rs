use hongguo_reader_demo::source_config::parse_source_config;

#[test]
fn only_known_version_and_adapter_are_accepted() {
    let valid = serde_json::json!({"version":1,"id":"hongguo","name":" 红果 ","adapter":"hongguo"});
    assert_eq!(parse_source_config(&serde_json::to_vec(&valid).unwrap()).unwrap().name, "红果");
    for (field, value) in [
        ("version", serde_json::json!(2)),
        ("id", serde_json::json!("other")),
        ("adapter", serde_json::json!("other")),
        ("name", serde_json::json!(" ")),
        ("endpoint", serde_json::json!("unexpected")),
    ] {
        let mut invalid = valid.clone();
        invalid[field] = value;
        assert!(parse_source_config(&serde_json::to_vec(&invalid).unwrap()).is_err(), "{field}");
    }
}

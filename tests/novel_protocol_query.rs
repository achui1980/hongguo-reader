use hongguo_reader_demo::novel_protocol::query::encode_query;

#[test]
fn query_preserves_order_duplicates_and_sdk_escape_rules() {
    let pairs = vec![
        ("x".into(), "a b+".into()),
        ("x".into(), "中文".into()),
        ("punct".into(), "-_.!~*'()".into()),
    ];
    assert_eq!(
        encode_query(&pairs),
        "x=a%20b%2B&x=%E4%B8%AD%E6%96%87&punct=-_.!~*'()"
    );
}

#[test]
fn query_encodes_delimiters_without_introducing_extra_parameters() {
    assert_eq!(
        encode_query(&[("a&b".into(), "=/\n".into())]),
        "a%26b=%3D%2F%0A"
    );
}

#[test]
fn query_preserves_empty_keys_values_and_no_parameters() {
    assert_eq!(encode_query(&[]), "");
    assert_eq!(encode_query(&[("".into(), "".into())]), "=");
    assert_eq!(encode_query(&[("key".into(), "".into())]), "key=");
}

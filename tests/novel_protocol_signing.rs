use hongguo_reader_demo::novel_protocol::{ProtocolError, signing::conformance::*};
use serde_json::Value;

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}
fn field(v: &Value, name: &str) -> Vec<u8> {
    bytes(v[name].as_str().unwrap())
}
fn fixture(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

#[test]
fn sm3_matches_go_across_padding_boundaries() {
    let f = fixture(include_str!(
        "fixtures/novel_protocol/signing-primitives.json"
    ));
    for case in f["sm3"].as_array().unwrap() {
        assert_eq!(
            sm3(&field(case, "input_hex")).as_slice(),
            field(case, "digest_hex")
        );
    }
}

#[test]
fn message_encoding_matches_go_at_integer_boundaries() {
    let f = fixture(include_str!(
        "fixtures/novel_protocol/signing-primitives.json"
    ));
    for case in f["varint"].as_array().unwrap() {
        assert_eq!(
            varint(case["value"].as_u64().unwrap()),
            field(case, "encoded_hex")
        );
    }
    for case in f["zigzag"].as_array().unwrap() {
        assert_eq!(
            zigzag(case["value"].as_i64().unwrap()),
            case["encoded"].as_u64().unwrap()
        );
    }
    let mut encoded = proto_bytes(300, b"synthetic");
    encoded.extend(proto_bytes(4, b""));
    encoded.extend(proto_bytes(5, "正文".as_bytes()));
    encoded.extend(proto_sint(7, i64::MIN));
    encoded.extend(proto_float(8, 1.25));
    assert_eq!(encoded, field(&f, "proto_hex"));
}

#[test]
fn signature_digest_mixers_match_go_fixed_width_arithmetic() {
    let f = fixture(include_str!(
        "fixtures/novel_protocol/signing-primitives.json"
    ));
    let digest: [u8; 16] = field(&f, "digest_hex").try_into().unwrap();
    assert_eq!(
        get_iv(f["iv_seed"].as_u64().unwrap() as u32, &digest),
        f["iv_result"].as_u64().unwrap() as u32
    );
    assert_eq!(sum_md5(&digest), f["sum_md5"].as_u64().unwrap() as u32);
}

#[test]
fn custom_aes_v3_matches_go_all_four_tables() {
    let f = fixture(include_str!("fixtures/novel_protocol/signing-aes-v3.json"));
    for c in f.as_array().unwrap() {
        let key: [u8; 16] = field(c, "key_hex").try_into().unwrap();
        let iv: [u8; 16] = field(c, "iv_hex").try_into().unwrap();
        let ts = c["timestamp"].as_u64().unwrap() as u32;
        assert_eq!(aes_keys(&key, ts).as_slice(), field(c, "keys_hex"));
        assert_eq!(aes_block(&key, &key, ts).as_slice(), field(c, "block_hex"));
        assert_eq!(
            aes_encrypt(&key, &iv, &field(c, "data_hex"), ts).unwrap(),
            field(c, "encrypted_hex")
        );
    }
}

#[test]
fn custom_aes_v3_rejects_short_and_oversized_inputs() {
    assert_eq!(
        aes_encrypt(&[0; 16], &[0; 16], &[0; 247], 0),
        Err(ProtocolError::InvalidInput)
    );
    assert_eq!(
        aes_encrypt(&[0; 16], &[0; 16], &vec![0; 8 * 1024 * 1024 + 1], 0),
        Err(ProtocolError::TooLarge)
    );
}

#[test]
fn f13_matches_go_and_rejects_unimplemented_branches() {
    let f = fixture(include_str!("fixtures/novel_protocol/signing-f13.json"));
    for c in f.as_array().unwrap() {
        let query: [u8; 32] = field(c, "query_sm3_hex").try_into().unwrap();
        let body: [u8; 16] = field(c, "body_md5_hex").try_into().unwrap();
        let ts = c["timestamp"].as_u64().unwrap() as u32;
        assert_eq!(
            f13_variant(&query, &body, ts),
            c["variant"].as_u64().unwrap() as u32
        );
        if c["supported"].as_bool().unwrap() {
            assert_eq!(
                f13(&query, &body, ts).unwrap().as_slice(),
                field(c, "digest_hex")
            );
        } else {
            assert_eq!(
                f13(&query, &body, ts),
                Err(ProtocolError::UnsupportedSignatureVariant)
            );
        }
    }
}

#[test]
fn gorgon_matches_go_and_distinguishes_empty_post_from_get() {
    let f = fixture(include_str!("fixtures/novel_protocol/signing-gorgon.json"));
    for c in f.as_array().unwrap() {
        let body = field(c, "body_hex");
        let flags: [u8; 2] = field(c, "flags_hex").try_into().unwrap();
        let input = c["has_body"].as_bool().unwrap().then_some(body.as_slice());
        assert_eq!(
            gorgon(
                c["query"].as_str().unwrap(),
                input,
                c["timestamp"].as_u64().unwrap() as u32,
                c["random"].as_u64().unwrap() as u32,
                flags
            ),
            c["signature"].as_str().unwrap()
        );
    }
}

#[test]
fn helios_matches_go_at_timestamp_boundaries() {
    let f = fixture(include_str!("fixtures/novel_protocol/signing-helios.json"));
    for c in f.as_array().unwrap() {
        assert_eq!(
            helios(
                c["timestamp"].as_u64().unwrap() as u32,
                c["random"].as_u64().unwrap() as u32
            ),
            c["signature"].as_str().unwrap()
        );
    }
}

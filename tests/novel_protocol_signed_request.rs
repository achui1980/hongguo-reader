use hongguo_reader_demo::novel_protocol::signing::{Entropy, SigningEnvironment, sign_request};
use serde_json::Value;

fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks_exact(2)
        .map(|chunk| u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap())
        .collect()
}
fn fixtures() -> Value {
    serde_json::from_str(include_str!(
        "fixtures/novel_protocol/signing-requests.json"
    ))
    .unwrap()
}

#[test]
fn full_get_and_post_signatures_match_fixed_go_environment() {
    for case in fixtures().as_array().unwrap() {
        let pairs: Vec<(String, String)> = serde_json::from_value(case["pairs"].clone()).unwrap();
        let entropy: Entropy = serde_json::from_value(case["entropy"].clone()).unwrap();
        let env: SigningEnvironment = serde_json::from_value(case["environment"].clone()).unwrap();
        let body = bytes(case["body_hex"].as_str().unwrap());
        let signed = sign_request(
            &pairs,
            case["now_ms"].as_i64().unwrap(),
            case["device_id"].as_str().unwrap(),
            case["has_body"]
                .as_bool()
                .unwrap()
                .then_some(body.as_slice()),
            &entropy,
            &env,
        )
        .ok()
        .expect("complete portable signature");
        assert_eq!(signed.query, case["query"].as_str().unwrap());
        let expected: std::collections::BTreeMap<String, String> =
            serde_json::from_value(case["headers"].clone()).unwrap();
        assert_eq!(signed.headers, expected);
    }
}

#[test]
fn query_and_exact_body_bytes_affect_signatures_deterministically() {
    let fixture = fixtures();
    let case = &fixture[2];
    let mut pairs: Vec<(String, String)> = serde_json::from_value(case["pairs"].clone()).unwrap();
    let entropy: Entropy = serde_json::from_value(case["entropy"].clone()).unwrap();
    let env: SigningEnvironment = serde_json::from_value(case["environment"].clone()).unwrap();
    let mut body = bytes(case["body_hex"].as_str().unwrap());
    let sign = |p: &[(String, String)], b: &[u8]| {
        sign_request(
            p,
            case["now_ms"].as_i64().unwrap(),
            case["device_id"].as_str().unwrap(),
            Some(b),
            &entropy,
            &env,
        )
        .ok()
        .unwrap()
    };
    let original = sign(&pairs, &body);
    assert_eq!(original.headers, sign(&pairs, &body).headers);
    pairs[1].1.push('x');
    let changed_query = sign(&pairs, &body);
    assert_ne!(original.query, changed_query.query);
    assert_ne!(
        original.headers["x-medusa"],
        changed_query.headers["x-medusa"]
    );
    pairs[1].1.pop();
    body.push(b' ');
    let changed_body = sign(&pairs, &body);
    assert_ne!(
        original.headers["x-ss-stub"],
        changed_body.headers["x-ss-stub"]
    );
    assert_ne!(
        original.headers["x-medusa"],
        changed_body.headers["x-medusa"]
    );
    assert_ne!(
        original.headers["x-gorgon"],
        changed_body.headers["x-gorgon"]
    );
}

#[test]
fn signing_rejects_invalid_times_id_environment_and_oversized_body() {
    use hongguo_reader_demo::novel_protocol::ProtocolError;
    let fixture = fixtures();
    let case = &fixture[0];
    let pairs: Vec<(String, String)> = serde_json::from_value(case["pairs"].clone()).unwrap();
    let entropy: Entropy = serde_json::from_value(case["entropy"].clone()).unwrap();
    let mut env: SigningEnvironment = serde_json::from_value(case["environment"].clone()).unwrap();
    let now = case["now_ms"].as_i64().unwrap();
    for time in [-1, i64::MAX] {
        assert_eq!(
            sign_request(&pairs, time, "1234", None, &entropy, &env).err(),
            Some(ProtocolError::InvalidInput)
        );
    }
    for id in ["0", "-1", "PRIVATE_MARKER", "18446744073709551616"] {
        assert_eq!(
            sign_request(&pairs, now, id, None, &entropy, &env).err(),
            Some(ProtocolError::InvalidInput)
        );
    }
    env.request_counter = u64::MAX;
    assert_eq!(
        sign_request(&pairs, now, "1234", None, &entropy, &env).err(),
        Some(ProtocolError::InvalidInput)
    );
    env.request_counter = 43;
    assert_eq!(
        sign_request(
            &pairs,
            now,
            "1234",
            Some(&vec![0; 8 * 1024 * 1024 + 1]),
            &entropy,
            &env
        )
        .err(),
        Some(ProtocolError::TooLarge)
    );
}

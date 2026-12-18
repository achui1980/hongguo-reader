use base64::{Engine as _, engine::general_purpose::STANDARD};
use hongguo_reader_demo::novel_protocol::{
    ProtocolError,
    client::{build_key_registration, parse_catalog, parse_chapter},
};
use serde_json::json;

#[test]
fn catalog_returns_observed_items_without_inventing_a_total() {
    let raw = serde_json::to_vec(&json!({"code":0,"data":{"item_data_list":[{"item_id":"1234567890123456","title":"第一章"}],"total":5000}})).unwrap();
    let catalog = parse_catalog(&raw).ok().expect("valid catalog");
    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].title, "第一章");
    for raw in [
        br#"{"code":110,"data":{}}"#.as_slice(),
        b"{}",
        b"PRIVATE_MARKER",
    ] {
        assert!(parse_catalog(raw).is_err());
        assert!(
            !parse_catalog(raw)
                .err()
                .unwrap()
                .to_string()
                .contains("PRIVATE_MARKER")
        );
    }
}
#[test]
fn chapter_requires_ciphertext_and_supported_metadata_not_a_registration_challenge() {
    let data = json!({"content":STANDARD.encode([7u8;32]),"key_version":7,"compress_status":1,"crypt_status":0,"text_type":2});
    let raw = serde_json::to_vec(&json!({"code":0,"data":data})).unwrap();
    let chapter = parse_chapter(&raw).ok().expect("valid ciphertext");
    assert_eq!(chapter.key_version, 7);
    assert_eq!(chapter.raw_response, raw);
    let challenge = br#"{"code":0,"data":{"content":"PRIVATE","crypt_status":2}}"#;
    assert_eq!(
        parse_chapter(challenge).err(),
        Some(ProtocolError::KeyRegistrationRequired)
    );
    for (field, value) in [
        ("content", json!("")),
        ("content", json!("%%%")),
        ("key_version", json!(null)),
        ("compress_status", json!(5)),
        ("text_type", json!(5)),
    ] {
        let mut bad = data.clone();
        bad[field] = value;
        assert_eq!(
            parse_chapter(&serde_json::to_vec(&json!({"code":0,"data":bad})).unwrap()).err(),
            Some(ProtocolError::InvalidResponse)
        );
    }
}
#[test]
fn key_registration_matches_existing_wrapping_protocol_without_decrypting_a_chapter() {
    use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
    let key = [7u8; 16];
    let body = build_key_registration("1234567890123456", &key, &[9u8; 8])
        .ok()
        .expect("valid registration");
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["keyver"], 1);
    let payload = STANDARD.decode(body["content"].as_str().unwrap()).unwrap();
    assert_eq!(payload.len(), 48);
    assert_eq!(&payload[..16], b"0909090909090909");
    let plain = cbc::Decryptor::<aes::Aes128>::new_from_slices(&key, &payload[..16])
        .unwrap()
        .decrypt_padded_vec_mut::<Pkcs7>(&payload[16..])
        .unwrap();
    assert_eq!(plain.len(), 16);
    assert_eq!(&plain[..8], &1234567890123456u64.to_le_bytes());
    assert_eq!(&plain[8..], &[0u8; 8]);
}

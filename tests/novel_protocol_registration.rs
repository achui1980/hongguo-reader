use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use hongguo_reader_demo::novel_protocol::{
    ProtocolError, RegistrationIdentity,
    registration::{bootstrap_plaintext, parse_registration, register_body, tt_encrypt},
};
use serde::Deserialize;
use sha2::{Digest, Sha512};
use std::io::Read;

#[derive(Deserialize)]
struct Fixture {
    now_ms: i64,
    profile: RegistrationIdentity,
}

fn fixture() -> Fixture {
    serde_json::from_slice(include_bytes!(
        "fixtures/novel_protocol/registration-input.json"
    ))
    .unwrap()
}

#[test]
fn tt_data_matches_pinned_go_bytes() {
    assert_eq!(
        tt_encrypt(include_bytes!("fixtures/novel_protocol/tt-input.bin")).unwrap(),
        include_bytes!("fixtures/novel_protocol/tt-envelope.bin")
    );
}

#[test]
fn registration_payloads_are_bounded_before_processing() {
    let oversized = vec![b' '; 8 * 1024 * 1024 + 1];
    assert_eq!(tt_encrypt(&oversized).err(), Some(ProtocolError::TooLarge));
    assert_eq!(
        parse_registration(&oversized).err(),
        Some(ProtocolError::TooLarge)
    );
}

#[test]
fn bootstrap_json_matches_go_field_order_types_and_timestamps() {
    let input = fixture();
    assert_eq!(
        bootstrap_plaintext(&input.profile, input.now_ms).unwrap(),
        include_bytes!("fixtures/novel_protocol/bootstrap-plaintext.json")
    );
}

#[test]
fn registration_body_is_a_valid_tt_data_envelope() {
    let input = fixture();
    let body = register_body(&input.profile, input.now_ms).unwrap();
    assert_eq!(&body[..6], &[0x74, 0x63, 0x05, 0x10, 0, 0]);
    assert_eq!((body.len() - 38) % 16, 0);
    assert!(body.len() > 102);
}

fn unwrap_tt_data(body: &[u8]) -> Vec<u8> {
    // Independently unpack both language implementations. Gzip backends may
    // choose different DEFLATE blocks, but the authenticated input must match.
    let constant = "4dd4c2e6b83162090e52b3c7a6733ba41cb2462b829ab58a196b39db57177524f49baf7f08e8d68d26a72e37c1a95a2f1f05a51892aef2949732b62a38aadd58";
    let decoded: Vec<u8> = constant
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let mut derivation = Sha512::digest(&body[6..38]).to_vec();
    derivation.extend_from_slice(&decoded);
    let key_iv = Sha512::digest(&derivation);
    let plain = cbc::Decryptor::<aes::Aes128>::new_from_slices(&key_iv[..16], &key_iv[16..32])
        .unwrap()
        .decrypt_padded_vec_mut::<Pkcs7>(&body[38..])
        .unwrap();
    assert_eq!(&plain[..64], Sha512::digest(&plain[64..]).as_slice());
    plain[64..].to_vec()
}

#[test]
fn registration_gzip_matches_go_payload_timestamp_and_operating_system() {
    let input = fixture();
    for body in [
        register_body(&input.profile, input.now_ms).unwrap(),
        include_bytes!("fixtures/novel_protocol/registration-body.bin").to_vec(),
    ] {
        let gzip = unwrap_tt_data(&body);
        assert_eq!(&gzip[..3], &[0x1f, 0x8b, 8]);
        assert_eq!(&gzip[4..8], &((input.now_ms / 1000) as u32).to_le_bytes());
        assert_eq!(gzip[9], 255);
        let mut plain = Vec::new();
        flate2::read::GzDecoder::new(gzip.as_slice())
            .read_to_end(&mut plain)
            .unwrap();
        assert_eq!(
            plain,
            include_bytes!("fixtures/novel_protocol/bootstrap-plaintext.json")
        );
    }
}

#[test]
fn bootstrap_preserves_go_html_and_unicode_separator_escaping() {
    let mut input = fixture();
    input.profile.device.brand = "Synthetic<&>\u{2028}\u{2029}".into();
    let encoded = bootstrap_plaintext(&input.profile, input.now_ms).unwrap();
    let text = String::from_utf8(encoded).unwrap();
    assert!(text.contains("Synthetic\\u003c\\u0026\\u003e\\u2028\\u2029"));
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["header"]["device_brand"], input.profile.device.brand);
}

#[test]
fn registration_parses_nonzero_string_or_numeric_ids() {
    for raw in [
        br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#.as_slice(),
        br#"{"device_id_str":1234567890123456,"install_id_str":2234567890123456}"#.as_slice(),
    ] {
        let result = parse_registration(raw).unwrap();
        assert_eq!(result.device_id, "1234567890123456");
        assert_eq!(result.install_id, "2234567890123456");
    }
}

#[test]
fn registration_rejects_invalid_ids_without_echoing_private_values() {
    for raw in [
        b"not json".as_slice(),
        br#"{"device_id_str":"PRIVATE_MARKER","install_id_str":"1"}"#,
        br#"{"device_id_str":"0","install_id_str":"1"}"#,
        br#"{"device_id_str":"1","install_id_str":0}"#,
        br#"{"device_id_str":-1,"install_id_str":"1"}"#,
        br#"{"device_id_str":1.5,"install_id_str":"1"}"#,
        br#"{"device_id_str":true,"install_id_str":"1"}"#,
        br#"{"device_id_str":"1"}"#,
        br#"{"device_id_str":"1","device_id_str":"2","install_id_str":"3"}"#,
    ] {
        let error = parse_registration(raw)
            .err()
            .expect("invalid response accepted");
        assert_eq!(error, ProtocolError::InvalidResponse);
        assert!(!error.to_string().contains("PRIVATE_MARKER"));
        assert!(std::error::Error::source(&error).is_none());
    }
}

#[test]
fn registration_refuses_invalid_timestamp_or_device_before_encoding() {
    let mut input = fixture();
    assert!(bootstrap_plaintext(&input.profile, -1).is_err());
    input.profile.device.model = "broken\r\nheader".into();
    assert!(register_body(&input.profile, input.now_ms).is_err());
}

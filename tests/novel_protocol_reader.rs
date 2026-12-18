use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use base64::{Engine, engine::general_purpose::STANDARD};
use hongguo_reader_demo::{
    identity::WrappingKey,
    novel_protocol::{
        ProtocolError,
        client::EncryptedChapter,
        profile::KeyBinding,
        reader::{ReaderError, decode_chapter},
    },
};
use std::io::Write;

fn encrypted(bytes: &[u8], key: &[u8; 16]) -> String {
    let iv = [3; 16];
    let cipher = cbc::Encryptor::<aes::Aes128>::new(key.into(), (&iv).into())
        .encrypt_padded_vec_mut::<Pkcs7>(bytes);
    STANDARD.encode([iv.to_vec(), cipher].concat())
}
fn fixture(compressed: bool) -> (EncryptedChapter, KeyBinding, WrappingKey) {
    let html = "<p>第一章</p><p>这里是真实解密流程的合成正文。</p>".as_bytes();
    let key = [9; 16];
    let wrapping = [7; 16];
    let payload = if compressed {
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gzip.write_all(html).unwrap();
        gzip.finish().unwrap()
    } else {
        html.to_vec()
    };
    let response = serde_json::to_vec(&serde_json::json!({
        "code":0,"data":{"key":encrypted(&key, &wrapping),"keyver":7}
    }))
    .unwrap();
    (
        EncryptedChapter {
            content: encrypted(&payload, &key),
            key_version: 7,
            compress_status: i64::from(compressed),
            crypt_status: 0,
            text_type: 2,
            raw_response: Vec::new(),
        },
        KeyBinding {
            device_id: "1234567890123456".into(),
            key_version: 7,
            response,
        },
        WrappingKey::new(wrapping),
    )
}
#[test]
fn existing_decoder_reads_new_protocol_ciphertext_and_compression_metadata() {
    for compressed in [false, true] {
        let (chapter, binding, wrapping) = fixture(compressed);
        let text = decode_chapter(&chapter, &binding, &wrapping).unwrap();
        assert!(text.contains("第一章"));
        assert!(text.contains("这里是真实解密流程的合成正文。"));
        assert!(!text.contains("<p>"));
    }
}
#[test]
fn mismatched_key_version_is_rejected_before_decryption() {
    let (chapter, mut binding, wrapping) = fixture(false);
    binding.key_version = 8;
    assert_eq!(
        decode_chapter(&chapter, &binding, &wrapping).err(),
        Some(ReaderError::Protocol(ProtocolError::KeyVersionMismatch))
    );
}

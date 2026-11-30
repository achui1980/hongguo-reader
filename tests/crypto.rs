use aes::cipher::{
    BlockEncryptMut, KeyIvInit,
    block_padding::{NoPadding, Pkcs7},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hongguo_reader_demo::{
    crypto::{
        ChapterKey, CryptoError, MAX_CONTENT_B64_BYTES, MAX_PLAINTEXT_BYTES, decrypt_chapter,
        html_to_readable, unwrap_legacy_key,
    },
    identity::WrappingKey,
    model::RegisteredKey,
};
use std::io::Write;

#[test]
fn chapter_metadata_requires_explicit_supported_compression_and_key_version() {
    use hongguo_reader_demo::api::{ApiError, EncryptedChapter, parse_chapter};
    for (compression, expected) in [(0, false), (1, true)] {
        let body = serde_json::json!({"code":0,"message":"ok","data":{
            "content":encrypt(b"<p>synthetic</p>", &KEY),
            "compress_status":compression,"key_version":42,"crypt_status":0,"text_type":1}})
        .to_string();
        let chapter: EncryptedChapter = parse_chapter(&body).unwrap();
        assert_eq!(chapter.compressed, expected);
        assert_eq!(chapter.key_version, 42);
        assert!(!format!("{chapter:?}").contains(&chapter.content));
    }
    for patch in [
        serde_json::json!({"compress_status":2}),
        serde_json::json!({"compress_status":true}),
        serde_json::json!({"compress_status":null}),
        serde_json::json!({"key_version":0}),
        serde_json::json!({"key_version":"42"}),
        serde_json::json!({"content":""}),
        serde_json::json!({"crypt_status":1}),
        serde_json::json!({"text_type":3}),
    ] {
        let mut data = serde_json::json!({"content":"synthetic","compress_status":0,"key_version":42,"crypt_status":0,"text_type":1});
        data.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let input = serde_json::json!({"code":0,"message":"ok","data":data}).to_string();
        assert!(matches!(parse_chapter(&input), Err(ApiError::InvalidShape)));
    }
    for field in [
        "content",
        "compress_status",
        "key_version",
        "crypt_status",
        "text_type",
    ] {
        let mut data = serde_json::json!({"content":"synthetic","compress_status":0,"key_version":42,"crypt_status":0,"text_type":1});
        data.as_object_mut().unwrap().remove(field);
        assert!(matches!(
            parse_chapter(&serde_json::json!({"code":0,"message":"ok","data":data}).to_string()),
            Err(ApiError::InvalidShape)
        ));
    }
    assert!(matches!(
        parse_chapter(r#"{"code":7,"message":"secret","data":null}"#),
        Err(ApiError::Business { code: 7 })
    ));
    let data = serde_json::json!({"content":"A".repeat(MAX_CONTENT_B64_BYTES+1),"compress_status":0,"key_version":42,"crypt_status":0,"text_type":1});
    assert!(serde_json::from_value::<EncryptedChapter>(data).is_err());
}

const KEY: [u8; 16] = [0x37; 16];
const WRAPPER: [u8; 16] = [0x91; 16];

#[test]
fn text_type_two_registration_challenge_is_not_encrypted_chapter_data() {
    use hongguo_reader_demo::api::ChapterResponse;
    let data = serde_json::json!({"content":"marker!","compress_status":0,
        "crypt_status":2,"text_type":2});
    assert!(matches!(
        serde_json::from_value::<ChapterResponse>(data.clone()),
        Ok(ChapterResponse::RegistrationRequired)
    ));
    for patch in [
        serde_json::json!({"text_type":3}),
        serde_json::json!({"compress_status":1}),
        serde_json::json!({"key_version":42}),
        serde_json::json!({"content":""}),
    ] {
        let mut malformed = data.clone();
        malformed
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(serde_json::from_value::<ChapterResponse>(malformed).is_err());
    }
}

#[test]
fn observed_text_type_two_still_requires_cbc_and_inert_html_projection() {
    use hongguo_reader_demo::api::parse_chapter;
    let body = serde_json::json!({"code":0,"message":"ok","data":{
        "content":encrypt(b"<p>Second book &amp; paragraph.</p><p>End.</p>", &KEY),
        "compress_status":0,"key_version":42,"crypt_status":0,"text_type":2}})
    .to_string();
    let chapter = parse_chapter(&body).expect("observed encrypted HTML text type must be admitted");
    let decoded = decrypt_chapter(&chapter.content, &key(), chapter.compressed).unwrap();
    assert_eq!(
        html_to_readable(&decoded).unwrap(),
        "Second book & paragraph.\n\nEnd."
    );
    let mut malformed: serde_json::Value = serde_json::from_str(&body).unwrap();
    malformed["data"]["content"] = "plaintext must never bypass decryption".into();
    let chapter = parse_chapter(&malformed.to_string()).unwrap();
    assert!(decrypt_chapter(&chapter.content, &key(), chapter.compressed).is_err());
}

fn encrypt(plain: &[u8], key: &[u8; 16]) -> String {
    let iv = [0x23; 16];
    let cipher = cbc::Encryptor::<aes::Aes128>::new(key.into(), (&iv).into())
        .encrypt_padded_vec_mut::<Pkcs7>(plain);
    STANDARD.encode([iv.as_slice(), &cipher].concat())
}

fn key() -> ChapterKey {
    ChapterKey::from_hex("37373737373737373737373737373737").unwrap()
}

fn registered(plain: &[u8]) -> RegisteredKey {
    RegisteredKey {
        legacy_key: encrypt(plain, &WRAPPER),
        key_version: 42,
        key_register_ts: None,
    }
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn unwrap_uses_raw_key_bytes_then_decrypts_iv_prefixed_body() {
    let key = unwrap_legacy_key(&registered(&KEY), &WrappingKey::new(WRAPPER)).unwrap();
    let html = "<p>合成 &amp; text。</p><p>Second <b>paragraph</b>.</p>";
    assert_eq!(
        decrypt_chapter(&encrypt(html.as_bytes(), &KEY), &key, false).unwrap(),
        html
    );
    assert_eq!(
        html_to_readable(html).unwrap(),
        "合成 & text。\n\nSecond paragraph."
    );
    // Independent Python cryptography AES-CBC/PKCS7 vector, synthetic key only.
    assert_eq!(decrypt_chapter("AAECAwQFBgcICQoLDA0OD+ymCfLHXyagVlqf750PGx5fgXl/LDHcKoyj4WMhXI/T2AUj/1Yu9NkjmEP+WT6iog==", &key, false).unwrap(), "<p>Independent 合成 vector.</p>");
}

#[test]
fn nist_cbc_known_answer_with_explicit_pkcs7_tail() {
    // NIST first plaintext block; append an independently encrypted padding block
    // using the known ciphertext as CBC IV. This catches hex-as-ASCII key mistakes.
    let hex_key = "2b7e151628aed2a6abf7158809cf4f3c";
    let key_bytes = [
        0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f,
        0x3c,
    ];
    let iv: Vec<u8> = (0..16).collect();
    let first = [
        0x76, 0x49, 0xab, 0xac, 0x81, 0x19, 0xb2, 0x46, 0xce, 0xe9, 0x8e, 0x9b, 0x12, 0xe9, 0x19,
        0x7d,
    ];
    let tail = cbc::Encryptor::<aes::Aes128>::new((&key_bytes).into(), (&first).into())
        .encrypt_padded_vec_mut::<Pkcs7>(&[]);
    // Known NIST plaintext is non-UTF8: reaching Utf8 proves decrypt and padding passed.
    assert_eq!(
        decrypt_chapter(
            &STANDARD.encode([iv, first.to_vec(), tail].concat()),
            &ChapterKey::from_hex(hex_key).unwrap(),
            false
        ),
        Err(CryptoError::Utf8)
    );
}

#[test]
fn compression_is_explicit_and_concatenated_members_are_checked() {
    let zipped = gzip("<p>压缩 &lt;ok&gt;</p>".as_bytes());
    assert_eq!(
        decrypt_chapter(&encrypt(&zipped, &KEY), &key(), true).unwrap(),
        "<p>压缩 &lt;ok&gt;</p>"
    );
    assert_eq!(
        decrypt_chapter(&encrypt(&zipped, &KEY), &key(), false),
        Err(CryptoError::Utf8)
    );
    let both = [gzip(b"first"), gzip(b"second")].concat();
    assert_eq!(
        decrypt_chapter(&encrypt(&both, &KEY), &key(), true).unwrap(),
        "firstsecond"
    );
    for bad in [
        b"not gzip".to_vec(),
        zipped[..zipped.len() - 1].to_vec(),
        [zipped.clone(), b"garbage".to_vec()].concat(),
    ] {
        assert_eq!(
            decrypt_chapter(&encrypt(&bad, &KEY), &key(), true),
            Err(CryptoError::Gzip)
        );
    }
    let mut corrupt = zipped;
    let len = corrupt.len();
    corrupt[len - 8] ^= 1;
    assert_eq!(
        decrypt_chapter(&encrypt(&corrupt, &KEY), &key(), true),
        Err(CryptoError::Gzip)
    );
}

#[test]
fn rejects_noncanonical_base64_and_invalid_block_shapes() {
    for bad in ["!secret!", "AAAA\n", "AB==", "AA", "AA=", "____"] {
        assert_eq!(
            decrypt_chapter(bad, &key(), false),
            Err(CryptoError::Base64)
        );
    }
    for len in [0, 1, 15, 16, 17, 31, 33, 47] {
        assert_eq!(
            decrypt_chapter(&STANDARD.encode(vec![0; len]), &key(), false),
            Err(CryptoError::Ciphertext)
        );
    }
}

#[test]
fn rejects_wrong_key_padding_utf8_and_bad_unwrapped_key_lengths() {
    let body = encrypt(b"synthetic", &KEY);
    let wrong = ChapterKey::from_hex("00000000000000000000000000000000").unwrap();
    assert_eq!(
        decrypt_chapter(&body, &wrong, false),
        Err(CryptoError::Padding)
    );
    for last in [0, 17, 2] {
        let mut block = [b'a'; 16];
        block[15] = last;
        let iv = [0x23; 16];
        let bad = cbc::Encryptor::<aes::Aes128>::new((&KEY).into(), (&iv).into())
            .encrypt_padded_vec_mut::<NoPadding>(&block);
        assert_eq!(
            decrypt_chapter(
                &STANDARD.encode([iv.as_slice(), &bad].concat()),
                &key(),
                false
            ),
            Err(CryptoError::Padding)
        );
    }
    assert_eq!(
        decrypt_chapter(&encrypt(&[0xff, 0xfe], &KEY), &key(), false),
        Err(CryptoError::Utf8)
    );
    for len in [0, 1, 15, 17, 23, 25, 31, 33] {
        assert!(matches!(
            unwrap_legacy_key(&registered(&vec![7; len]), &WrappingKey::new(WRAPPER)),
            Err(CryptoError::Key)
        ));
    }
    for hex in [
        "",
        "00",
        "gg373737373737373737373737373737",
        "3737373737373737373737373737373 ",
        "3737373737373737373737373737373é",
    ] {
        assert!(matches!(ChapterKey::from_hex(hex), Err(CryptoError::Key)));
    }
    assert!(matches!(
        unwrap_legacy_key(&registered(&KEY), &WrappingKey::new([0; 16])),
        Err(CryptoError::Padding)
    ));
}

#[test]
fn bounds_encoded_decrypted_and_expanded_inputs() {
    assert_eq!(
        decrypt_chapter(&"A".repeat(MAX_CONTENT_B64_BYTES + 1), &key(), false),
        Err(CryptoError::TooLarge)
    );
    let large = vec![b'a'; MAX_PLAINTEXT_BYTES + 1];
    for compressed in [false, true] {
        let data = if compressed {
            gzip(&large)
        } else {
            large.clone()
        };
        assert_eq!(
            decrypt_chapter(&encrypt(&data, &KEY), &key(), compressed),
            Err(CryptoError::TooLarge)
        );
    }
    assert_eq!(
        html_to_readable(&"a".repeat(MAX_PLAINTEXT_BYTES + 1)),
        Err(CryptoError::TooLarge)
    );
    let mut registration = registered(&KEY);
    registration.legacy_key = "A".repeat(129);
    assert!(matches!(
        unwrap_legacy_key(&registration, &WrappingKey::new(WRAPPER)),
        Err(CryptoError::TooLarge)
    ));
}

#[test]
fn readable_text_is_inert_decoded_once_and_handles_malformed_html() {
    let html = "<html><head><title>hidden</title><style>secret</style></head><body><p onclick='evil()'>A &amp; B &lt;img src=x&gt; &#x1f642;<br>line</p><script>evil('<p>secret</p>')</script><p>C<!-- secret --><img src='https://invalid/'>D &amp;lt;x&amp;gt;</p></body></html>";
    assert_eq!(
        html_to_readable(html).unwrap(),
        "A & B <img src=x> 🙂\nline\n\nCD &lt;x&gt;"
    );
    assert_eq!(
        html_to_readable("<P>one<p>two<b>!</b>").unwrap(),
        "one\n\ntwo!"
    );
    assert_eq!(
        html_to_readable("<div>plain</div><div>text</div>").unwrap(),
        "plain\n\ntext"
    );
    assert_eq!(
        html_to_readable("<p>A</p><script>unterminated secret").unwrap(),
        "A"
    );
    assert_eq!(html_to_readable("<p>\0</p>"), Err(CryptoError::Html));
    assert_eq!(
        html_to_readable("<script>secret</script>"),
        Err(CryptoError::Html)
    );
    assert_eq!(
        html_to_readable(&"<div>".repeat(300)),
        Err(CryptoError::Html)
    );
}

#[test]
fn html_comment_quote_crossover_cannot_hide_tokenizer_attributes() {
    for prefix in ["<!-- <x a=\" --><p b='\">'", "<!-- <x a=' --><p b=\"'>\""] {
        let attributes = (0..65).map(|i| format!(" a{i}=x")).collect::<String>();
        assert_eq!(
            html_to_readable(&format!("{prefix}{attributes}>A</p>")),
            Err(CryptoError::Html)
        );
    }
    // A normal quoted delimiter/comment remains admissible when all independent
    // candidates fit the budget; entity/text behavior is still handled by HTML5.
    assert_eq!(
        html_to_readable("<!-- <x a=\" --><p b='\">'>A</p>").unwrap(),
        "A"
    );
    // Each candidate is small, but their overlapping scans would be quadratic
    // without a shared work budget (roughly 1,000,000 byte visits for 2KiB).
    assert_eq!(
        html_to_readable(&format!("<!-- {} --> <p>A</p>", "<x".repeat(1000))),
        Err(CryptoError::Html)
    );
}

#[test]
fn html_preflight_bounds_attributes_before_tokenization() {
    // Unique names force the upstream duplicate detector to scan the entire list.
    let attrs = (0..65).map(|i| format!(" a{i}=x")).collect::<String>();
    assert_eq!(
        html_to_readable(&format!("<p{attrs}>A</p>")),
        Err(CryptoError::Html)
    );
    // Do not let quoted delimiters reset the preflight tag/attribute budgets.
    let quoted = (0..65).map(|i| format!(" a{i}='><'")).collect::<String>();
    assert_eq!(
        html_to_readable(&format!("<p{quoted}>A</p>")),
        Err(CryptoError::Html)
    );
    let spaced = (0..65)
        .map(|i| format!(" a{i} \t= '>'"))
        .collect::<String>();
    assert_eq!(
        html_to_readable(&format!("<p{spaced}>A</p>")),
        Err(CryptoError::Html)
    );
    assert_eq!(
        html_to_readable(&format!("<p a='{}'>A</p>", "x".repeat(4096))),
        Err(CryptoError::Html)
    );
    assert_eq!(
        html_to_readable(&format!("<p a={}>A</p>", "x".repeat(4096))),
        Err(CryptoError::Html)
    );
    assert_eq!(
        html_to_readable(&format!("<p a='{}'>A</p>", "x".repeat(4088))).unwrap(),
        "A"
    );
    assert_eq!(
        html_to_readable(&format!("<p a='{}'>A</p>", "x".repeat(4089))),
        Err(CryptoError::Html)
    );
    let accepted = (0..64).map(|i| format!(" a{i}='><'")).collect::<String>();
    assert_eq!(
        html_to_readable(&format!("<p{accepted}>A</p>")).unwrap(),
        "A"
    );
}

#[test]
fn html_adversarial_inputs_finish_within_a_bounded_child_process() {
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    const CHILD: &str = "HG_SYNTHETIC_HTML_BUDGET_CHILD";
    if std::env::var_os(CHILD).is_some() {
        // Near-4MiB tag of unique attributes: the original upstream scan can
        // perform billions of comparisons. Rejection must happen before feed.
        let mut html = String::from("<p");
        for i in 0..250_000 {
            html.push_str(&format!(" a{i}=x"));
        }
        html.push_str(">A</p>");
        assert!(html.len() < MAX_PLAINTEXT_BYTES);
        assert!(matches!(html_to_readable(&html), Err(CryptoError::Html)));
        let attributes = (0..250_000).map(|i| format!(" a{i}=x")).collect::<String>();
        for prefix in ["<!-- <x a=\" --><p b='\">'", "<!-- <x a=' --><p b=\"'>\""] {
            let html = format!("{prefix}{attributes}>A</p>");
            assert!(html.len() < MAX_PLAINTEXT_BYTES);
            assert!(matches!(html_to_readable(&html), Err(CryptoError::Html)));
        }
        assert!(matches!(
            html_to_readable(&format!("<!-- {} --> <p>A</p>", "<x".repeat(1000))),
            Err(CryptoError::Html)
        ));
        for tag in ["<p ", "<p/", "<p a=''", "<p a=x ", "</p "] {
            let html = format!("{tag}{}>A</p>", "x ".repeat(10_000));
            assert!(matches!(html_to_readable(&html), Err(CryptoError::Html)));
        }
        // Repeated block closings after many intentional breaks must not scan
        // the whole accumulated newline suffix on each closing.
        let html = format!("A{}{}B", "<br>".repeat(100_000), "</p>".repeat(100_000));
        let text = html_to_readable(&html).unwrap();
        assert_eq!(text.len(), 100_002);
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "html_adversarial_inputs_finish_within_a_bounded_child_process",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "synthetic adversarial child failed");
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("synthetic adversarial child exceeded deadline");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn html_preserves_explicit_breaks_and_coalesces_only_block_spacing() {
    for (html, expected) in [
        ("<p>A<br><br>B</p>", "A\n\nB"),
        ("<p>A<br> <br/><br />B</p><p>C</p>", "A\n\n\nB\n\nC"),
        ("<div><p>A</p></div><div><p>B</p></div>", "A\n\nB"),
        ("<p>A<br><br><br></p><p>B</p>", "A\n\n\nB"),
    ] {
        assert_eq!(html_to_readable(html).unwrap(), expected);
    }
}

#[test]
fn html_self_closing_foreign_roots_do_not_suppress_following_text() {
    for foreign in ["svg", "math", "SVG", "Math"] {
        assert_eq!(
            html_to_readable(&format!("<p>A</p><{foreign}/><p>B</p>")).unwrap(),
            "A\n\nB"
        );
    }
    for html in [
        "<p>A</p><svg><path/><g/></svg><p>B</p>",
        "<p>A</p><math><mi/></math><p>B</p>",
        "<p>A</p><svg><script/><style/></svg><p>B</p>",
    ] {
        assert_eq!(html_to_readable(html).unwrap(), "A\n\nB");
    }
    // HTML non-void slash is ignored, including active/hidden elements.
    assert_eq!(
        html_to_readable("<p>A</p><script/>hidden<p>B</p>").unwrap(),
        "A"
    );
    assert_eq!(
        html_to_readable("<p>A</p><template/>hidden<p>B</p>").unwrap(),
        "A"
    );
    assert_eq!(html_to_readable("<div/>A<p>B</p>").unwrap(), "A\n\nB");
}

#[test]
fn diagnostics_do_not_expose_keys_or_input() {
    assert!(!format!("{:?}", key()).contains("373737"));
    for error in [
        CryptoError::Base64,
        CryptoError::Ciphertext,
        CryptoError::Padding,
        CryptoError::Gzip,
        CryptoError::Utf8,
        CryptoError::Key,
        CryptoError::TooLarge,
        CryptoError::Html,
    ] {
        assert!(std::error::Error::source(&error).is_none());
        assert!(!format!("{error} {error:?}").contains("secret"));
    }
}

#[test]
fn unwrap_rejects_bad_encoding_blocks_and_nonpositive_versions() {
    for (value, expected) in [
        ("!synthetic!".into(), CryptoError::Base64),
        (STANDARD.encode([0; 16]), CryptoError::Ciphertext),
        (STANDARD.encode([0; 33]), CryptoError::Ciphertext),
    ] {
        let mut registration = registered(&KEY);
        registration.legacy_key = value;
        assert!(
            matches!(unwrap_legacy_key(&registration, &WrappingKey::new(WRAPPER)), Err(e) if e == expected)
        );
    }
    for version in [0, -1] {
        let mut registration = registered(&KEY);
        registration.key_version = version;
        assert!(matches!(
            unwrap_legacy_key(&registration, &WrappingKey::new(WRAPPER)),
            Err(CryptoError::Key)
        ));
    }
}

#[test]
fn supports_raw_aes192_and_aes256_without_hex_string_confusion() {
    macro_rules! check {
        ($aes:ty, $size:expr) => {{
            let raw = [0xab; $size];
            let hex = "AB".repeat($size);
            let parsed = ChapterKey::from_hex(&hex).unwrap();
            let unwrapped =
                unwrap_legacy_key(&registered(&raw), &WrappingKey::new(WRAPPER)).unwrap();
            let iv = [0x12; 16];
            let body = cbc::Encryptor::<$aes>::new_from_slices(&raw, &iv)
                .unwrap()
                .encrypt_padded_vec_mut::<Pkcs7>(b"<p>long key</p>");
            let encoded = STANDARD.encode([iv.as_slice(), &body].concat());
            for key in [parsed, unwrapped] {
                assert_eq!(
                    decrypt_chapter(&encoded, &key, false).unwrap(),
                    "<p>long key</p>"
                );
            }
        }};
    }
    check!(aes::Aes192, 24);
    check!(aes::Aes256, 32);
}

/// Explicit opt-in; fixture contains private encrypted responses, external
/// wrapping-key hex, and independently computed paragraph hashes (no prose).
#[test]
#[ignore = "requires HG_PRIVATE_CRYPTO_FIXTURE outside every git checkout"]
fn private_m0_paragraph_hashes_match() {
    use sha2::{Digest, Sha256};
    use std::{fs::File, io::Read, path::PathBuf};
    let path = PathBuf::from(
        std::env::var_os("HG_PRIVATE_CRYPTO_FIXTURE").expect("private fixture opt-in required"),
    );
    assert!(path.is_absolute(), "private fixture must be absolute");
    let path = path.canonicalize().expect("private fixture unavailable");
    assert!(
        !path.ancestors().any(|p| p.join(".git").exists()),
        "private fixture must be outside git"
    );
    let mut bytes = Vec::new();
    File::open(path)
        .expect("private fixture unavailable")
        .take(9 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .expect("private fixture read failed");
    assert!(
        bytes.len() <= 9 * 1024 * 1024,
        "private fixture exceeds limit"
    );
    #[derive(serde::Deserialize)]
    struct Fixture {
        registered: RegisteredKey,
        wrapper_hex: String,
        chapter_response: String,
        paragraph_sha256: Vec<String>,
    }
    let fixture: Fixture =
        serde_json::from_slice(&bytes).unwrap_or_else(|_| panic!("private fixture shape invalid"));
    let wrapper = fixture.wrapper_hex.as_bytes();
    assert!(
        wrapper.len() == 32 && wrapper.iter().all(u8::is_ascii_hexdigit),
        "private wrapper shape invalid"
    );
    let mut wrapping = [0; 16];
    for (out, pair) in wrapping.iter_mut().zip(wrapper.as_chunks::<2>().0) {
        *out = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    }
    let key = unwrap_legacy_key(&fixture.registered, &WrappingKey::new(wrapping))
        .expect("private key unwrap failed");
    let chapter = hongguo_reader_demo::api::parse_chapter(&fixture.chapter_response)
        .expect("private metadata invalid");
    assert!(
        chapter.key_version == fixture.registered.key_version,
        "private key version mismatch"
    );
    let html = decrypt_chapter(&chapter.content, &key, chapter.compressed)
        .expect("private decrypt failed");
    let text = html_to_readable(&html).expect("private readable conversion failed");
    let hashes: Vec<String> = text
        .split("\n\n")
        .map(|p| {
            Sha256::digest(p.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        })
        .collect();
    assert!(
        hashes.len() == 123 && fixture.paragraph_sha256.len() == 123,
        "private paragraph count mismatch"
    );
    assert!(
        hashes == fixture.paragraph_sha256,
        "private paragraph hashes mismatch"
    );
}

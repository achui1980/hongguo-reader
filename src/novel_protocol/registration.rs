//! Guest registration encoding from the pinned openhongguo protocol.
//! See third_party/openhongguo/PROVENANCE.md for attribution and revision.

use std::io::Write;

use cbc::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha512};

use super::{ProtocolError, RegisteredIdentity, RegistrationIdentity};

// Public protocol constants reconstructed by the pinned upstream SDK, not
// credentials or device-specific key material.
const TT_CONSTANT: &str = "4dd4c2e6b83162090e52b3c7a6733ba41cb2462b829ab58a196b39db57177524f49baf7f08e8d68d26a72e37c1a95a2f1f05a51892aef2949732b62a38aadd58";
const TT_PREFIX: &str = "3176c9b6d71579d7e82179c9e7cbde787b54d541bad3b15f2e8fed92293fa25a";
const MAX_PAYLOAD: usize = 8 * 1024 * 1024;

pub fn bootstrap_plaintext(
    profile: &RegistrationIdentity,
    now_ms: i64,
) -> Result<Vec<u8>, ProtocolError> {
    validate(profile, now_ms)?;
    let device = &profile.device;
    let oaid = json!({
        "req_id": profile.oaid, "hw_id_version_code": "0", "take_ms": "6",
        "is_track_limited": "false", "query_times": "1", "id": profile.oaid,
        "time": (now_ms - 200).to_string(),
    });
    let header = ordered_json(&[
        ("display_name", json!("红果免费短剧")),
        ("update_version_code", json!(73932)),
        ("manifest_version_code", json!(73932)),
        ("app_version_minor", json!("7.3.9.32")),
        ("aid", json!(8662)),
        ("channel", json!(device.channel)),
        ("package", json!("com.phoenix.read")),
        ("app_version", json!("7.3.9.32")),
        ("version_code", json!(73932)),
        ("os", json!("Android")),
        ("os_version", json!(device.os_version)),
        ("os_api", json!(device.os_api)),
        ("device_model", json!(device.model)),
        ("device_brand", json!(device.brand)),
        ("device_manufacturer", json!(device.brand)),
        ("cpu_abi", json!("arm64-v8a")),
        ("language", json!("zh")),
        ("timezone", json!(8)),
        ("access", json!("wifi")),
        ("region", json!("CN")),
        ("tz_name", json!("Asia/Shanghai")),
        ("tz_offset", json!(28800)),
        ("cdid", json!(profile.cdid)),
        ("openudid", json!(profile.openudid)),
        ("clientudid", json!(profile.clientudid)),
        ("ipv6_list", json!([])),
        ("sim_serial_number", json!([])),
        ("oaid", oaid),
        ("oaid_may_support", json!(true)),
        ("req_id", json!(profile.req_id)),
        ("device_platform", json!("android")),
        ("guest_mode", json!(0)),
        ("is_system_app", json!(0)),
        ("sdk_flavor", json!("china")),
        ("device_id", json!("0")),
        ("install_id", json!("0")),
    ])?;
    Ok(
        format!("{{\"magic_tag\":\"ss_app_log\",\"header\":{header},\"_gen_time\":{now_ms}}}")
            .into_bytes(),
    )
}

pub fn tt_encrypt(input: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    if input.len() > MAX_PAYLOAD {
        return Err(ProtocolError::TooLarge);
    }
    let prefix = decode_constant(TT_PREFIX);
    let mut derivation = Sha512::digest(&prefix).to_vec();
    derivation.extend_from_slice(&decode_constant(TT_CONSTANT));
    let key_iv = Sha512::digest(&derivation);
    let mut plain = Sha512::digest(input).to_vec();
    plain.extend_from_slice(input);
    let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key_iv[..16], &key_iv[16..32])
        .map_err(|_| ProtocolError::InvalidInput)?;
    let encrypted = cipher.encrypt_padded_vec_mut::<Pkcs7>(&plain);
    let mut output = Vec::with_capacity(38 + encrypted.len());
    output.extend_from_slice(&[0x74, 0x63, 0x05, 0x10, 0, 0]);
    output.extend_from_slice(&prefix);
    output.extend_from_slice(&encrypted);
    Ok(output)
}

pub fn register_body(
    profile: &RegistrationIdentity,
    now_ms: i64,
) -> Result<Vec<u8>, ProtocolError> {
    let plain = bootstrap_plaintext(profile, now_ms)?;
    let mut gzip = flate2::GzBuilder::new()
        .mtime(u32::try_from(now_ms / 1000).map_err(|_| ProtocolError::InvalidInput)?)
        .operating_system(255)
        .write(Vec::new(), flate2::Compression::default());
    gzip.write_all(&plain)
        .map_err(|_| ProtocolError::InvalidInput)?;
    tt_encrypt(&gzip.finish().map_err(|_| ProtocolError::InvalidInput)?)
}

pub fn parse_registration(raw: &[u8]) -> Result<RegisteredIdentity, ProtocolError> {
    if raw.len() > MAX_PAYLOAD {
        return Err(ProtocolError::TooLarge);
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Text(String),
        Numeric(u64),
    }
    impl Id {
        fn checked(self) -> Result<String, ProtocolError> {
            let text = match self {
                Self::Text(text) => text,
                Self::Numeric(number) => number.to_string(),
            };
            if text.is_empty()
                || !text.bytes().all(|byte| byte.is_ascii_digit())
                || !text.parse::<u64>().is_ok_and(|number| number > 0)
            {
                return Err(ProtocolError::InvalidResponse);
            }
            Ok(text)
        }
    }
    #[derive(Deserialize)]
    struct Response {
        device_id_str: Id,
        install_id_str: Id,
    }
    let response: Response =
        serde_json::from_slice(raw).map_err(|_| ProtocolError::InvalidResponse)?;
    Ok(RegisteredIdentity {
        device_id: response.device_id_str.checked()?,
        install_id: response.install_id_str.checked()?,
    })
}

fn validate(profile: &RegistrationIdentity, now_ms: i64) -> Result<(), ProtocolError> {
    let device = &profile.device;
    if now_ms < 200 || now_ms / 1000 > i64::from(u32::MAX) || device.os_api == 0 || device.dpi == 0
    {
        return Err(ProtocolError::InvalidInput);
    }
    for text in [
        &device.model,
        &device.brand,
        &device.channel,
        &device.os_version,
        &device.build,
        &device.resolution,
        &profile.cdid,
        &profile.openudid,
        &profile.clientudid,
        &profile.oaid,
        &profile.req_id,
    ] {
        if text.is_empty()
            || text.len() > 64
            || text.chars().any(|ch| ch.is_control() || ";()".contains(ch))
        {
            return Err(ProtocolError::InvalidInput);
        }
    }
    if !device
        .resolution
        .split_once('*')
        .is_some_and(|(height, width)| {
            [height, width].iter().all(|part| {
                !part.is_empty()
                    && part.bytes().all(|byte| byte.is_ascii_digit())
                    && part.parse::<u32>().is_ok_and(|number| number > 0)
            })
        })
    {
        return Err(ProtocolError::InvalidInput);
    }
    Ok(())
}

fn ordered_json(fields: &[(&str, Value)]) -> Result<String, ProtocolError> {
    let mut output = String::from("{");
    for (index, (name, value)) in fields.iter().enumerate() {
        if index != 0 {
            output.push(',');
        }
        output.push_str(&serde_json::to_string(name).map_err(|_| ProtocolError::InvalidInput)?);
        output.push(':');
        output.push_str(&serde_json::to_string(value).map_err(|_| ProtocolError::InvalidInput)?);
    }
    output.push('}');
    // Go encoding/json escapes HTML characters and Unicode line separators.
    Ok(output
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029"))
}

fn decode_constant(value: &str) -> Vec<u8> {
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let text = std::str::from_utf8(pair).expect("protocol constant is ASCII");
            u8::from_str_radix(text, 16).expect("protocol constant is hexadecimal")
        })
        .collect()
}

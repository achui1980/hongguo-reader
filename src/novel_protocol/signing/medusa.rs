use super::{
    f13::f13,
    gorgon::gorgon,
    helios::helios,
    medusa_cipher,
    primitives::{hex, md5, sm3},
    proto::{proto_bytes, proto_float, proto_sint, varint},
};
use crate::novel_protocol::ProtocolError;
use crate::novel_protocol::query::encode_query;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
pub struct Entropy {
    pub now_secs: i64,
    pub message_random: u32,
    pub key_random: u32,
    pub packed_random: u32,
    pub gorgon_random: u32,
    pub helios_random: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SigningEnvironment {
    pub launch_ms: i64,
    pub pid: i64,
    pub ppid: i64,
    pub request_counter: u64,
}
pub struct SignedRequest {
    pub query: String,
    pub headers: BTreeMap<String, String>,
}
pub fn sign_request(
    pairs: &[(String, String)],
    now_ms: i64,
    device_id: &str,
    body: Option<&[u8]>,
    entropy: &Entropy,
    env: &SigningEnvironment,
) -> Result<SignedRequest, ProtocolError> {
    if body.is_some_and(|b| b.len() > 8 * 1024 * 1024)
        || pairs.len() > 256
        || pairs.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() > 1024 * 1024
    {
        return Err(ProtocolError::TooLarge);
    }
    if now_ms < 0
        || now_ms / 1000 > i64::from(u32::MAX)
        || env.launch_ms < 0
        || env.launch_ms > i64::MAX - 540
        || env.pid <= 0
        || env.ppid <= 0
        || env.request_counter > i64::MAX as u64
        || device_id.is_empty()
        || !device_id.bytes().all(|b| b.is_ascii_digit())
        || device_id.parse::<u64>().ok().filter(|n| *n > 0).is_none()
    {
        return Err(ProtocolError::InvalidInput);
    }
    let bmd5 = body.map(md5).unwrap_or([0; 16]);
    for offset in 0..256 {
        let ticket = now_ms + offset;
        if ticket / 1000 > i64::from(u32::MAX) {
            break;
        }
        let ts = (ticket / 1000) as u32;
        let mut final_pairs = pairs.to_vec();
        final_pairs.push(("ts".into(), ts.to_string()));
        final_pairs.push(("_rticket".into(), ticket.to_string()));
        let query = encode_query(&final_pairs);
        let qsm3 = sm3(query.as_bytes());
        let digest = match f13(&qsm3, &bmd5, ts) {
            Ok(d) => d,
            Err(ProtocolError::UnsupportedSignatureVariant) => continue,
            Err(e) => return Err(e),
        };
        let device = Device::from_pairs(pairs, device_id);
        let flags = if device.is_some() {
            [4, 5, 0, 0, 0, 0, 0, 0]
        } else {
            [8, 0, 0, 0, 0, 0, 0, 0]
        };
        let message = message(
            &qsm3,
            &digest,
            ts,
            device_id,
            env,
            entropy,
            device.as_ref(),
            &flags,
        );
        let signature = seal(&message, &qsm3, &digest, ts, entropy, &flags);
        let mut headers = BTreeMap::from([
            (
                "Accept".into(),
                "application/json; charset=utf-8,application/x-protobuf".into(),
            ),
            ("x-xs-from-web".into(), "0".into()),
            ("x-ss-req-ticket".into(), ticket.to_string()),
            ("x-tt-request-tag".into(), "t=0;n=0".into()),
            ("sdk-version".into(), "2".into()),
            ("passport-sdk-version".into(), "50561".into()),
            ("x-vc-bdturing-sdk-version".into(), "3.7.2.cn".into()),
            ("x-khronos".into(), ts.to_string()),
            ("x-ladon".into(), STANDARD.encode(ts.to_be_bytes())),
            ("x-argus".into(), STANDARD.encode(ts.to_le_bytes())),
            (
                "x-gorgon".into(),
                gorgon(
                    &query,
                    body,
                    ts,
                    entropy.gorgon_random,
                    [flags[0], flags[1]],
                ),
            ),
            ("x-helios".into(), helios(ts, entropy.helios_random)),
            ("x-medusa".into(), signature),
            ("x-tt-dt".into(), String::new()),
        ]);
        if body.is_some() {
            headers.insert(
                "Content-Type".into(),
                "application/json; charset=UTF-8".into(),
            );
            headers.insert("x-ss-stub".into(), hex(&bmd5).to_ascii_uppercase());
        }
        return Ok(SignedRequest { query, headers });
    }
    Err(ProtocolError::UnsupportedSignatureVariant)
}

const MAGIC: [u8; 16] = [
    0x2d, 0x4b, 0x4f, 0xca, 0x49, 0x75, 0x0d, 0x43, 0x3f, 0xb5, 0xae, 0x2c, 0x22, 0x6d, 0xcc, 0x56,
];
const SIGN_KEY: [u8; 32] = [
    0xb2, 0x3c, 0x2a, 0x47, 0x0a, 0x20, 0xd1, 0x05, 0xdc, 0x3f, 0x8c, 0x44, 0x38, 0xf8, 0x27, 0x2e,
    0xd4, 0x6d, 0x6c, 0x89, 0xff, 0xdc, 0xde, 0xdd, 0x51, 0x08, 0x69, 0x8d, 0x26, 0xe9, 0x48, 0x9d,
];
const NOT_SET: &str = "!notset!";
const LP: &str = "2|520830913092|521433182354|2078052786776|1081701896";
const FL: &str = "0|0|2523408538|2586339478|997724116|0|0|0|0|606600138";
struct Device {
    version: String,
    model: String,
    brand: String,
    os: String,
    installed: i64,
    storage: f32,
    free_storage: f32,
    memory: f32,
    free_memory: f32,
}
impl Device {
    fn from_pairs(pairs: &[(String, String)], id: &str) -> Option<Self> {
        let value = |key: &str| {
            pairs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let model = value("device_type");
        if model.is_empty() {
            return None;
        }
        let h = Sha256::digest(format!("medusa-device\0{id}").as_bytes());
        let pick = |i: usize, n: u32| {
            u32::from_le_bytes(h[i * 4..i * 4 + 4].try_into().expect("digest word")) % n
        };
        let storage = [106.83f32, 108.57, 229.36, 233.91, 487.62][pick(0, 5) as usize]
            + pick(1, 400) as f32 / 1000.0;
        let memory =
            [5.37f32, 7.42, 11.18, 15.07][pick(2, 4) as usize] + pick(3, 90) as f32 / 1000.0;
        Some(Self {
            version: value("version_name"),
            model,
            brand: value("device_brand"),
            os: value("os_version"),
            installed: 1795440816000 - 86400000 - i64::from(pick(4, 1728000000)),
            storage,
            free_storage: storage * (0.25 + pick(5, 500) as f32 / 1000.0),
            memory,
            free_memory: 0.35 + pick(6, 900) as f32 / 1000.0,
        })
    }
}
fn string(tag: u32, value: &str) -> Vec<u8> {
    proto_bytes(tag, value.as_bytes())
}
fn empty(tag: u32) -> Vec<u8> {
    let mut v = varint((u64::from(tag) << 3) | 2);
    v.push(0);
    v
}
fn join(parts: impl IntoIterator<Item = Vec<u8>>) -> Vec<u8> {
    parts.into_iter().flatten().collect()
}
fn device_block(
    id: &str,
    env: &SigningEnvironment,
    ts: u32,
    rnd: &Entropy,
    device: Option<&Device>,
) -> Vec<u8> {
    let mut out = join([proto_sint(1, 1), string(3, "8662"), string(4, id)]);
    if let Some(d) = device {
        let s = |tag, v: &str| string(tag, if v.is_empty() { NOT_SET } else { v });
        out.extend(join([
            string(5, NOT_SET),
            string(6, "!noperm!"),
            proto_sint(7, -888888),
            proto_sint(8, -888888),
            proto_sint(9, 2),
            proto_sint(10, -888888),
            string(11, NOT_SET),
            string(12, "Asia/Shanghai,8"),
            string(13, "zh_CN"),
            proto_sint(14, 8),
            proto_float(16, d.storage),
            proto_float(17, d.free_storage),
            proto_float(18, d.memory),
            proto_float(19, d.free_memory),
            proto_float(20, d.storage * 2.0),
            proto_float(21, d.free_storage * 2.0),
            s(22, &d.os),
            proto_sint(23, 60),
            proto_sint(24, 10),
            proto_sint(25, d.installed),
            proto_sint(26, env.launch_ms + 540),
            proto_sint(27, d.installed),
            proto_sint(
                28,
                i64::from(ts) * 1000 + i64::from((rnd.message_random & 0x7fffffff) % 1000),
            ),
            proto_sint(29, 1),
            s(30, &d.model),
            s(31, &d.brand),
            string(32, NOT_SET),
            string(33, NOT_SET),
            string(34, NOT_SET),
            s(35, &d.brand),
            string(36, NOT_SET),
            proto_sint(38, 3),
            proto_sint(40, env.launch_ms),
        ]));
    } else {
        for tag in 5..=40 {
            out.extend(match tag {
                5 | 6 | 11..=13 | 15 | 22 | 30..=37 => string(tag, NOT_SET),
                7..=10 | 14 | 23..=25 | 27 | 29 | 38 => proto_sint(tag, -999999),
                16..=21 => proto_float(tag, -999999.0),
                26 | 28 | 40 => proto_sint(tag, env.launch_ms),
                _ => Vec::new(),
            });
        }
    }
    out
}
fn message(
    qsm3: &[u8; 32],
    digest: &[u8; 20],
    ts: u32,
    id: &str,
    env: &SigningEnvironment,
    rnd: &Entropy,
    device: Option<&Device>,
    flags: &[u8; 8],
) -> Vec<u8> {
    let counters = join([
        proto_sint(
            1,
            if device.is_some() {
                env.request_counter as i64
            } else {
                694367
            },
        ),
        proto_sint(2, if device.is_some() { 5 } else { 694367 }),
        proto_sint(3, 694367),
        proto_sint(5, 694367),
    ]);
    let mut environment = Vec::new();
    if device.is_some() {
        environment.extend(proto_sint(1, (i64::from(ts) - env.launch_ms / 1000).max(1)));
    }
    environment.extend(join([
        string(6, "v04.10.03.04-bugfix"),
        proto_sint(7, env.pid),
        string(8, "xiaomi_8662_64"),
        proto_bytes(12, &device_block(id, env, ts, rnd, device)),
        empty(13),
        string(
            14,
            device
                .map(|d| d.version.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(NOT_SET),
        ),
        proto_sint(15, env.ppid),
        proto_sint(18, i64::from(ts) + 766353820),
        proto_sint(19, i64::from(ts) + 16),
        proto_sint(20, i64::from(ts) - 1072050540),
    ]));
    let json = format!(
        "{{\"cmr\":16777216,\"cmr2\":16777216,\"un_h\":2398682137,\"vpn\":0,\"sts\":27,\"kd\":0,\"fkd\":1963693275,\"pd\":1442983616,\"lp\":\"{LP}\",\"fl\":\"{FL}\",\"dyn\":\"\",\"do\":0,\"tk\":true}}"
    );
    join([
        proto_bytes(1, &MAGIC),
        proto_sint(2, 5),
        proto_sint(3, i64::from(rnd.message_random & 0x7fffffff)),
        string(4, "8662"),
        string(5, id),
        string(6, "646637794"),
        device.map(|d| string(7, &d.version)).unwrap_or_default(),
        string(8, "v04.10.03-ml-android"),
        proto_sint(9, 0x040a0300),
        proto_bytes(10, flags),
        proto_sint(12, i64::from(ts)),
        proto_bytes(13, digest),
        proto_bytes(14, &qsm3[..6]),
        proto_bytes(15, &counters),
        proto_sint(17, i64::from(ts)),
        string(20, "none"),
        proto_sint(21, 369),
        proto_bytes(23, &environment),
        string(24, &json),
    ])
}
fn xmxor(data: &[u8], key: &[u8; 32]) -> Vec<u8> {
    let n = data.len();
    let mut out = vec![0u8; n];
    for (i, &d) in data.iter().enumerate() {
        let at = (i * 4) & 28;
        let d0 = key[at];
        let d1 = key[at + 1];
        let d2 = (!(d.rotate_left(4).wrapping_add(d0)) ^ d1)
            .rotate_left(3)
            .wrapping_add(d1)
            ^ d0;
        out[n - i - 1] = !d2;
    }
    let last = out[n - 1] ^ out[n - 2];
    let first = out[0];
    out[0] = (!last).wrapping_add(first);
    out[1] = (out[0] ^ out[n - 1] ^ 254).wrapping_add(out[1]);
    out[2] = out[2].wrapping_add(last.wrapping_sub(first) ^ (out[1].rotate_left(3) ^ 2));
    for i in 0..n - 4 {
        let temp = out[i + 2].rotate_left(3) ^ out[i + 1] ^ ((i + 3) as u8);
        out[i + 3] = (!temp).wrapping_add(out[i + 3]);
    }
    out[n - 1] ^= out[n - 2];
    let sum = out[1..].iter().fold(0u8, |s, &b| s.wrapping_add(b));
    out[0] = (out[0] ^ out[1]).wrapping_add(sum);
    out
}
fn seal(
    message: &[u8],
    qsm3: &[u8; 32],
    digest: &[u8; 20],
    ts: u32,
    rnd: &Entropy,
    flags: &[u8; 8],
) -> String {
    let random = rnd.key_random & 0x7fffffff;
    let mut material = SIGN_KEY.to_vec();
    material.extend(random.to_le_bytes());
    material.extend(SIGN_KEY);
    let hash = sm3(&material);
    let d1 = (random >> 16) & 255;
    let seed = (!(((d1 << 11) | (random >> 24)) ^ (d1 >> 5) ^ d1)).to_le_bytes();
    let mut transformed = flags.to_vec();
    transformed.extend(xmxor(message, &hash));
    transformed.reverse();
    for (i, b) in transformed.iter_mut().enumerate() {
        *b ^= seed[(!i) & 3];
    }
    let check = 0x18000001u32 | (u32::from(qsm3[0] & 63) << 14) | (u32::from(digest[0] & 63) << 8);
    let mut packed = vec![0xca];
    packed.extend((rnd.packed_random & 0x7fffffff).to_le_bytes());
    packed.extend(check.to_le_bytes());
    packed.extend(transformed);
    packed.extend([(random >> 16) as u8, (random >> 24) as u8]);
    let encrypted =
        medusa_cipher::encrypt(&packed, &md5(&SIGN_KEY[..16]), &md5(&SIGN_KEY[16..]), ts);
    let mut prefix = 5u32.to_le_bytes().to_vec();
    prefix.extend(MAGIC);
    for (i, b) in prefix.iter_mut().enumerate() {
        *b ^= (ts >> (8 * (i & 3))) as u8;
    }
    prefix.extend([random as u8, (random >> 8) as u8, 0, 1]);
    prefix.extend(encrypted);
    STANDARD.encode(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intermediate_message_matches_go_fixed_environment() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/novel_protocol/signing-requests.json"
        ))
        .unwrap();
        let decode = |h: &str| {
            h.as_bytes()
                .chunks_exact(2)
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
                .collect::<Vec<u8>>()
        };
        for case in fixtures.as_array().unwrap() {
            let pairs: Vec<(String, String)> =
                serde_json::from_value(case["pairs"].clone()).unwrap();
            let env: SigningEnvironment =
                serde_json::from_value(case["environment"].clone()).unwrap();
            let entropy: Entropy = serde_json::from_value(case["entropy"].clone()).unwrap();
            let body = decode(case["body_hex"].as_str().unwrap());
            let body = case["has_body"]
                .as_bool()
                .unwrap()
                .then_some(body.as_slice());
            let id = case["device_id"].as_str().unwrap();
            let ts = case["headers"]["x-khronos"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            let qsm3 = sm3(case["query"].as_str().unwrap().as_bytes());
            let digest = f13(&qsm3, &body.map(md5).unwrap_or([0; 16]), ts).unwrap();
            let device = Device::from_pairs(&pairs, id);
            let flags = if device.is_some() {
                [4, 5, 0, 0, 0, 0, 0, 0]
            } else {
                [8, 0, 0, 0, 0, 0, 0, 0]
            };
            assert_eq!(
                message(
                    &qsm3,
                    &digest,
                    ts,
                    id,
                    &env,
                    &entropy,
                    device.as_ref(),
                    &flags
                ),
                decode(case["message_hex"].as_str().unwrap())
            );
        }
    }
}

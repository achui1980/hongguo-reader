//! Small opt-in desktop probe using pure-Rust novel_protocol signing.
//! Run: cargo run --locked --example probe_short_video -- REQUEST_BODY.json [--gzip]
use base64::{Engine, engine::general_purpose::STANDARD};
use hongguo_reader_demo::{
    library::data_root,
    novel_protocol::{
        client::NovelClient,
        profile::ProfileStore,
        signing::{Entropy, SigningEnvironment, sign_request},
        transport::API_HOST,
    },
};
use md5::{Digest, Md5};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn media_url(data: &Value) -> Option<String> {
    for key in ["main_url", "mainUrl", "backup_url", "backupUrl"] {
        if let Some(value) = data.get(key).and_then(Value::as_str) {
            if value.starts_with("https://") {
                return Some(value.to_owned());
            }
        }
    }
    for key in ["video_model", "videoModel"] {
        if let Some(text) = data.get(key).and_then(Value::as_str) {
            if let Ok(model) = serde_json::from_str::<Value>(text) {
                for info in model
                    .get("video_list")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flat_map(|v| v.values())
                {
                    for key in ["main_url", "backup_url"] {
                        if let Some(value) = info.get(key).and_then(Value::as_str) {
                            if value.starts_with("https://") {
                                return Some(value.to_owned());
                            }
                            if let Ok(bytes) = STANDARD.decode(value) {
                                if let Ok(url) = String::from_utf8(bytes) {
                                    if url.starts_with("https://") {
                                        return Some(url);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn gzip_body(body: &Value) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&serde_json::to_vec(body)?)?;
    Ok(encoder.finish()?)
}

fn device_pairs(
    device_id: &str,
    install_id: &str,
    profile: &hongguo_reader_demo::novel_protocol::profile::Profile,
) -> Vec<(String, String)> {
    let reg = &profile.registration;
    let d = &reg.device;
    vec![
        ("iid".into(), install_id.into()),
        ("device_id".into(), device_id.into()),
        ("ac".into(), "wifi".into()),
        ("channel".into(), d.channel.clone()),
        ("aid".into(), "1967".into()),
        ("app_name".into(), "novelapp".into()),
        ("cdid".into(), reg.cdid.clone()),
        ("version_code".into(), "68132".into()),
        ("version_name".into(), "6.8.1.32".into()),
        ("device_platform".into(), "android".into()),
        ("os".into(), "android".into()),
        ("ssmix".into(), "a".into()),
        ("device_type".into(), d.model.clone()),
        ("device_brand".into(), d.brand.clone()),
        ("language".into(), "zh".into()),
        ("os_api".into(), d.os_api.to_string()),
        ("os_version".into(), d.os_version.clone()),
        ("manifest_version_code".into(), "68132".into()),
        ("resolution".into(), d.resolution.clone()),
        ("dpi".into(), d.dpi.to_string()),
        ("update_version_code".into(), "68132".into()),
        ("host_abi".into(), "arm64-v8a".into()),
        (
            "dragon_device_type".into(),
            if d.pad { "pad" } else { "phone" }.into(),
        ),
        ("pv_player".into(), "68132".into()),
        ("compliance_status".into(), "0".into()),
        ("need_personal_recommend".into(), "0".into()),
        ("player_so_load".into(), "1".into()),
        (
            "is_android_pad_screen".into(),
            if d.pad { "1" } else { "0" }.into(),
        ),
        ("openudid".into(), reg.openudid.clone()),
    ]
}

fn random_entropy(now_secs: i64) -> Entropy {
    let mut raw = [0u8; 20];
    getrandom::fill(&mut raw).expect("OS entropy unavailable");
    let word = |i: usize| u32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().unwrap());
    Entropy {
        now_secs,
        message_random: word(0),
        key_random: word(1),
        packed_random: word(2),
        gorgon_random: word(3),
        helios_random: word(4),
    }
}

fn post_video_model(
    pairs: &[(String, String)],
    device_id: &str,
    user_agent: &str,
    cookie_header: Option<String>,
    body: &Value,
    gzip: bool,
    ca: Option<Vec<u8>>,
) -> Result<Value, Box<dyn std::error::Error>> {
    let payload = if gzip {
        gzip_body(body)?
    } else {
        serde_json::to_vec(body)?
    };
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let env = SigningEnvironment {
        launch_ms: now_ms.saturating_sub(1_000),
        pid: std::process::id().max(1) as i64,
        ppid: 1,
        request_counter: 1,
    };
    let signed = sign_request(
        pairs,
        now_ms,
        device_id,
        Some(&payload),
        &random_entropy(now_ms / 1000),
        &env,
    )?;
    let url = url::Url::parse(&format!(
        "https://{API_HOST}/novel/player/video_model/v1/?{}",
        signed.query
    ))?;
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("host", API_HOST),
        ("user-agent", user_agent),
        (
            "accept",
            "application/json; charset=utf-8,application/x-protobuf",
        ),
        ("accept-encoding", "identity"),
        ("content-type", "application/json; charset=utf-8"),
    ] {
        headers.insert(name, HeaderValue::from_str(value)?);
    }
    if gzip {
        headers.insert("content-encoding", HeaderValue::from_static("gzip"));
    }
    if let Some(cookie) = cookie_header {
        headers.insert("cookie", HeaderValue::from_str(&cookie)?);
    }
    headers.insert(
        "content-length",
        HeaderValue::from_str(&payload.len().to_string())?,
    );
    headers.insert(
        "x-ss-stub",
        HeaderValue::from_str(&format!("{:X}", Md5::digest(&payload)))?,
    );
    for (name, value) in signed.headers {
        let name = HeaderName::from_bytes(name.as_bytes())?;
        if headers.contains_key(&name) {
            return Err("protocol signer overwrote a prepared header".into());
        }
        headers.insert(name, HeaderValue::from_str(&value)?);
    }
    let mut builder = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .http1_only()
        .no_proxy();
    if let Some(ca) = ca {
        builder = builder.add_root_certificate(reqwest::Certificate::from_pem(&ca)?);
    }
    if let Ok(proxy) = std::env::var("HG_VIDEO_PROBE_PROXY") {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    let response = builder
        .build()?
        .post(url)
        .headers(headers)
        .body(payload)
        .send()
        .map_err(|_| "video model HTTP transport failed")?;
    let status = response.status();
    let mut bytes = Vec::new();
    response.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    println!(
        "video model: HTTP {}, response {} bytes",
        status.as_u16(),
        bytes.len()
    );
    if !status.is_success() || bytes.is_empty() || bytes.len() > 1024 * 1024 {
        return Err("video model response unsuccessful, empty, or too large".into());
    }
    let envelope: Value = serde_json::from_slice(&bytes)?;
    if envelope.get("code").and_then(Value::as_i64) != Some(0) {
        return Err("video model response has no successful business code".into());
    }
    envelope
        .get("data")
        .filter(|v| v.is_object())
        .cloned()
        .ok_or_else(|| "video model response has no data object".into())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("probe failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::env::args_os()
        .nth(1)
        .ok_or("usage: probe_short_video REQUEST_BODY.json [--gzip]")?;
    let gzip = match std::env::args().nth(2).as_deref() {
        Some("--gzip") => true,
        None => false,
        _ => return Err("unsupported probe argument".into()),
    };
    let body: Value = serde_json::from_slice(&std::fs::read(input)?)?;
    if !body.is_object() || body.as_object().is_some_and(|v| v.is_empty()) {
        return Err("request must be a nonempty JSON object".into());
    }
    let root = std::env::var_os("HG_READER_DATA_DIR")
        .map(PathBuf::from)
        .or_else(data_root)
        .ok_or("missing reader data directory")?;
    let local: BTreeMap<String, PathBuf> = match std::fs::read(root.join("runtime.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(error.into()),
    };
    let ca_path = std::env::var_os("HG_CA_CERT")
        .map(PathBuf::from)
        .or_else(|| local.get("HG_CA_CERT").cloned());
    let ca = ca_path.map(std::fs::read).transpose()?;
    let name = root
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or("invalid reader data directory")?;
    let protocol_root = root.with_file_name(format!("{name}-novel-protocol"));
    let (device_id, install_id) = {
        let mut client = NovelClient::open_with_ca(&protocol_root, ca.as_deref())?;
        client.registered_identity()?
    };
    let profile = ProfileStore::open(&protocol_root)?
        .load()?
        .ok_or("missing novel protocol profile")?;
    let pairs = device_pairs(&device_id, &install_id, &profile);
    let d = &profile.registration.device;
    let user_agent = format!(
        "com.dragon.read/68132 (Linux; U; Android {}; zh_CN; {}; Build/{};tt-ok/3.12.13.4-tiktok)",
        d.os_version, d.model, d.build
    );
    let cookies: Vec<String> = [
        ("install_id", install_id.as_str()),
        ("ttreq", profile.cookies.ttreq.as_str()),
        ("store-region", profile.cookies.store_region.as_str()),
        ("store-region-src", profile.cookies.store_region_src.as_str()),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(key, value)| format!("{key}={value}"))
    .collect();
    let cookie_header = (!cookies.is_empty()).then(|| cookies.join("; "));
    println!("POST /novel/player/video_model/v1/ (novel_protocol; one request)");
    let data = post_video_model(
        &pairs,
        &device_id,
        &user_agent,
        cookie_header,
        &body,
        gzip,
        ca,
    )?;
    println!("video model response: valid JSON data");
    let media = media_url(&data).ok_or("response contains no supported playback URL")?;
    // The model supplies an expiring credential URL: never print it.
    let url = url::Url::parse(&media)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("unsupported media URL".into());
    }
    let http = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()?;
    let response = http.get(url).header("Range", "bytes=0-4095").send()?;
    let status = response.status();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let mut sample = Vec::new();
    response.take(4096).read_to_end(&mut sample)?;
    println!(
        "media: HTTP {}, content-type {}, sample {} bytes",
        status.as_u16(),
        content_type,
        sample.len()
    );
    if !status.is_success()
        || sample.is_empty()
        || !(content_type.starts_with("video/")
            || sample.windows(4).any(|w| w == b"ftyp")
            || sample.starts_with(b"#EXTM3U"))
    {
        return Err("media response is not a verified video/playlist sample".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gzip_request_preserves_numeric_enum_values() {
        let body = serde_json::json!({"video_id":"test", "content_type":1, "biz_param":{"video_platform":3}});
        let bytes = gzip_body(&body).unwrap();
        assert!(bytes.starts_with(&[0x1f, 0x8b]));
        let mut decoded = String::new();
        flate2::read::GzDecoder::new(bytes.as_slice())
            .read_to_string(&mut decoded)
            .unwrap();
        assert_eq!(serde_json::from_str::<Value>(&decoded).unwrap(), body);
    }
    #[test]
    fn extracts_playback_not_cover_urls() {
        assert_eq!(
            media_url(&serde_json::json!({"main_url":"https://media.example/video.mp4"})),
            Some("https://media.example/video.mp4".into())
        );
        assert_eq!(
            media_url(&serde_json::json!({"cover":"https://media.example/cover.jpg"})),
            None
        );
    }

    #[test]
    fn extracts_encoded_url_from_video_model() {
        let data = serde_json::json!({"video_model": "{\"video_list\":{\"video_1\":{\"main_url\":\"aHR0cHM6Ly9tZWRpYS5leGFtcGxlL3ZpZGVvLm1wNA==\"}}}"});
        assert_eq!(
            media_url(&data),
            Some("https://media.example/video.mp4".into())
        );
    }
}

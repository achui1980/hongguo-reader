//! Small opt-in desktop probe. No UI, registration, or retries.
//! Run: cargo run --locked --example probe_short_video -- REQUEST_BODY.json [--gzip]
use base64::{Engine, engine::general_purpose::STANDARD};
use hongguo_reader_demo::{
    api::{ApiClient, ApiConfig, EndpointBuilder},
    identity::IdentityStore,
    signer::{HeaderMap, Signer, SignerConfig},
};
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

// Separate opt-in transport experiment; production ApiClient deliberately
// prohibits request compression. Sign the exact compressed bytes' MD5 stub.
fn post_gzip(
    mut signer: Signer,
    url: url::Url,
    body: &Value,
    ca: Option<Vec<u8>>,
) -> Result<Value, Box<dyn std::error::Error>> {
    use md5::{Digest, Md5};
    use reqwest::header::HeaderValue;
    if url.scheme() != "https"
        || url.host_str() != Some("reading.snssdk.com")
        || url.path() != "/novel/player/video_model/v1/"
    {
        return Err("unapproved video model origin/path".into());
    }
    let payload = gzip_body(body)?;
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("host", "reading.snssdk.com"),
        ("user-agent", "com.phoenix.read/74332 (Linux; Android 14)"),
        (
            "accept",
            "application/json; charset=utf-8,application/x-protobuf",
        ),
        ("accept-encoding", "identity"),
        ("content-type", "application/json; charset=utf-8"),
        ("content-encoding", "gzip"),
    ] {
        headers.insert(name, HeaderValue::from_str(value)?);
    }
    headers.insert(
        "content-length",
        HeaderValue::from_str(&payload.len().to_string())?,
    );
    headers.insert(
        "x-ss-stub",
        HeaderValue::from_str(&format!("{:X}", Md5::digest(&payload)))?,
    );
    let signed = signer.sign(url.as_str(), &headers)?;
    if signed.keys().any(|name| headers.contains_key(name)) {
        return Err("signer overwrote a prepared header".into());
    }
    headers.extend(signed);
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
        .map_err(|_| "gzip model HTTP transport failed")?;
    let status = response.status();
    let mut bytes = Vec::new();
    response.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    println!(
        "gzip model: HTTP {}, response {} bytes",
        status.as_u16(),
        bytes.len()
    );
    if !status.is_success() || bytes.is_empty() || bytes.len() > 1024 * 1024 {
        return Err("gzip model response unsuccessful, empty, or too large".into());
    }
    let envelope: Value = serde_json::from_slice(&bytes)?;
    if envelope.get("code").and_then(Value::as_i64) != Some(0) {
        return Err("gzip model response has no successful business code".into());
    }
    envelope
        .get("data")
        .filter(|v| v.is_object())
        .cloned()
        .ok_or_else(|| "gzip model response has no data object".into())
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
        .ok_or("usage: probe_short_video REQUEST_BODY.json")?;
    let body: Value = serde_json::from_slice(&std::fs::read(input)?)?;
    if !body.is_object() || body.as_object().is_some_and(|v| v.is_empty()) {
        return Err("request must be a nonempty JSON object".into());
    }
    let root = std::env::var_os("HG_READER_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap())
                .join("Library/Application Support/hongguo-reader-demo")
        });
    let paths: BTreeMap<String, PathBuf> =
        serde_json::from_slice(&std::fs::read(root.join("runtime.json"))?)?;
    let path = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .or_else(|| paths.get(key).cloned())
    };
    let mut config = SignerConfig::default();
    config.args = vec![
        "-jar".into(),
        path("HG_SIGNER_JAR")
            .ok_or("missing signer jar")?
            .into_os_string(),
    ];
    for key in [
        "HG_SIGNER_APK",
        "HG_SIGNER_LIBRARY",
        "HG_SIGNER_S4_CONSTANT",
        "HG_SIGNER_PREFIX_CONSTANT",
        "HG_SIGNER_LICENSE",
    ] {
        if let Some(value) = path(key) {
            config.env.insert(key.into(), value.into_os_string());
        }
    }
    let store = IdentityStore::new(&root)?;
    let identity = store
        .configure_signer(&mut config)?
        .ok_or("existing identity required; this probe never registers")?;
    let signer = Signer::start(config)?;
    let mut api_config = ApiConfig::default();
    if let Some(ca) = path("HG_CA_CERT") {
        api_config.root_certificate_pem = Some(std::fs::read(ca)?);
    }
    let ticket = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
    let mut url = EndpointBuilder::new(&identity.device_id, &identity.install_id, ticket)?
        .chapter_url("1", "1", 0)?;
    url.set_path("/novel/player/video_model/v1/");
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| {
            ![
                "book_id",
                "item_id",
                "key_register_ts",
                "req_type",
                "unlock_mode",
            ]
            .contains(&k.as_ref())
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    url.set_query(None);
    url.query_pairs_mut().extend_pairs(pairs);
    println!("POST /novel/player/video_model/v1/ (desktop signer; one request)");
    let data: Value = match std::env::args().nth(2).as_deref() {
        Some("--gzip") => post_gzip(signer, url, &body, api_config.root_certificate_pem)?,
        None => ApiClient::new(signer, api_config)?.post_json(url, HeaderMap::new(), &body)?,
        _ => return Err("unsupported probe argument".into()),
    };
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

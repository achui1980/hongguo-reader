use super::{
    DeviceProfile, ProtocolError, RegistrationIdentity,
    profile::{GuestCookies, KeyBinding, Profile, ProfileStore, RegistrationKind},
    query::encode_query,
    registration::{bootstrap_plaintext, register_body},
    signing::{Entropy, SigningEnvironment, sign_request},
    transport::{
        API_HOST, HttpTransport, MAX_BYTES, PreparedRequest, REGISTER_HOST, Transport, WireResponse,
    },
};
use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http::{HeaderMap, HeaderName, HeaderValue, Method};
use md5::{Digest, Md5};
use serde::Deserialize;
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct CatalogItem {
    pub item_id: String,
    pub title: String,
}
pub struct Catalog {
    pub items: Vec<CatalogItem>,
}
pub struct EncryptedChapter {
    pub content: String,
    pub key_version: i64,
    pub compress_status: i64,
    pub crypt_status: i64,
    pub text_type: i64,
    pub raw_response: Vec<u8>,
}
#[derive(Default, Clone)]
pub struct RequestStats {
    pub device_posts: u64,
    pub key_posts: u64,
    pub gets: u64,
    pub last_status: u16,
    pub last_bytes: usize,
}
pub struct NovelClient {
    store: ProfileStore,
    transport: Box<dyn Transport>,
    env: SigningEnvironment,
    stats: RequestStats,
}
impl NovelClient {
    pub fn open(root: &Path) -> Result<Self, ProtocolError> {
        Self::with_transport(root, Box::new(HttpTransport::new()?))
    }
    /// Use the application's explicitly configured CA without modifying process environment.
    pub fn open_with_ca(root: &Path, ca: Option<&[u8]>) -> Result<Self, ProtocolError> {
        Self::with_transport(root, Box::new(HttpTransport::with_ca(ca)?))
    }
    pub(crate) fn with_transport(
        root: &Path,
        transport: Box<dyn Transport>,
    ) -> Result<Self, ProtocolError> {
        let store = ProfileStore::open(root)?;
        if store.load()?.is_none() {
            let registration = RegistrationIdentity {
                cdid: uuid::Uuid::new_v4().to_string(),
                clientudid: uuid::Uuid::new_v4().to_string(),
                openudid: uuid::Uuid::new_v4().simple().to_string()[..16].to_owned(),
                oaid: uuid::Uuid::new_v4().to_string(),
                req_id: uuid::Uuid::new_v4().to_string(),
                device: default_device(),
            };
            store.save(&Profile {
                registration,
                registered: None,
                cookies: GuestCookies::default(),
                key: None,
                pending: None,
            })?;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ProtocolError::InvalidInput)?;
        let nanos = i64::try_from(now.as_nanos()).map_err(|_| ProtocolError::InvalidInput)?;
        Ok(Self {
            store,
            transport,
            env: SigningEnvironment {
                launch_ms: now_ms()?,
                pid: 3000 + nanos % 25000,
                ppid: 500 + (nanos / 25000) % 700,
                request_counter: 0,
            },
            stats: RequestStats::default(),
        })
    }
    pub fn stats(&self) -> RequestStats {
        self.stats.clone()
    }
    pub fn key_binding(&self) -> Result<Option<KeyBinding>, ProtocolError> {
        Ok(self.profile()?.key)
    }
    pub fn registered_identity(&mut self) -> Result<(String, String), ProtocolError> {
        self.prepare_guest()?;
        let registered = self
            .profile()?
            .registered
            .ok_or(ProtocolError::IdentityMismatch)?;
        Ok((registered.device_id, registered.install_id))
    }
    pub fn get_data<T: serde::de::DeserializeOwned>(
        &mut self,
        path: &str,
        business: Vec<(String, String)>,
    ) -> Result<T, ProtocolError> {
        self.prepare_guest()?;
        let profile = self.profile()?;
        let request = self.api_request(&profile, path, business, None)?;
        let response = self.send(request)?;
        let mut value: serde_json::Value =
            serde_json::from_slice(&response.body).map_err(|_| ProtocolError::InvalidResponse)?;
        let code = value
            .get("code")
            .and_then(|v| v.as_i64())
            .ok_or(ProtocolError::InvalidResponse)?;
        if code != 0 {
            return Err(ProtocolError::Business(code));
        }
        let data = value
            .get_mut("data")
            .map(serde_json::Value::take)
            .filter(|v| !v.is_null())
            .ok_or(ProtocolError::InvalidResponse)?;
        serde_json::from_value(data).map_err(|_| ProtocolError::InvalidResponse)
    }
    fn profile(&self) -> Result<Profile, ProtocolError> {
        let profile = self.store.load()?.ok_or(ProtocolError::Storage)?;
        if profile.pending.is_some() {
            return Err(ProtocolError::PendingRegistration);
        }
        Ok(profile)
    }
    fn send(&mut self, request: PreparedRequest) -> Result<WireResponse, ProtocolError> {
        request.validate()?;
        if request.method == Method::GET {
            self.stats.gets += 1;
        } else if request
            .url
            .starts_with(&format!("https://{REGISTER_HOST}/"))
        {
            self.stats.device_posts += 1;
        } else {
            self.stats.key_posts += 1;
        }
        let response = self.transport.execute(request)?;
        self.stats.last_status = response.status;
        self.stats.last_bytes = response.body.len();
        if !(200..300).contains(&response.status) {
            return Err(ProtocolError::Http(response.status));
        }
        if response.body.len() > MAX_BYTES {
            return Err(ProtocolError::TooLarge);
        }
        if response.body.is_empty() {
            return Err(ProtocolError::EmptyResponse);
        }
        Ok(response)
    }
    pub fn prepare_guest(&mut self) -> Result<(), ProtocolError> {
        let profile = self.profile()?;
        if profile.registered.is_some() {
            return Ok(());
        }
        let body = register_body(&profile.registration, now_ms()?)?;
        let query = encode_query(&[
            ("req_id".into(), profile.registration.req_id.clone()),
            ("tt_data".into(), "a".into()),
        ]);
        let mut headers = basic_headers(&profile.registration.device, REGISTER_HOST)?;
        for (name, value) in [
            ("content-type", "application/octet-stream"),
            ("tt-data", "a"),
            ("log-encode-type", "gzip"),
            ("sdk-version", "2"),
            ("passport-sdk-version", "5051452"),
            ("x-vc-bdturing-sdk-version", "4.0.3.cn"),
            ("x-ss-dp", "8662"),
        ] {
            insert(&mut headers, name, value)?;
        }
        insert(
            &mut headers,
            "x-ss-stub",
            &format!("{:X}", Md5::digest(&body)),
        )?;
        insert(&mut headers, "content-length", &body.len().to_string())?;
        let request = PreparedRequest {
            method: Method::POST,
            url: format!("https://{REGISTER_HOST}/service/2/device_register/?{query}"),
            headers,
            body: Some(body),
        };
        request.validate()?;
        self.store.begin_registration(RegistrationKind::Device)?;
        let response = self.send(request)?;
        let cookies = GuestCookies::from_set_cookie(&response.set_cookie)?;
        if cookies.ttreq.is_empty() {
            return Err(ProtocolError::InvalidResponse);
        }
        self.store
            .finish_with_cookies(RegistrationKind::Device, &response.body, Some(cookies))?;
        Ok(())
    }
    fn api_request(
        &mut self,
        profile: &Profile,
        path: &str,
        business: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    ) -> Result<PreparedRequest, ProtocolError> {
        let registered = profile
            .registered
            .as_ref()
            .ok_or(ProtocolError::IdentityMismatch)?;
        let mut pairs = device_pairs(profile)?;
        pairs.extend(business);
        let time = now_ms()?;
        self.env.request_counter = self
            .env
            .request_counter
            .checked_add(1)
            .ok_or(ProtocolError::InvalidInput)?;
        let words = random_words()?;
        let entropy = Entropy {
            now_secs: time / 1000,
            message_random: words[0],
            key_random: words[1],
            packed_random: words[2],
            gorgon_random: words[3] & 0xffff,
            helios_random: words[3],
        };
        let signed = sign_request(
            &pairs,
            time,
            &registered.device_id,
            body.as_deref(),
            &entropy,
            &self.env,
        )?;
        let mut headers = basic_headers(&profile.registration.device, API_HOST)?;
        for (name, value) in &signed.headers {
            insert(&mut headers, name, value)?;
        }
        insert(&mut headers, "x-ss-dp", "8662")?;
        insert(&mut headers, "lc", "101")?;
        insert(
            &mut headers,
            "x-reading-request",
            &format!("{time}-{}", words[5] & 0x7fffffff),
        )?;
        if !profile.cookies.ttreq.is_empty() {
            insert(
                &mut headers,
                "cookie",
                &format!(
                    "passport_csrf_token=; passport_csrf_token_default=; store-region={}; store-region-src={}; install_id={}; ttreq={}",
                    profile.cookies.store_region,
                    profile.cookies.store_region_src,
                    registered.install_id,
                    profile.cookies.ttreq
                ),
            )?;
        }
        if let Some(bytes) = &body {
            insert(&mut headers, "content-length", &bytes.len().to_string())?;
        }
        let request = PreparedRequest {
            method: if body.is_some() {
                Method::POST
            } else {
                Method::GET
            },
            url: format!("https://{API_HOST}{path}?{}", signed.query),
            headers,
            body,
        };
        request.validate()?;
        Ok(request)
    }
    pub fn catalog(&mut self, book_id: &str) -> Result<Catalog, ProtocolError> {
        if !super::client_id(book_id) {
            return Err(ProtocolError::InvalidInput);
        }
        self.prepare_guest()?;
        let profile = self.profile()?;
        let request = self.api_request(
            &profile,
            "/reading/bookapi/directory/all_items/v/",
            vec![
                ("book_id".into(), book_id.into()),
                ("book_type".into(), "0".into()),
                ("need_version".into(), "false".into()),
            ],
            None,
        )?;
        parse_catalog(&self.send(request)?.body)
    }
    pub fn chapter(
        &mut self,
        book_id: &str,
        item_id: &str,
    ) -> Result<EncryptedChapter, ProtocolError> {
        if !super::client_id(book_id) || !super::client_id(item_id) {
            return Err(ProtocolError::InvalidInput);
        }
        self.prepare_guest()?;
        let profile = self.profile()?;
        let request = self.api_request(
            &profile,
            "/reading/reader/full/v",
            vec![
                ("book_id".into(), book_id.into()),
                ("item_id".into(), item_id.into()),
                ("key_register_ts".into(), "0".into()),
            ],
            None,
        )?;
        let chapter = parse_chapter(&self.send(request)?.body)?;
        let key = profile
            .key
            .as_ref()
            .ok_or(ProtocolError::KeyRegistrationRequired)?;
        if Some(key.device_id.as_str()) != profile.registered.as_ref().map(|v| v.device_id.as_str())
        {
            return Err(ProtocolError::IdentityMismatch);
        }
        if chapter.key_version != key.key_version {
            return Err(ProtocolError::KeyVersionMismatch);
        }
        Ok(chapter)
    }
    pub fn register_content_key(
        &mut self,
        wrapping_key: &[u8; 16],
    ) -> Result<KeyBinding, ProtocolError> {
        self.prepare_guest()?;
        let profile = self.profile()?;
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|_| ProtocolError::Storage)?;
        let did = &profile
            .registered
            .as_ref()
            .ok_or(ProtocolError::IdentityMismatch)?
            .device_id;
        let body = build_key_registration(did, wrapping_key, &random)?;
        let request = self.api_request(
            &profile,
            "/reading/crypt/registerkey",
            Vec::new(),
            Some(body),
        )?;
        self.store
            .begin_registration(RegistrationKind::ContentKey)?;
        let response = self.send(request)?;
        self.store
            .finish_registration(RegistrationKind::ContentKey, &response.body)?
            .key
            .ok_or(ProtocolError::InvalidResponse)
    }
}
fn envelope(raw: &[u8]) -> Result<serde_json::Value, ProtocolError> {
    if raw.len() > MAX_BYTES {
        return Err(ProtocolError::TooLarge);
    }
    if raw.is_empty() {
        return Err(ProtocolError::EmptyResponse);
    }
    let value: serde_json::Value =
        serde_json::from_slice(raw).map_err(|_| ProtocolError::InvalidResponse)?;
    let code = value
        .get("code")
        .and_then(|v| v.as_i64())
        .ok_or(ProtocolError::InvalidResponse)?;
    if code != 0 {
        return Err(ProtocolError::Business(code));
    }
    if !value.get("data").is_some_and(|v| v.is_object()) {
        return Err(ProtocolError::InvalidResponse);
    }
    Ok(value)
}
pub fn parse_catalog(raw: &[u8]) -> Result<Catalog, ProtocolError> {
    #[derive(Deserialize)]
    struct Item {
        item_id: String,
        #[serde(default)]
        title: String,
    }
    #[derive(Deserialize)]
    struct Data {
        item_data_list: Vec<Item>,
    }
    let root = envelope(raw)?;
    let data: Data =
        serde_json::from_value(root["data"].clone()).map_err(|_| ProtocolError::InvalidResponse)?;
    if data.item_data_list.is_empty()
        || data
            .item_data_list
            .iter()
            .any(|v| !super::client_id(&v.item_id) || v.title.len() > 4096)
    {
        return Err(ProtocolError::InvalidResponse);
    }
    Ok(Catalog {
        items: data
            .item_data_list
            .into_iter()
            .map(|v| CatalogItem {
                item_id: v.item_id,
                title: v.title,
            })
            .collect(),
    })
}
pub fn parse_chapter(raw: &[u8]) -> Result<EncryptedChapter, ProtocolError> {
    let root = envelope(raw)?;
    let data = &root["data"];
    if data["crypt_status"].as_i64() == Some(2) {
        return Err(ProtocolError::KeyRegistrationRequired);
    }
    #[derive(Deserialize)]
    struct Data {
        content: String,
        key_version: i64,
        compress_status: i64,
        crypt_status: i64,
        text_type: i64,
    }
    let data: Data =
        serde_json::from_value(data.clone()).map_err(|_| ProtocolError::InvalidResponse)?;
    if data.content.is_empty()
        || data.key_version <= 0
        || ![0, 1].contains(&data.compress_status)
        || data.crypt_status != 0
        || ![1, 2].contains(&data.text_type)
    {
        return Err(ProtocolError::InvalidResponse);
    }
    let decoded = STANDARD
        .decode(&data.content)
        .map_err(|_| ProtocolError::InvalidResponse)?;
    if decoded.len() < 32 || decoded.len() % 16 != 0 {
        return Err(ProtocolError::InvalidResponse);
    }
    Ok(EncryptedChapter {
        content: data.content,
        key_version: data.key_version,
        compress_status: data.compress_status,
        crypt_status: data.crypt_status,
        text_type: data.text_type,
        raw_response: raw.to_vec(),
    })
}
pub fn build_key_registration(
    device_id: &str,
    wrapping_key: &[u8; 16],
    random: &[u8; 8],
) -> Result<Vec<u8>, ProtocolError> {
    if !super::client_id(device_id) {
        return Err(ProtocolError::InvalidInput);
    }
    let did = device_id
        .parse::<u64>()
        .map_err(|_| ProtocolError::InvalidInput)?;
    let iv: String = random.iter().map(|v| format!("{v:02x}")).collect();
    let mut plain = [0u8; 16];
    plain[..8].copy_from_slice(&did.to_le_bytes());
    let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(wrapping_key, iv.as_bytes())
        .map_err(|_| ProtocolError::InvalidInput)?
        .encrypt_padded_vec_mut::<Pkcs7>(&plain);
    let mut bytes = iv.into_bytes();
    bytes.extend(cipher);
    #[derive(serde::Serialize)]
    struct Body {
        content: String,
        keyver: i64,
    }
    serde_json::to_vec(&Body {
        content: STANDARD.encode(bytes),
        keyver: 1,
    })
    .map_err(|_| ProtocolError::InvalidInput)
}
fn now_ms() -> Result<i64, ProtocolError> {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ProtocolError::InvalidInput)?
            .as_millis(),
    )
    .map_err(|_| ProtocolError::InvalidInput)
}
fn random_words() -> Result<[u32; 6], ProtocolError> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|_| ProtocolError::Storage)?;
    Ok(std::array::from_fn(|i| {
        u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().expect("fixed word"))
    }))
}
fn insert(headers: &mut HeaderMap, name: &str, value: &str) -> Result<(), ProtocolError> {
    headers.insert(
        HeaderName::from_bytes(name.as_bytes()).map_err(|_| ProtocolError::InvalidInput)?,
        HeaderValue::from_str(value).map_err(|_| ProtocolError::InvalidInput)?,
    );
    Ok(())
}
fn default_device() -> DeviceProfile {
    DeviceProfile {
        model: "23127PN0CC".into(),
        brand: "Xiaomi".into(),
        channel: "xiaomi_8662_64".into(),
        os_api: 34,
        os_version: "14".into(),
        build: "UKQ1.230804.001".into(),
        resolution: "1200*2670".into(),
        dpi: 460,
        pad: false,
    }
}
fn basic_headers(device: &DeviceProfile, host: &str) -> Result<HeaderMap, ProtocolError> {
    let mut h = HeaderMap::new();
    insert(&mut h, "host", host)?;
    insert(&mut h, "accept-encoding", "identity")?;
    insert(
        &mut h,
        "user-agent",
        &format!(
            "com.phoenix.read/73932 (Linux; U; Android {}; zh_CN; {}; Build/{}; Cronet/TTNetVersion:8d40f833 2026-03-03 QuicVersion:21ac1950 2025-11-18)",
            device.os_version, device.model, device.build
        ),
    )?;
    Ok(h)
}
pub fn device_pairs(profile: &Profile) -> Result<Vec<(String, String)>, ProtocolError> {
    bootstrap_plaintext(&profile.registration, 200)?;
    let id = profile
        .registered
        .as_ref()
        .ok_or(ProtocolError::IdentityMismatch)?;
    let d = &profile.registration.device;
    Ok(vec![
        ("iid".into(), id.install_id.clone()),
        ("device_id".into(), id.device_id.clone()),
        ("ac".into(), "wifi".into()),
        ("channel".into(), d.channel.clone()),
        ("aid".into(), "8662".into()),
        ("app_name".into(), "novelread".into()),
        ("cdid".into(), profile.registration.cdid.clone()),
        ("version_code".into(), "73932".into()),
        ("version_name".into(), "7.3.9.32".into()),
        ("device_platform".into(), "android".into()),
        ("os".into(), "android".into()),
        ("ssmix".into(), "a".into()),
        ("device_type".into(), d.model.clone()),
        ("device_brand".into(), d.brand.clone()),
        ("language".into(), "zh".into()),
        ("os_api".into(), d.os_api.to_string()),
        ("os_version".into(), d.os_version.clone()),
        ("manifest_version_code".into(), "73932".into()),
        ("resolution".into(), d.resolution.clone()),
        ("dpi".into(), d.dpi.to_string()),
        ("update_version_code".into(), "73932".into()),
        ("host_abi".into(), "arm64-v8a".into()),
        (
            "dragon_device_type".into(),
            if d.pad { "pad" } else { "phone" }.into(),
        ),
        ("pv_player".into(), "73932".into()),
        ("compliance_status".into(), "0".into()),
        ("need_personal_recommend".into(), "1".into()),
        ("player_so_load".into(), "1".into()),
        (
            "is_android_pad_screen".into(),
            if d.pad { "1" } else { "0" }.into(),
        ),
        ("openudid".into(), profile.registration.openudid.clone()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };
    #[test]
    fn real_transport_registers_once_then_reuses_cookie_and_matching_key() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let chapter=serde_json::to_vec(&serde_json::json!({"code":0,"data":{"content":STANDARD.encode([7u8;64]),"key_version":7,"compress_status":1,"crypt_status":0,"text_type":2}})).unwrap();
            let replies=vec![br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#.to_vec(),br#"{"code":0,"data":{"item_data_list":[{"item_id":"3234567890123456","title":"Chapter one"}]}}"#.to_vec(),br#"{"code":0,"data":{"content":"PRIVATE","crypt_status":2}}"#.to_vec(),serde_json::to_vec(&serde_json::json!({"code":0,"data":{"key":STANDARD.encode([6u8;48]),"keyver":7}})).unwrap(),chapter.clone(),br#"{"code":0,"data":{"item_data_list":[{"item_id":"3234567890123456"}]}}"#.to_vec(),chapter];
            let mut records = Vec::new();
            for (index, body) in replies.into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut raw = Vec::new();
                let mut byte = [0u8; 1];
                while !raw.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    raw.push(byte[0]);
                }
                let header = String::from_utf8(raw).unwrap();
                let length = header
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                let mut payload = vec![0; length];
                stream.read_exact(&mut payload).unwrap();
                if index == 0 {
                    assert_eq!(&payload[..6], &[0x74, 0x63, 5, 16, 0, 0]);
                }
                if index == 3 {
                    let json: serde_json::Value = serde_json::from_slice(&payload).unwrap();
                    assert_eq!(json["keyver"], 1);
                }
                records.push(header);
                let cookie = if index == 0 {
                    "Set-Cookie: ttreq=SYNTHETIC_TICKET; Path=/\r\nSet-Cookie: store-region=cn; Path=/\r\nSet-Cookie: store-region-src=did; Path=/\r\n"
                } else {
                    ""
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n",
                    body.len(),
                    cookie
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
            records
        });
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("profile");
        let mut client = NovelClient::with_transport(
            &root,
            Box::new(HttpTransport::for_test(origin.clone()).unwrap()),
        )
        .ok()
        .expect("client");
        let catalog = client.catalog("6796531601942514691").ok().expect("catalog");
        let item = &catalog.items[0].item_id;
        assert_eq!(
            client.chapter("6796531601942514691", item).err(),
            Some(ProtocolError::KeyRegistrationRequired)
        );
        client
            .register_content_key(&[7u8; 16])
            .ok()
            .expect("key registered");
        assert_eq!(
            client
                .chapter("6796531601942514691", item)
                .ok()
                .expect("ciphertext")
                .key_version,
            7
        );
        assert_eq!(client.stats.device_posts, 1);
        assert_eq!(client.stats.key_posts, 1);
        drop(client);
        let mut client =
            NovelClient::with_transport(&root, Box::new(HttpTransport::for_test(origin).unwrap()))
                .ok()
                .expect("reopen");
        client
            .catalog("6796531601942514691")
            .ok()
            .expect("catalog reuse");
        client
            .chapter("6796531601942514691", item)
            .ok()
            .expect("cipher reuse");
        assert_eq!(client.stats.device_posts, 0);
        assert_eq!(client.stats.key_posts, 0);
        let records = server.join().unwrap();
        assert_eq!(records.iter().filter(|v| v.starts_with("POST ")).count(), 2);
        assert!(
            records[1..]
                .iter()
                .all(|v| v.contains("ttreq=SYNTHETIC_TICKET"))
        );
        assert!(records[2].starts_with("GET /reading/reader/full/v?"));
        assert!(!records[2].contains("req_type"));
    }

    #[test]
    fn get_data_supports_all_reading_endpoints_object_and_array_payloads_and_errors() {
        use std::collections::VecDeque;
        use std::sync::{Arc, Mutex};

        struct FakeTransport {
            seen: Arc<Mutex<Vec<PreparedRequest>>>,
            replies: Mutex<VecDeque<WireResponse>>,
        }
        impl Transport for FakeTransport {
            fn execute(&self, request: PreparedRequest) -> Result<WireResponse, ProtocolError> {
                request.validate()?;
                self.seen.lock().unwrap().push(request);
                self.replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .ok_or(ProtocolError::Transport)
            }
        }

        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut replies = VecDeque::new();
        replies.push_back(WireResponse {
            status: 200,
            body: br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#
                .to_vec(),
            set_cookie: vec![
                "ttreq=GUEST_TICKET; Path=/".into(),
                "store-region=cn; Path=/".into(),
                "store-region-src=did; Path=/".into(),
            ],
        });
        // 1) Object data on /reading/bookapi/detail/v/
        replies.push_back(WireResponse {
            status: 200,
            body: r#"{"code":0,"message":"ok","data":{"book_id":"100","book_name":"测试书","author":"作者","word_number":"120000"}}"#.as_bytes().to_vec(),
            set_cookie: Vec::new(),
        });
        // 2) Array data on /reading/bookapi/search/rank_list/v/
        replies.push_back(WireResponse {
            status: 200,
            body: r#"{"code":0,"message":"ok","data":[{"cell_name":"热搜榜","search_tag_data":[{"tag_title":"测试书","tag_attached":"9.9万"}]}]}"#.as_bytes().to_vec(),
            set_cookie: Vec::new(),
        });
        // 3) Object data on /reading/bookapi/search/search/v/
        replies.push_back(WireResponse {
            status: 200,
            body: br#"{"code":0,"data":{"ok":1}}"#.to_vec(),
            set_cookie: Vec::new(),
        });
        // 4) Object data on /reading/bookapi/new_category/landing/v/
        replies.push_back(WireResponse {
            status: 200,
            body: br#"{"code":0,"data":{"ok":2}}"#.to_vec(),
            set_cookie: Vec::new(),
        });
        // 5) Object data on /reading/bookapi/new_category/cell/v/
        replies.push_back(WireResponse {
            status: 200,
            body: br#"{"code":0,"data":{"ok":3}}"#.to_vec(),
            set_cookie: Vec::new(),
        });
        // 6) Business error code != 0
        replies.push_back(WireResponse {
            status: 200,
            body: br#"{"code":101116,"message":"retry","data":null}"#.to_vec(),
            set_cookie: Vec::new(),
        });
        // 7) Null data when code == 0
        replies.push_back(WireResponse {
            status: 200,
            body: br#"{"code":0,"data":null}"#.to_vec(),
            set_cookie: Vec::new(),
        });

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("profile");
        let mut client = NovelClient::with_transport(
            &root,
            Box::new(FakeTransport {
                seen: seen.clone(),
                replies: Mutex::new(replies),
            }),
        )
        .unwrap();

        let (did, iid) = client.registered_identity().unwrap();
        assert_eq!(did, "1234567890123456");
        assert_eq!(iid, "2234567890123456");
        assert_eq!(client.stats().device_posts, 1);

        let detail: crate::model::BookDetail = client
            .get_data(
                "/reading/bookapi/detail/v/",
                vec![
                    ("book_id".into(), "100".into()),
                    ("book_type".into(), "0".into()),
                    ("need_version".into(), "false".into()),
                ],
            )
            .unwrap();
        assert_eq!(detail.book.book_id, "100");
        assert_eq!(detail.word_number.as_deref(), Some("120000"));

        let trends: Vec<crate::search::TrendCell> = client
            .get_data("/reading/bookapi/search/rank_list/v/", Vec::new())
            .unwrap();
        assert_eq!(trends.len(), 1);
        assert_eq!(trends[0].title, "热搜榜");
        assert_eq!(trends[0].entries[0].keyword, "测试书");

        for (idx, path) in [
            "/reading/bookapi/search/search/v/",
            "/reading/bookapi/new_category/landing/v/",
            "/reading/bookapi/new_category/cell/v/",
        ]
        .into_iter()
        .enumerate()
        {
            let value: serde_json::Value = client.get_data(path, Vec::new()).unwrap();
            assert_eq!(value["ok"], idx + 1);
        }

        assert_eq!(
            client
                .get_data::<serde_json::Value>("/reading/bookapi/new_category/landing/v/", Vec::new())
                .unwrap_err(),
            ProtocolError::Business(101116)
        );
        assert_eq!(
            client
                .get_data::<serde_json::Value>("/reading/bookapi/detail/v/", Vec::new())
                .unwrap_err(),
            ProtocolError::InvalidResponse
        );
        assert_eq!(
            client
                .get_data::<serde_json::Value>("/reading/unapproved/path/", Vec::new())
                .unwrap_err(),
            ProtocolError::InvalidInput
        );
        assert_eq!(client.stats().device_posts, 1);
    }

    #[test]
    fn register_content_key_refreshes_expired_persisted_key_on_server_challenge() {
        use std::collections::VecDeque;
        use std::sync::{Arc, Mutex};

        struct FakeTransport {
            seen: Arc<Mutex<Vec<PreparedRequest>>>,
            replies: Mutex<VecDeque<WireResponse>>,
        }
        impl Transport for FakeTransport {
            fn execute(&self, request: PreparedRequest) -> Result<WireResponse, ProtocolError> {
                request.validate()?;
                self.seen.lock().unwrap().push(request);
                self.replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .ok_or(ProtocolError::Transport)
            }
        }

        let seen = Arc::new(Mutex::new(Vec::new()));
        let replies = VecDeque::from([
            // 1. Initial guest device registration
            WireResponse {
                status: 200,
                body: br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#
                    .to_vec(),
                set_cookie: vec![
                    "ttreq=SYNTHETIC_TICKET; Path=/".into(),
                    "store-region=cn; Path=/".into(),
                    "store-region-src=did; Path=/".into(),
                ],
            },
            // 2. Initial content key registration -> keyver 7
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {"key": STANDARD.encode([6u8; 48]), "keyver": 7}
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            // 3. Later session: server reports expired key via crypt_status == 2
            WireResponse {
                status: 200,
                body: br#"{"code":0,"data":{"crypt_status":2,"compress_status":0,"text_type":1,"content":"expired"}}"#
                    .to_vec(),
                set_cookie: Vec::new(),
            },
            // 4. Refresh content key registration -> keyver 8
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {"key": STANDARD.encode([9u8; 48]), "keyver": 8}
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
            // 5. Retried chapter succeeds under keyver 8
            WireResponse {
                status: 200,
                body: serde_json::to_vec(&serde_json::json!({
                    "code": 0,
                    "data": {
                        "content": STANDARD.encode([7u8; 64]),
                        "key_version": 8,
                        "compress_status": 1,
                        "crypt_status": 0,
                        "text_type": 2
                    }
                }))
                .unwrap(),
                set_cookie: Vec::new(),
            },
        ]);

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("profile");
        let mut client = NovelClient::with_transport(
            &root,
            Box::new(FakeTransport {
                seen: Arc::clone(&seen),
                replies: Mutex::new(replies),
            }),
        )
        .ok()
        .expect("client");

        let first = client
            .register_content_key(&[7u8; 16])
            .expect("initial key");
        assert_eq!(first.key_version, 7);

        // Simulate expired server key on chapter fetch -> refresh -> chapter succeeds with keyver 8
        assert_eq!(
            client.chapter("6796531601942514691", "10").err(),
            Some(ProtocolError::KeyRegistrationRequired)
        );
        let refreshed = client
            .register_content_key(&[7u8; 16])
            .expect("refreshed key");
        assert_eq!(refreshed.key_version, 8);
        assert_eq!(
            client
                .chapter("6796531601942514691", "10")
                .expect("chapter after refresh")
                .key_version,
            8
        );
        assert_eq!(client.stats().device_posts, 1);
        assert_eq!(client.stats().key_posts, 2);
        let key_post_count = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|req| req.url.contains("/reading/crypt/registerkey"))
            .count();
        assert_eq!(key_post_count, 2);
    }
}

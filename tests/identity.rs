//! Synthetic identities/keys only. These tests catch unsafe persistence,
//! accidental re-registration, wrong wrapping bytes and identity/config drift.
use hongguo_reader_demo::{
    identity::{IdentityStore, KeyStore, StoreError},
    model::{DeviceIdentity, RegisteredKey},
};
use std::fs;

fn identity() -> DeviceIdentity {
    DeviceIdentity {
        device_id: "12345".into(),
        install_id: "67890".into(),
        cdid: "synthetic-cdid".into(),
        client_id: "synthetic-client".into(),
        open_id: "synthetic-open".into(),
        registered_at: 1700000000,
    }
}

#[test]
fn identity_round_trip_missing_corrupt_and_strict_json() {
    let temp = tempfile::tempdir().unwrap();
    let store = IdentityStore::new(temp.path().join("private")).unwrap();
    assert!(store.load().unwrap().is_none());
    store.save(&identity()).unwrap();
    assert_eq!(store.load().unwrap().unwrap(), identity());
    let path = temp.path().join("private/identity.json");
    let valid = fs::read_to_string(&path).unwrap();
    for bad in [
        "{".to_owned(),
        format!("{valid} trailing"),
        valid.replacen("{", "{\"unexpected\":1,", 1),
        valid.replacen("{", "{\"device_id\":\"999\",", 1),
        valid.replace("12345", "0"),
    ] {
        fs::write(&path, bad).unwrap();
        assert_eq!(store.load().unwrap_err(), StoreError::Corrupt);
    }
}

#[test]
fn versioned_keys_are_identity_scoped_and_redacted() {
    let temp = tempfile::tempdir().unwrap();
    let store = KeyStore::new(temp.path().join("private"), &identity()).unwrap();
    assert!(store.load(42).unwrap().is_none());
    let key = RegisteredKey {
        legacy_key: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=".into(),
        key_version: 42,
        key_register_ts: None,
    };
    store.save(&key).unwrap();
    assert_eq!(store.load(42).unwrap().unwrap(), key);
    assert!(store.load(43).unwrap().is_none());
    let mut other = identity();
    other.device_id = "999".into();
    assert!(
        KeyStore::new(temp.path().join("private"), &other)
            .unwrap()
            .load(42)
            .unwrap()
            .is_none()
    );
    assert!(!format!("{key:?}").contains(&key.legacy_key));
    assert!(!format!("{:?}", identity()).contains("synthetic-client"));
    assert_eq!(store.load(-1).unwrap_err(), StoreError::Invalid);
}

#[cfg(unix)]
#[test]
fn private_permissions_atomic_replacement_and_symlink_refusal() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("private");
    let store = IdentityStore::new(&root).unwrap();
    store.save(&identity()).unwrap();
    assert_eq!(
        fs::metadata(&root).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let path = root.join("identity.json");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let old = fs::File::open(&path).unwrap();
    let mut next = identity();
    next.device_id = "54321".into();
    store.save(&next).unwrap();
    assert_eq!(
        serde_json::from_reader::<_, DeviceIdentity>(old).unwrap(),
        identity()
    );
    assert_eq!(store.load().unwrap().unwrap(), next);
    let external = temp.path().join("external");
    fs::write(&external, b"PRIVATE_MARKER").unwrap();
    fs::remove_file(&path).unwrap();
    symlink(&external, &path).unwrap();
    assert_eq!(store.load().unwrap_err(), StoreError::UnsafePath);
    assert_eq!(store.save(&identity()).unwrap_err(), StoreError::UnsafePath);
    assert_eq!(fs::read(&external).unwrap(), b"PRIVATE_MARKER");
    assert!(IdentityStore::new(&path).is_err());
}

#[cfg(unix)]
#[test]
fn existing_public_directory_is_hardened_and_oversized_state_rejected() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("private");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    let store = IdentityStore::new(&root).unwrap();
    assert_eq!(
        fs::metadata(&root).unwrap().permissions().mode() & 0o777,
        0o700
    );
    store.save(&identity()).unwrap();
    fs::write(root.join("identity.json"), vec![b' '; 65537]).unwrap();
    assert_eq!(store.load().unwrap_err(), StoreError::Corrupt);
}

#[cfg(unix)]
#[test]
fn replacing_store_directory_cannot_redirect_reads_or_writes() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("private");
    let store = IdentityStore::new(&root).unwrap();
    store.save(&identity()).unwrap();
    fs::rename(&root, temp.path().join("moved")).unwrap();
    symlink(temp.path().join("moved"), &root).unwrap();
    assert_eq!(store.load().unwrap_err(), StoreError::UnsafePath);
    assert_eq!(store.save(&identity()).unwrap_err(), StoreError::UnsafePath);
}

#[cfg(unix)]
#[test]
fn keys_reject_wrong_version_corruption_public_files_and_hardlinks() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let keys = KeyStore::new(temp.path(), &identity()).unwrap();
    let key = RegisteredKey {
        legacy_key: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=".into(),
        key_version: 42,
        key_register_ts: Some(7),
    };
    keys.save(&key).unwrap();
    let path = temp.path().join("keys/12345-67890/42.json");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(keys.load(42).unwrap().unwrap().key_register_ts, Some(7));
    let valid = fs::read_to_string(&path).unwrap();
    for bad in [
        "null".into(),
        valid.replace("42", "43"),
        valid.replace("QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=", "invalid"),
        format!("{valid}{{}}"),
        valid.replacen("{", "{\"key_version\":42,", 1),
    ] {
        fs::write(&path, bad).unwrap();
        assert_eq!(keys.load(42).unwrap_err(), StoreError::Corrupt);
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(keys.load(42).unwrap_err(), StoreError::UnsafePath);
    assert_eq!(keys.save(&key).unwrap_err(), StoreError::UnsafePath);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::hard_link(&path, temp.path().join("alias")).unwrap();
    assert_eq!(keys.load(42).unwrap_err(), StoreError::UnsafePath);
}

#[test]
fn oversized_identity_save_preserves_previous_valid_state() {
    let temp = tempfile::tempdir().unwrap();
    let store = IdentityStore::new(temp.path()).unwrap();
    store.save(&identity()).unwrap();
    let mut huge = identity();
    huge.client_id = "x".repeat(65537);
    assert_eq!(store.save(&huge).unwrap_err(), StoreError::Invalid);
    assert_eq!(store.load().unwrap().unwrap(), identity());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

mod registration {
    use super::*;
    use hongguo_reader_demo::{
        api::{ApiClient, ApiConfig, ApiError, Url},
        identity::{IdentityError, WrappingKey},
        signer::{Signer, SignerConfig},
    };
    use serde_json::{Value, json};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };

    // Echo exact signing inputs as a test-only header, permitting wire comparison.
    fn client(device: Url, key: Url) -> ApiClient {
        let mut config = signer_config();
        config.env.insert("HG_DEVICE_ID".into(), "12345".into());
        config.env.insert("HG_INSTALL_ID".into(), "67890".into());
        client_with_config(device, key, config)
    }

    fn signer_config() -> SignerConfig {
        SignerConfig {
            program: "python3".into(),
            args: vec!["-u".into(), "-c".into(), r#"
import sys,json
for line in sys.stdin:
 r=json.loads(line)
 print(json.dumps({'id':r['id'],'headers':{'x-test-signed':json.dumps(r,separators=(',',':')).encode().hex()}}),flush=True)
"#.into()],
            ..SignerConfig::default()
        }
    }

    fn client_with_config(device: Url, key: Url, config: SignerConfig) -> ApiClient {
        let signer = Signer::start(config).unwrap();
        ApiClient::with_registration_origins(
            signer,
            ApiConfig {
                request_timeout: Duration::from_secs(2),
                ..ApiConfig::default()
            },
            device,
            key,
        )
        .unwrap()
    }

    #[test]
    fn key_registration_rejects_unbound_or_mismatched_startup_before_signing() {
        let temp = tempfile::tempdir().unwrap();
        let keys = KeyStore::new(temp.path(), &identity()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        for (did, iid) in [("", ""), ("999", "67890"), ("12345", "999"), ("12345", "")] {
            let mut config = signer_config();
            config.env.insert("HG_DEVICE_ID".into(), did.into());
            config.env.insert("HG_INSTALL_ID".into(), iid.into());
            // If signing is reached this sentinel returns a Sign error, not IdentityMismatch.
            config.args = vec![
                "-u".into(),
                "-c".into(),
                r#"
import sys,json
for line in sys.stdin:
 r=json.loads(line)
 print(json.dumps({'id':r['id'],'error':{'kind':'sign','message':'sentinel'}}),flush=True)
"#
                .into(),
            ];
            let mut client = client_with_config(origin.clone(), origin.clone(), config);
            let error = keys
                .register(&mut client, &WrappingKey::new([7; 16]))
                .unwrap_err();
            assert_eq!(error, IdentityError::Api(ApiError::IdentityMismatch));
            assert!(
                !temp
                    .path()
                    .join("keys/12345-67890/registration-pending.json")
                    .exists()
            );
            let body = hongguo_reader_demo::model::KeyRegisterRequest {
                content: "synthetic".into(),
                keyver: 1,
            };
            assert_eq!(
                client.register_key(&identity(), &body, 1).unwrap_err(),
                ApiError::IdentityMismatch
            );
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
    }

    #[test]
    fn generic_get_and_post_enforce_saved_identity_before_signing_or_network() {
        let temp = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(temp.path()).unwrap();
        store.save(&identity()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        for (did, iid) in [("", ""), ("999", "67890"), ("12345", "999"), ("12345", "")] {
            let mut config = signer_config();
            config.env.insert("HG_DEVICE_ID".into(), did.into());
            config.env.insert("HG_INSTALL_ID".into(), iid.into());
            config.args = vec![
                "-u".into(),
                "-c".into(),
                r#"
import sys,json
for line in sys.stdin:
 r=json.loads(line)
 print(json.dumps({'id':r['id'],'error':{'kind':'sign','message':'sentinel'}}),flush=True)
"#
                .into(),
            ];
            let mut client = client_with_config(origin.clone(), origin.clone(), config);
            let saved = store.load_or_register(&mut client).unwrap();
            for path in [
                "/reading/bookapi/detail/v/",
                "/reading/bookapi/directory/all_items/v/",
                "/reading/reader/full/v/",
                "/reading/crypt/registerkey",
                "/service/2/device_register/",
            ] {
                for host in [origin.as_str(), "https://reading.snssdk.com/"] {
                    let mut url = Url::parse(host).unwrap();
                    url.set_path(path);
                    url.query_pairs_mut()
                        .append_pair("device_id", &saved.device_id)
                        .append_pair("iid", &saved.install_id);
                    assert_eq!(
                        client
                            .get_json::<Value>(url.clone(), http::HeaderMap::new())
                            .unwrap_err(),
                        ApiError::IdentityMismatch
                    );
                    assert_eq!(
                        client
                            .post_json::<Value, _>(
                                url,
                                http::HeaderMap::new(),
                                &json!({"synthetic":true})
                            )
                            .unwrap_err(),
                        ApiError::IdentityMismatch
                    );
                }
            }
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
    }

    #[test]
    fn generic_send_rejects_missing_partial_duplicate_and_invalid_url_identity() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let mut client = client(origin.clone(), origin.clone());
        for query in [
            "",
            "device_id=12345",
            "iid=67890",
            "device_id=12345&iid=0",
            "device_id=abc&iid=67890",
            "device_id=12345&iid=67890&device_id=999",
            "device_id=12345&iid=67890&iid=67890",
        ] {
            let mut url = origin.clone();
            url.set_path("/service/2/device_register/");
            url.set_query(Some(query));
            assert_eq!(
                client
                    .get_json::<Value>(url.clone(), http::HeaderMap::new())
                    .unwrap_err(),
                ApiError::IdentityMismatch
            );
            assert_eq!(
                client
                    .post_json::<Value, _>(url, http::HeaderMap::new(), &json!({}))
                    .unwrap_err(),
                ApiError::IdentityMismatch
            );
        }
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn generic_get_and_post_with_matching_startup_identity_succeed() {
        for path in [
            "/reading/bookapi/detail/v/",
            "/reading/bookapi/directory/all_items/v/",
            "/reading/reader/full/v/",
            "/reading/crypt/registerkey",
        ] {
            for post in [false, true] {
                let (origin, handle) = server(Some(
                    json!({"code":0,"message":"ok","data":{"accepted":true}}),
                ));
                let mut client = client(origin.clone(), origin.clone());
                let mut url = origin;
                url.set_path(path);
                url.set_query(Some("device_id=12345&iid=67890"));
                let result = if post {
                    client.post_json::<Value, _>(
                        url,
                        http::HeaderMap::new(),
                        &json!({"synthetic":true}),
                    )
                } else {
                    client.get_json::<Value>(url, http::HeaderMap::new())
                };
                assert_eq!(result.unwrap(), json!({"accepted":true}));
                let (wire, extras) = handle.join().unwrap();
                assert!(wire.target.starts_with(path));
                assert_eq!(extras, 0);
            }
        }
    }

    #[test]
    fn bootstrap_client_is_retired_and_reconfigured_client_registers_key() {
        let temp = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(temp.path()).unwrap();
        let mut config = signer_config();
        store.configure_signer(&mut config).unwrap();
        let (origin, handle) = server(Some(success()));
        let mut bootstrap = client_with_config(origin.clone(), origin, config);
        let id = store.load_or_register(&mut bootstrap).unwrap();
        assert_eq!(handle.join().unwrap().1, 0);
        let keys = KeyStore::new(temp.path(), &id).unwrap();
        assert_eq!(
            keys.register(&mut bootstrap, &WrappingKey::new([7; 16]))
                .unwrap_err(),
            IdentityError::Api(ApiError::IdentityMismatch)
        );
        assert_eq!(
            bootstrap
                .get_json::<Value>(
                    Url::parse("http://127.0.0.1:1/").unwrap(),
                    http::HeaderMap::new()
                )
                .unwrap_err(),
            ApiError::IdentityMismatch
        );
        let mut config = signer_config();
        store.configure_signer(&mut config).unwrap();
        let (origin, handle) = server(Some(
            json!({"code":0,"message":"ok","data":{"key":"QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=","keyver":42}}),
        ));
        let mut matching = client_with_config(origin.clone(), origin, config);
        assert_eq!(
            keys.register(&mut matching, &WrappingKey::new([7; 16]))
                .unwrap()
                .key_version,
            42
        );
        assert_eq!(handle.join().unwrap().1, 0);
    }

    #[test]
    fn signer_state_lease_covers_child_lifetime_and_is_released_on_drop() {
        use hongguo_reader_demo::signer::SignerError;
        let temp = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(temp.path()).unwrap();
        store.save(&identity()).unwrap();
        let mut first_config = signer_config();
        store.configure_signer(&mut first_config).unwrap();
        let mut second_config = signer_config();
        store.configure_signer(&mut second_config).unwrap();
        let first = Signer::start(first_config).unwrap();
        let second = Signer::start(second_config);
        assert!(matches!(second, Err(SignerError::StateBusy)));
        // A different identity owns a different persistent emulator filesystem.
        let mut other = identity();
        other.device_id = "999".into();
        store.save(&other).unwrap();
        let mut other_config = signer_config();
        store.configure_signer(&mut other_config).unwrap();
        let other_session = Signer::start(other_config).unwrap();
        drop(first);
        store.save(&identity()).unwrap();
        let mut next = signer_config();
        store.configure_signer(&mut next).unwrap();
        let mut next = Signer::start(next).unwrap();
        assert!(
            !next
                .sign("https://example.invalid/", &http::HeaderMap::new())
                .unwrap()
                .is_empty()
        );
        drop(other_session);
    }

    struct Wire {
        target: String,
        body: Value,
    }
    fn server(response: Option<Value>) -> (Url, thread::JoinHandle<(Wire, usize)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let handle = thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + Duration::from_secs(4);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "mock accept deadline");
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => panic!("mock accept failed"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let parts: Vec<_> = line.split_whitespace().collect();
            assert!(matches!(parts[0], "GET" | "POST"));
            let post = parts[0] == "POST";
            let target = parts[1].to_owned();
            let mut headers = std::collections::BTreeMap::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                let (name, value) = line.trim_end().split_once(':').unwrap();
                headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
            }
            let mut body = vec![
                0;
                headers
                    .get("content-length")
                    .map_or(0, |length| length.parse::<usize>().unwrap())
            ];
            reader.read_exact(&mut body).unwrap();
            drop(reader);
            let signed = headers.remove("x-test-signed").unwrap();
            let bytes: Vec<u8> = signed
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
                .collect();
            let signed: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(signed["url"].as_str().unwrap().ends_with(&target));
            assert_eq!(signed["headers"], json!(headers));
            use md5::{Digest, Md5};
            if post {
                assert_eq!(headers["x-ss-stub"], format!("{:X}", Md5::digest(&body)));
            } else {
                assert!(body.is_empty());
                assert!(!headers.contains_key("x-ss-stub"));
            }
            let wire = Wire {
                target,
                body: if body.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_slice(&body).unwrap()
                },
            };
            if let Some(response) = response {
                let bytes = serde_json::to_vec(&response).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
                stream.write_all(&bytes).unwrap();
            }
            drop(stream);
            let deadline = Instant::now() + Duration::from_millis(200);
            let mut extras = 0;
            while Instant::now() < deadline {
                if let Ok((mut stream, _)) = listener.accept() {
                    extras += 1;
                    let _ = stream.write_all(
                        b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
                thread::sleep(Duration::from_millis(2));
            }
            (wire, extras)
        });
        (origin, handle)
    }

    fn success() -> Value {
        json!({"device_id":12345,"install_id":67890,"device_id_str":"12345","install_id_str":"67890","server_time":1700000000,"device_token":"SYNTHETIC_TOKEN","new_user":1,"klink_egdi":"SYNTHETIC_TOKEN"})
    }

    #[test]
    fn fresh_signed_registration_persists_install_parameters_and_reuses_identity() {
        let temp = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(temp.path()).unwrap();
        let (origin, handle) = server(Some(success()));
        let mut client = client(origin.clone(), origin);
        let id = store.load_or_register(&mut client).unwrap();
        assert_eq!(id.device_id, "12345");
        assert_eq!(id.install_id, "67890");
        assert!(id.registered_at > 0);
        assert_eq!(store.load_or_register(&mut client).unwrap(), id);
        let (wire, extras) = handle.join().unwrap();
        assert_eq!(extras, 0);
        let url = Url::parse(&format!("http://localhost{}", wire.target)).unwrap();
        assert_eq!(url.path(), "/service/2/device_register/");
        let query: std::collections::BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["aid"], "8662");
        assert_eq!(query["version_code"], "74332");
        assert!(uuid::Uuid::parse_str(&query["req_id"]).is_ok());
        assert!(!query.contains_key("device_id"));
        assert_eq!(wire.body["header"]["cdid"], id.cdid);
        assert_eq!(wire.body["header"]["clientudid"], id.client_id);
        assert_eq!(wire.body["header"]["openudid"], id.open_id);
        assert_eq!(wire.body["header"]["aid"], 8662);
        assert_eq!(wire.body["header"]["package"], "com.phoenix.read");
        assert_eq!(
            wire.body["header"],
            json!({
                "aid":8662,"app_name":"novelread","package":"com.phoenix.read",
                "app_version":"7.4.3.32","version_code":74332,"manifest_version_code":74332,
                "update_version_code":74332,"channel":"huawei_8662_64","os":"Android",
                "os_version":"14","os_api":34,"device_model":"sdk_gphone64_arm64",
                "device_brand":"google","device_manufacturer":"Google","cpu_abi":"arm64-v8a",
                "density_dpi":420,"display_density":"hdpi","resolution":"2400x1080",
                "language":"en","timezone":8,"access":"wifi",
                "cdid":id.cdid,"clientudid":id.client_id,"openudid":id.open_id
            })
        );
        assert!(uuid::Uuid::parse_str(&id.cdid).is_ok());
        assert!(uuid::Uuid::parse_str(&id.client_id).is_ok());
        assert_eq!(id.open_id.len(), 16);
        assert!(id.open_id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(wire.body["magic_tag"], "ss_app_log");
        assert!(wire.body["_gen_time"].as_u64().unwrap() > 0);
        let saved = fs::read_to_string(temp.path().join("identity.json")).unwrap();
        assert!(!saved.contains("SYNTHETIC_TOKEN"));
        assert!(!temp.path().join("registration-pending.json").exists());
    }

    #[test]
    fn invalid_or_ambiguous_device_post_never_persists_or_automatically_replays() {
        for response in [
            None,
            Some(json!({"code":17,"message":"SYNTHETIC_TOKEN"})),
            Some(
                json!({"device_id_str":"0","install_id_str":"67890","device_id":0,"install_id":67890}),
            ),
            Some(
                json!({"device_id_str":"12345","install_id_str":"67890","device_id":999,"install_id":67890}),
            ),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let store = IdentityStore::new(temp.path()).unwrap();
            let (origin, handle) = server(response);
            let mut client = client(origin.clone(), origin);
            let error = store.load_or_register(&mut client).unwrap_err();
            assert!(!format!("{error:?} {error}").contains("SYNTHETIC_TOKEN"));
            assert!(store.load().unwrap().is_none());
            assert_eq!(
                store.load_or_register(&mut client).unwrap_err(),
                IdentityError::RegistrationPending
            );
            assert_eq!(handle.join().unwrap().1, 0);
        }
    }

    #[test]
    fn corrupt_state_does_not_trigger_registration_and_signer_config_overrides_old_identity() {
        let temp = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(temp.path()).unwrap();
        let mut config = SignerConfig::default();
        config.env.insert("HG_DEVICE_ID".into(), "STALE".into());
        config.env.insert("HG_INSTALL_ID".into(), "STALE".into());
        assert!(store.configure_signer(&mut config).unwrap().is_none());
        assert_eq!(config.env[std::ffi::OsStr::new("HG_DEVICE_ID")], "");
        assert_eq!(config.env[std::ffi::OsStr::new("HG_INSTALL_ID")], "");
        store.save(&identity()).unwrap();
        assert!(store.configure_signer(&mut config).unwrap().is_some());
        assert_eq!(config.env[std::ffi::OsStr::new("HG_DEVICE_ID")], "12345");
        assert_eq!(config.env[std::ffi::OsStr::new("HG_INSTALL_ID")], "67890");
        let state =
            std::path::PathBuf::from(&config.env[std::ffi::OsStr::new("HG_SIGNER_STATE_DIR")]);
        assert!(state.starts_with(temp.path().canonicalize().unwrap()));
        assert!(state.is_dir());
        fs::write(temp.path().join("identity.json"), "{").unwrap();
        let origin = Url::parse("http://127.0.0.1:1").unwrap();
        let mut client = client(origin.clone(), origin);
        assert_eq!(
            store.load_or_register(&mut client).unwrap_err(),
            IdentityError::Store(StoreError::Corrupt)
        );
    }

    #[test]
    fn wrapped_key_registration_uses_little_endian_did_and_persists_server_version() {
        use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
        use base64::{Engine, engine::general_purpose::STANDARD};
        let temp = tempfile::tempdir().unwrap();
        let id = identity();
        let keys = KeyStore::new(temp.path(), &id).unwrap();
        let encoded = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=";
        let (origin, handle) = server(Some(
            json!({"code":0,"message":"ok","data":{"key":encoded,"keyver":42}}),
        ));
        let mut client = client(origin.clone(), origin);
        let key = keys
            .register(&mut client, &WrappingKey::new([7; 16]))
            .unwrap();
        assert_eq!(key.key_version, 42);
        assert_eq!(key.key_register_ts, None);
        assert_eq!(keys.load(42).unwrap().unwrap(), key);
        assert!(keys.load(1).unwrap().is_none());
        let (wire, extras) = handle.join().unwrap();
        assert_eq!(extras, 0);
        assert!(wire.target.starts_with("/reading/crypt/registerkey?"));
        assert!(wire.target.contains("device_id=12345&iid=67890"));
        assert_eq!(wire.body["keyver"], 1);
        let bytes = STANDARD
            .decode(wire.body["content"].as_str().unwrap())
            .unwrap();
        assert_eq!(bytes.len(), 48);
        assert!(bytes[..16].iter().all(u8::is_ascii_hexdigit));
        let raw = cbc::Decryptor::<aes::Aes128>::new_from_slices(&[7; 16], &bytes[..16])
            .unwrap()
            .decrypt_padded_vec_mut::<Pkcs7>(&bytes[16..])
            .unwrap();
        assert_eq!(raw, [0x39, 0x30, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(!format!("{:?}", WrappingKey::new([7; 16])).contains("7, 7"));
    }

    #[test]
    fn invalid_keys_and_business_failures_are_not_saved_or_replayed() {
        for (response, want) in [
            (
                json!({"code":23,"message":"SYNTHETIC_TOKEN","data":{}}),
                ApiError::Business { code: 23 },
            ),
            (
                json!({"code":0,"message":"ok","data":{"key":"invalid","keyver":42}}),
                ApiError::InvalidShape,
            ),
            (
                json!({"code":0,"message":"ok","data":{"key":"QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=","keyver":0}}),
                ApiError::InvalidShape,
            ),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let keys = KeyStore::new(temp.path(), &identity()).unwrap();
            let (origin, handle) = server(Some(response));
            let mut client = client(origin.clone(), origin);
            assert_eq!(
                keys.register(&mut client, &WrappingKey::new([7; 16]))
                    .unwrap_err(),
                IdentityError::Api(want)
            );
            assert_eq!(
                keys.register(&mut client, &WrappingKey::new([7; 16]))
                    .unwrap_err(),
                IdentityError::RegistrationPending
            );
            assert!(keys.load(42).unwrap().is_none());
            assert_eq!(handle.join().unwrap().1, 0);
        }
    }

    #[test]
    fn ambiguous_key_post_keeps_durable_intent_and_explicit_recovery_gate() {
        let temp = tempfile::tempdir().unwrap();
        let keys = KeyStore::new(temp.path(), &identity()).unwrap();
        let (origin, handle) = server(None);
        let mut client = client(origin.clone(), origin);
        assert_eq!(
            keys.register(&mut client, &WrappingKey::new([7; 16]))
                .unwrap_err(),
            IdentityError::Api(ApiError::Transport)
        );
        let reopened = KeyStore::new(temp.path(), &identity()).unwrap();
        assert_eq!(
            reopened
                .register(&mut client, &WrappingKey::new([7; 16]))
                .unwrap_err(),
            IdentityError::RegistrationPending
        );
        assert!(reopened.load(42).unwrap().is_none());
        assert_eq!(handle.join().unwrap().1, 0);
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_registration_is_rejected_before_network_or_intent() {
        use std::os::unix::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let store = IdentityStore::new(temp.path()).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(temp.path().join("store.lock"))
            .unwrap();
        fs2::FileExt::lock_exclusive(&lock).unwrap();
        let origin = Url::parse("http://127.0.0.1:1").unwrap();
        let mut client = client(origin.clone(), origin);
        assert_eq!(
            store.load_or_register(&mut client).unwrap_err(),
            IdentityError::Busy
        );
        assert!(!temp.path().join("registration-pending.json").exists());
    }
}

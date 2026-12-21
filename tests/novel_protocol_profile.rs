use hongguo_reader_demo::novel_protocol::{ProtocolError, RegistrationIdentity, profile::*};
fn initial() -> Profile {
    let input: serde_json::Value = serde_json::from_slice(include_bytes!(
        "fixtures/novel_protocol/registration-input.json"
    ))
    .unwrap();
    Profile {
        registration: serde_json::from_value::<RegistrationIdentity>(input["profile"].clone())
            .unwrap(),
        registered: None,
        cookies: GuestCookies::default(),
        key: None,
        pending: None,
    }
}
#[test]
fn truncated_key_responses_preserve_pending_across_reopen() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let store = ProfileStore::open(&root).ok().unwrap();
    store.save(&initial()).unwrap();
    store.begin_registration(RegistrationKind::Device).unwrap();
    store
        .finish_registration(
            RegistrationKind::Device,
            br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#,
        )
        .ok()
        .unwrap();
    store
        .begin_registration(RegistrationKind::ContentKey)
        .unwrap();
    for length in [0, 16, 32, 47, 80] {
        let payload = serde_json::to_vec(&serde_json::json!({
            "code": 0, "data": {"key": STANDARD.encode(vec![0u8; length]), "keyver": 7}
        }))
        .unwrap();
        assert_eq!(
            store
                .finish_registration(RegistrationKind::ContentKey, &payload)
                .err(),
            Some(ProtocolError::InvalidResponse)
        );
    }
    drop(store);
    let store = ProfileStore::open(&root).ok().unwrap();
    let profile = store.load().unwrap().unwrap();
    assert!(profile.key.is_none());
    assert!(profile.pending == Some(RegistrationKind::ContentKey));
}

#[test]
fn stale_public_save_cannot_erase_pending_or_complete_registration() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileStore::open(&dir.path().canonicalize().unwrap())
        .ok()
        .unwrap();
    let snapshot = initial();
    store.save(&snapshot).unwrap();
    store.begin_registration(RegistrationKind::Device).unwrap();
    assert_eq!(
        store.save(&snapshot).err(),
        Some(ProtocolError::PendingRegistration)
    );
    let mut snapshot = store.load().unwrap().unwrap();
    snapshot.pending = None;
    snapshot.registered = Some(hongguo_reader_demo::novel_protocol::RegisteredIdentity {
        device_id: "1234567890123456".into(),
        install_id: "2234567890123456".into(),
    });
    assert_eq!(
        store.save(&snapshot).err(),
        Some(ProtocolError::PendingRegistration)
    );
    drop(store);
    let store = ProfileStore::open(&dir.path().canonicalize().unwrap())
        .ok()
        .unwrap();
    let profile = store.load().unwrap().unwrap();
    assert!(profile.registered.is_none());
    assert!(profile.pending == Some(RegistrationKind::Device));
}
#[test]
fn profile_persists_pending_and_validated_registration_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileStore::open(&dir.path().canonicalize().unwrap())
        .ok()
        .unwrap();
    store.save(&initial()).unwrap();
    store.begin_registration(RegistrationKind::Device).unwrap();
    assert_eq!(
        store.begin_registration(RegistrationKind::Device).err(),
        Some(ProtocolError::PendingRegistration)
    );
    drop(store);
    let store = ProfileStore::open(&dir.path().canonicalize().unwrap())
        .ok()
        .unwrap();
    assert!(store.load().unwrap().unwrap().pending == Some(RegistrationKind::Device));
    assert_eq!(
        store
            .finish_registration(RegistrationKind::ContentKey, b"{}")
            .err(),
        Some(ProtocolError::PendingRegistration)
    );
    let p = store
        .finish_registration(
            RegistrationKind::Device,
            br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#,
        )
        .ok()
        .unwrap();
    assert!(p.pending.is_none());
    store
        .begin_registration(RegistrationKind::ContentKey)
        .unwrap();
    assert_eq!(
        store
            .finish_registration(RegistrationKind::ContentKey, b"PRIVATE_KEY_MARKER")
            .err(),
        Some(ProtocolError::InvalidResponse)
    );
    assert!(store.load().unwrap().unwrap().pending.is_some());
    let key = br#"{"code":0,"data":{"key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","keyver":7}}"#;
    let p = store
        .finish_registration(RegistrationKind::ContentKey, key)
        .ok()
        .unwrap();
    assert_eq!(p.key.as_ref().unwrap().key_version, 7);
    let mut bad = p.clone();
    bad.key.as_mut().unwrap().device_id = "999".into();
    assert_eq!(
        store.save(&bad).err(),
        Some(ProtocolError::IdentityMismatch)
    );
    let mut bad = p;
    bad.registered.as_mut().unwrap().device_id = "999".into();
    assert_eq!(
        store.save(&bad).err(),
        Some(ProtocolError::IdentityMismatch)
    );
}
#[test]
fn guest_cookies_keep_only_safe_guest_fields() {
    let c = GuestCookies::from_set_cookie(&[
        "ttreq=guest123; Path=/; HttpOnly".into(),
        "store-region=cn; Secure".into(),
        "store-region-src=did".into(),
        "sessionid=PRIVATE_ACCOUNT_MARKER".into(),
    ])
    .unwrap();
    assert_eq!(c.ttreq, "guest123");
    assert_eq!(c.store_region, "cn");
    assert_eq!(c.store_region_src, "did");
    assert!(
        !serde_json::to_string(&c)
            .unwrap()
            .contains("PRIVATE_ACCOUNT_MARKER")
    );
    assert_eq!(
        GuestCookies::from_set_cookie(&["ttreq=bad\r\nAuthorization: PRIVATE_MARKER".into()]).err(),
        Some(ProtocolError::InvalidResponse)
    );
}
#[test]
fn profile_lock_private_permissions_and_legacy_directory_guard() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileStore::open(&dir.path().canonicalize().unwrap())
        .ok()
        .unwrap();
    assert_eq!(
        ProfileStore::open(&dir.path().canonicalize().unwrap())
            .err()
            .map(|e| e.to_string()),
        Some(ProtocolError::Storage.to_string())
    );
    store.save(&initial()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(dir.path().join("novel-profile.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    drop(store);
    let legacy = tempfile::tempdir().unwrap();
    std::fs::write(legacy.path().join("identity.json"), b"PRIVATE_MARKER").unwrap();
    assert_eq!(
        ProfileStore::open(&legacy.path().canonicalize().unwrap())
            .err()
            .map(|e| e.to_string()),
        Some(ProtocolError::InvalidInput.to_string())
    );
}

#[test]
fn profile_rejects_unrelated_directories_and_symlinked_private_state() {
    let unrelated = tempfile::tempdir().unwrap();
    std::fs::write(unrelated.path().join("user-work.txt"), b"PRIVATE_MARKER").unwrap();
    assert_eq!(
        ProfileStore::open(&unrelated.path().canonicalize().unwrap()).err(),
        Some(ProtocolError::InvalidInput)
    );
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().unwrap();
        let store = ProfileStore::open(&dir.path().canonicalize().unwrap())
            .ok()
            .unwrap();
        std::os::unix::fs::symlink(
            unrelated.path().join("user-work.txt"),
            dir.path().join("novel-profile.json"),
        )
        .unwrap();
        let e = store.load().err().unwrap();
        assert_eq!(e, ProtocolError::Storage);
        assert!(!format!("{e:?} {e}").contains("PRIVATE_MARKER"));
        assert_eq!(
            std::fs::read(unrelated.path().join("user-work.txt")).unwrap(),
            b"PRIVATE_MARKER"
        );
    }
}

#[test]
fn content_key_registration_can_rotate_expired_key_without_changing_device_identity() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileStore::open(&dir.path().canonicalize().unwrap())
        .ok()
        .unwrap();
    store.save(&initial()).unwrap();
    store.begin_registration(RegistrationKind::Device).unwrap();
    store
        .finish_registration(
            RegistrationKind::Device,
            br#"{"device_id_str":"1234567890123456","install_id_str":"2234567890123456"}"#,
        )
        .ok()
        .unwrap();

    store
        .begin_registration(RegistrationKind::ContentKey)
        .unwrap();
    let first_key = br#"{"code":0,"data":{"key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","keyver":7}}"#;
    let first = store
        .finish_registration(RegistrationKind::ContentKey, first_key)
        .ok()
        .unwrap();
    assert_eq!(first.key.as_ref().unwrap().key_version, 7);

    // Device registration must still be rejected once registered.
    assert_eq!(
        store.begin_registration(RegistrationKind::Device).err(),
        Some(ProtocolError::IdentityMismatch)
    );

    // Rotating an expired content key must preserve device_id/install_id and update keyver.
    store
        .begin_registration(RegistrationKind::ContentKey)
        .expect("must allow content key rotation for already-registered device");
    let second_key = br#"{"code":0,"data":{"key":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","keyver":8}}"#;
    let rotated = store
        .finish_registration(RegistrationKind::ContentKey, second_key)
        .ok()
        .expect("must persist rotated content key");
    assert_eq!(
        rotated.registered.as_ref().unwrap().device_id,
        "1234567890123456"
    );
    assert_eq!(
        rotated.registered.as_ref().unwrap().install_id,
        "2234567890123456"
    );
    assert_eq!(rotated.key.as_ref().unwrap().key_version, 8);
    assert_eq!(
        rotated.key.as_ref().unwrap().device_id,
        "1234567890123456"
    );
}

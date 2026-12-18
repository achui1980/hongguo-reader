use super::{ProtocolError, RegisteredIdentity, RegistrationIdentity};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegistrationKind {
    Device,
    ContentKey,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct GuestCookies {
    pub ttreq: String,
    pub store_region: String,
    pub store_region_src: String,
}
impl GuestCookies {
    pub fn from_set_cookie(headers: &[String]) -> Result<Self, ProtocolError> {
        if headers.len() > 64 {
            return Err(ProtocolError::TooLarge);
        }
        let mut result = Self::default();
        for header in headers {
            if header.len() > 8192 {
                return Err(ProtocolError::TooLarge);
            }
            let Some((name, value)) = header.split(';').next().unwrap_or_default().split_once('=')
            else {
                continue;
            };
            let slot = match name.trim() {
                "ttreq" => &mut result.ttreq,
                "store-region" => &mut result.store_region,
                "store-region-src" => &mut result.store_region_src,
                _ => continue,
            };
            if !safe_cookie(value) {
                return Err(ProtocolError::InvalidResponse);
            }
            *slot = value.to_owned();
        }
        Ok(result)
    }
}
pub(crate) fn safe_cookie(value: &str) -> bool {
    value.len() <= 4096
        && value
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && !b";,\"\\".contains(&b))
}
#[derive(Clone, Serialize, Deserialize)]
pub struct KeyBinding {
    pub device_id: String,
    pub key_version: i64,
    pub response: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub registration: RegistrationIdentity,
    pub registered: Option<RegisteredIdentity>,
    pub cookies: GuestCookies,
    pub key: Option<KeyBinding>,
    pub pending: Option<RegistrationKind>,
}
pub struct ProfileStore {
    root: PathBuf,
    _lease: File,
}

impl Drop for ProfileStore {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self._lease);
    }
}
impl ProfileStore {
    pub fn open(root: &Path) -> Result<Self, ProtocolError> {
        if !root.is_absolute() {
            return Err(ProtocolError::InvalidInput);
        }
        for ancestor in root.ancestors() {
            if ancestor.join("identity.json").exists()
                || ancestor.join("runtime.json").exists()
                || ancestor.join("library.json").exists()
            {
                return Err(ProtocolError::InvalidInput);
            }
            if fs::symlink_metadata(ancestor).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(ProtocolError::Storage);
            }
        }
        fs::create_dir_all(root).map_err(|_| ProtocolError::Storage)?;
        for entry in fs::read_dir(root).map_err(|_| ProtocolError::Storage)? {
            let name = entry.map_err(|_| ProtocolError::Storage)?.file_name();
            let name = name.to_str().ok_or(ProtocolError::InvalidInput)?;
            if name != "novel.lock"
                && name != "novel-profile.json"
                && !(name.starts_with(".novel-") && name.ends_with(".tmp"))
            {
                return Err(ProtocolError::InvalidInput);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if fs::metadata(root)
                .map_err(|_| ProtocolError::Storage)?
                .uid()
                != unsafe { libc::geteuid() }
            {
                return Err(ProtocolError::Storage);
            }
            fs::set_permissions(root, fs::Permissions::from_mode(0o700))
                .map_err(|_| ProtocolError::Storage)?;
        }
        File::open(root)
            .and_then(|f| f.sync_all())
            .map_err(|_| ProtocolError::Storage)?;
        if let Some(parent) = root.parent() {
            File::open(parent)
                .and_then(|f| f.sync_all())
                .map_err(|_| ProtocolError::Storage)?;
        }
        let mut options = private_options();
        options.read(true).write(true).create(true);
        let lease = options
            .open(root.join("novel.lock"))
            .map_err(|_| ProtocolError::Storage)?;
        check_file(&lease)?;
        fs2::FileExt::try_lock_exclusive(&lease).map_err(|_| ProtocolError::Storage)?;
        Ok(Self {
            root: root.to_owned(),
            _lease: lease,
        })
    }
    pub fn load(&self) -> Result<Option<Profile>, ProtocolError> {
        let path = self.root.join("novel-profile.json");
        let mut options = private_options();
        options.read(true);
        let mut file = match options.open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(ProtocolError::Storage),
        };
        check_file(&file)?;
        if file.metadata().map_err(|_| ProtocolError::Storage)?.len() > 8 * 1024 * 1024 {
            return Err(ProtocolError::TooLarge);
        }
        let mut bytes = Vec::new();
        std::io::Read::by_ref(&mut file)
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ProtocolError::Storage)?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(ProtocolError::TooLarge);
        }
        let profile: Profile =
            serde_json::from_slice(&bytes).map_err(|_| ProtocolError::InvalidResponse)?;
        validate(&profile)?;
        Ok(Some(profile))
    }
    pub fn save(&self, profile: &Profile) -> Result<(), ProtocolError> {
        self.persist(profile, false)
    }
    fn persist(
        &self,
        profile: &Profile,
        registration_transition: bool,
    ) -> Result<(), ProtocolError> {
        validate(profile)?;
        if let Some(previous) = self.load()? {
            if serde_json::to_vec(&previous.registration).ok()
                != serde_json::to_vec(&profile.registration).ok()
            {
                return Err(ProtocolError::IdentityMismatch);
            }
            if !registration_transition {
                if previous.pending != profile.pending {
                    return Err(ProtocolError::PendingRegistration);
                }
                if serde_json::to_vec(&previous.registered).ok()
                    != serde_json::to_vec(&profile.registered).ok()
                    || serde_json::to_vec(&previous.key).ok()
                        != serde_json::to_vec(&profile.key).ok()
                {
                    return Err(ProtocolError::IdentityMismatch);
                }
            }
            if let Some(registered) = previous.registered {
                if !profile.registered.as_ref().is_some_and(|r| {
                    r.device_id == registered.device_id && r.install_id == registered.install_id
                }) {
                    return Err(ProtocolError::IdentityMismatch);
                }
            }
        } else if profile.pending.is_some() {
            return Err(ProtocolError::PendingRegistration);
        } else if profile.registered.is_some() || profile.key.is_some() {
            return Err(ProtocolError::IdentityMismatch);
        }
        let bytes = serde_json::to_vec(profile).map_err(|_| ProtocolError::Storage)?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(ProtocolError::TooLarge);
        }
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let temp = self.root.join(format!(
            ".novel-{}-{}.tmp",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = private_options();
        options.write(true).create_new(true);
        let mut file = options.open(&temp).map_err(|_| ProtocolError::Storage)?;
        let result = (|| {
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| ProtocolError::Storage)?;
            fs::rename(&temp, self.root.join("novel-profile.json"))
                .map_err(|_| ProtocolError::Storage)?;
            File::open(&self.root)
                .and_then(|f| f.sync_all())
                .map_err(|_| ProtocolError::Storage)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
    pub fn begin_registration(&self, kind: RegistrationKind) -> Result<(), ProtocolError> {
        let mut profile = self.load()?.ok_or(ProtocolError::InvalidInput)?;
        if profile.pending.is_some() {
            return Err(ProtocolError::PendingRegistration);
        }
        match kind {
            RegistrationKind::Device if profile.registered.is_some() => {
                return Err(ProtocolError::IdentityMismatch);
            }
            RegistrationKind::ContentKey
                if profile.registered.is_none() || profile.key.is_some() =>
            {
                return Err(ProtocolError::IdentityMismatch);
            }
            _ => (),
        }
        profile.pending = Some(kind);
        self.persist(&profile, true)
    }
    pub fn finish_registration(
        &self,
        kind: RegistrationKind,
        payload: &[u8],
    ) -> Result<Profile, ProtocolError> {
        self.finish_with_cookies(kind, payload, None)
    }
    pub(crate) fn finish_with_cookies(
        &self,
        kind: RegistrationKind,
        payload: &[u8],
        cookies: Option<GuestCookies>,
    ) -> Result<Profile, ProtocolError> {
        let mut profile = self.load()?.ok_or(ProtocolError::PendingRegistration)?;
        if profile.pending != Some(kind) {
            return Err(ProtocolError::PendingRegistration);
        }
        match kind {
            RegistrationKind::Device => {
                profile.registered = Some(super::registration::parse_registration(payload)?);
                if let Some(c) = cookies {
                    profile.cookies = c;
                }
            }
            RegistrationKind::ContentKey => {
                let device = &profile
                    .registered
                    .as_ref()
                    .ok_or(ProtocolError::IdentityMismatch)?
                    .device_id;
                profile.key = Some(parse_key_binding(device, payload)?);
            }
        }
        profile.pending = None;
        self.persist(&profile, true)?;
        Ok(profile)
    }
}
fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}
fn check_file(file: &File) -> Result<(), ProtocolError> {
    let metadata = file.metadata().map_err(|_| ProtocolError::Storage)?;
    if !metadata.is_file() {
        return Err(ProtocolError::Storage);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0
            || metadata.nlink() != 1
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            return Err(ProtocolError::Storage);
        }
    }
    Ok(())
}
fn validate(p: &Profile) -> Result<(), ProtocolError> {
    super::registration::bootstrap_plaintext(&p.registration, 200)?;
    for v in [
        &p.cookies.ttreq,
        &p.cookies.store_region,
        &p.cookies.store_region_src,
    ] {
        if !safe_cookie(v) {
            return Err(ProtocolError::InvalidResponse);
        }
    }
    if let Some(r) = &p.registered {
        if !super::client_id(&r.device_id) || !super::client_id(&r.install_id) {
            return Err(ProtocolError::IdentityMismatch);
        }
    }
    if let Some(k) = &p.key {
        if !p
            .registered
            .as_ref()
            .is_some_and(|r| r.device_id == k.device_id)
        {
            return Err(ProtocolError::IdentityMismatch);
        }
        if parse_key_binding(&k.device_id, &k.response)?.key_version != k.key_version {
            return Err(ProtocolError::KeyVersionMismatch);
        }
    }
    Ok(())
}
pub(crate) fn parse_key_binding(device_id: &str, raw: &[u8]) -> Result<KeyBinding, ProtocolError> {
    if raw.len() > 8 * 1024 * 1024 {
        return Err(ProtocolError::TooLarge);
    }
    #[derive(Deserialize)]
    struct Envelope {
        code: i64,
        data: Data,
    }
    #[derive(Deserialize)]
    struct Data {
        key: String,
        keyver: i64,
    }
    let e: Envelope = serde_json::from_slice(raw).map_err(|_| ProtocolError::InvalidResponse)?;
    if e.code != 0 {
        return Err(ProtocolError::Business(e.code));
    }
    if e.data.keyver <= 0
        || e.data.key.len() > 1024
        || STANDARD
            .decode(&e.data.key)
            // IV + PKCS7 ciphertext for a supported 16/24/32-byte AES key.
            .map_or(true, |k| !matches!(k.len(), 48 | 64))
    {
        return Err(ProtocolError::InvalidResponse);
    }
    Ok(KeyBinding {
        device_id: device_id.into(),
        key_version: e.data.keyver,
        response: raw.to_vec(),
    })
}

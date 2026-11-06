//! Private user-data persistence. Errors never retain paths, JSON, IDs or keys.
use crate::{
    api::{ApiClient, ApiError},
    model::{
        DeviceIdentity, DeviceRegisterRequest, InstallationHeader, KeyRegisterRequest,
        RegisteredKey,
    },
    signer::SignerConfig,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    error::Error,
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    Store(StoreError),
    Api(ApiError),
    RegistrationPending,
    Busy,
    Clock,
}
impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(e) => write!(f, "{e}"),
            Self::Api(e) => write!(f, "{e}"),
            Self::RegistrationPending => {
                f.write_str("registration outcome requires explicit recovery before retry")
            }
            Self::Busy => f.write_str("identity store is in use"),
            Self::Clock => f.write_str("system clock unavailable"),
        }
    }
}
impl Error for IdentityError {}
impl From<StoreError> for IdentityError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}
impl From<ApiError> for IdentityError {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}

/// M0 wrapping secret supplied by the caller from external configuration.
/// No built-in secret or actual observed key is stored in this repository.
pub struct WrappingKey([u8; 16]);
impl WrappingKey {
    pub fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
}
impl fmt::Debug for WrappingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WrappingKey [redacted]")
    }
}

fn now_ms() -> Result<u64, IdentityError> {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| IdentityError::Clock)?
        .as_millis();
    u64::try_from(ms).map_err(|_| IdentityError::Clock)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    Io,
    Corrupt,
    Invalid,
    UnsafePath,
    Unavailable,
}
impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Io => "private store I/O failed",
            Self::Corrupt => "private store is corrupt",
            Self::Invalid => "invalid private store value",
            Self::UnsafePath => "unsafe private store path",
            Self::Unavailable => "user application-support directory unavailable",
        })
    }
}
impl Error for StoreError {}

/// Path only; deliberately no Debug implementation.
pub struct IdentityStore {
    root: PathBuf,
}
pub struct KeyStore {
    root: PathBuf,
    identity: DeviceIdentity,
}

pub(crate) fn positive_id(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<u64>().is_ok_and(|id| id > 0)
}

pub(crate) fn validate_identity(id: &DeviceIdentity) -> Result<(), StoreError> {
    if !positive_id(&id.device_id)
        || !positive_id(&id.install_id)
        || [&id.cdid, &id.client_id, &id.open_id]
            .iter()
            .any(|s| s.trim().is_empty())
        || id.registered_at <= 0
    {
        return Err(StoreError::Invalid);
    }
    Ok(())
}

pub(crate) fn validate_key(key: &RegisteredKey) -> Result<(), StoreError> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    if key.key_version <= 0
        || !STANDARD
            .decode(&key.legacy_key)
            .is_ok_and(|bytes| bytes.len() >= 32 && bytes.len() % 16 == 0)
    {
        return Err(StoreError::Invalid);
    }
    Ok(())
}

impl IdentityStore {
    /// macOS application support; never falls back to the working directory.
    pub fn user_data() -> Result<Self, StoreError> {
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .ok_or(StoreError::Unavailable)?;
        let home = PathBuf::from(home);
        if !home.is_absolute() {
            return Err(StoreError::Unavailable);
        }
        Self::new(home.join("Library/Application Support/hongguo-reader-demo"))
    }

    /// Explicit directory for embedders/tests; do not use a repository directory.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, StoreError> {
        secure_dir(root.as_ref())?;
        Ok(Self {
            root: fs::canonicalize(root.as_ref()).map_err(|_| StoreError::Io)?,
        })
    }

    pub fn load(&self) -> Result<Option<DeviceIdentity>, StoreError> {
        let value: Option<DeviceIdentity> = read_json(&self.root.join("identity.json"))?;
        if let Some(id) = &value {
            validate_identity(id).map_err(|_| StoreError::Corrupt)?;
        }
        Ok(value)
    }

    pub fn save(&self, identity: &DeviceIdentity) -> Result<(), StoreError> {
        validate_identity(identity)?;
        write_json(&self.root.join("identity.json"), identity)
    }

    /// Call BEFORE Signer::start. A fresh registration requires dropping the
    /// bootstrap ApiClient, calling this again and starting a new signer/client.
    /// Java reads its environment once; JSONL has no identity-update operation.
    pub fn configure_signer(
        &self,
        config: &mut SignerConfig,
    ) -> Result<Option<DeviceIdentity>, StoreError> {
        let id = self.load()?;
        let state = match &id {
            Some(id) => self
                .root
                .join("signer")
                .join(format!("{}-{}", id.device_id, id.install_id)),
            None => self.root.join("signer/bootstrap"),
        };
        secure_dir(&self.root.join("signer"))?;
        secure_dir(&state)?;
        config.env.insert(
            "HG_DEVICE_ID".into(),
            id.as_ref().map_or("", |id| id.device_id.as_str()).into(),
        );
        config.env.insert(
            "HG_INSTALL_ID".into(),
            id.as_ref().map_or("", |id| id.install_id.as_str()).into(),
        );
        config
            .env
            .insert("HG_SIGNER_STATE_DIR".into(), state.into_os_string());
        Ok(id)
    }

    pub fn load_or_register(
        &self,
        client: &mut ApiClient,
    ) -> Result<DeviceIdentity, IdentityError> {
        let _lock = lock(&self.root)?;
        if let Some(id) = self.load()? {
            return Ok(id);
        }
        let pending = self.root.join("registration-pending.json");
        if safe_metadata(&pending)?.is_some() {
            return Err(IdentityError::RegistrationPending);
        }
        let ms = now_ms()?;
        let body = DeviceRegisterRequest {
            header: InstallationHeader {
                aid: 8662,
                app_name: "novelread",
                package: "com.phoenix.read",
                app_version: "7.4.3.32",
                version_code: 74332,
                manifest_version_code: 74332,
                update_version_code: 74332,
                channel: "huawei_8662_64",
                os: "Android",
                os_version: "14",
                os_api: 34,
                device_model: "sdk_gphone64_arm64",
                device_brand: "google",
                device_manufacturer: "Google",
                cpu_abi: "arm64-v8a",
                density_dpi: 420,
                display_density: "hdpi",
                resolution: "2400x1080",
                language: "en",
                timezone: 8,
                access: "wifi",
                cdid: uuid::Uuid::new_v4().to_string(),
                clientudid: uuid::Uuid::new_v4().to_string(),
                openudid: uuid::Uuid::new_v4().simple().to_string()[..16].to_owned(),
            },
            magic_tag: "ss_app_log",
            generated_at_ms: ms,
        };
        // Durable intent before POST prevents automatic duplicate registration
        // across crashes, ambiguous transport failure, or failed persistence.
        write_json(&pending, &body)?;
        let response = client.register_device(&body, &uuid::Uuid::new_v4().to_string())?;
        let id = DeviceIdentity {
            device_id: response.device_id_str,
            install_id: response.install_id_str,
            cdid: body.header.cdid,
            client_id: body.header.clientudid,
            open_id: body.header.openudid,
            registered_at: i64::try_from(ms / 1000).map_err(|_| IdentityError::Clock)?,
        };
        self.save(&id)?;
        fs::remove_file(pending).map_err(|_| StoreError::Io)?;
        File::open(&self.root)
            .and_then(|f| f.sync_all())
            .map_err(|_| StoreError::Io)?;
        Ok(id)
    }
}

impl KeyStore {
    /// Both DID and IID own the cache, preventing key reuse after identity reset.
    pub fn new(root: impl AsRef<Path>, identity: &DeviceIdentity) -> Result<Self, StoreError> {
        validate_identity(identity)?;
        secure_dir(root.as_ref())?;
        let keys = fs::canonicalize(root.as_ref())
            .map_err(|_| StoreError::Io)?
            .join("keys");
        secure_dir(&keys)?;
        let root = keys.join(format!("{}-{}", identity.device_id, identity.install_id));
        secure_dir(&root)?;
        Ok(Self {
            root,
            identity: identity.clone(),
        })
    }
    pub fn load(&self, key_version: i64) -> Result<Option<RegisteredKey>, StoreError> {
        if key_version <= 0 {
            return Err(StoreError::Invalid);
        }
        let value: Option<RegisteredKey> =
            read_json(&self.root.join(format!("{key_version}.json")))?;
        if let Some(key) = &value {
            validate_key(key).map_err(|_| StoreError::Corrupt)?;
            if key.key_version != key_version {
                return Err(StoreError::Corrupt);
            }
        }
        Ok(value)
    }
    pub fn save(&self, key: &RegisteredKey) -> Result<(), StoreError> {
        validate_key(key)?;
        write_json(&self.root.join(format!("{}.json", key.key_version)), key)
    }

    /// Explicit registration only; no automatic retry or cache-miss registration.
    /// A durable pending marker prevents another POST after an ambiguous result.
    pub fn register(
        &self,
        client: &mut ApiClient,
        wrapping: &WrappingKey,
    ) -> Result<RegisteredKey, IdentityError> {
        use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
        use base64::{Engine, engine::general_purpose::STANDARD};
        let _lock = lock(&self.root)?;
        let pending = self.root.join("registration-pending.json");
        if safe_metadata(&pending)?.is_some() {
            return Err(IdentityError::RegistrationPending);
        }
        let ticket = now_ms()?;
        let did = self
            .identity
            .device_id
            .parse::<u64>()
            .map_err(|_| StoreError::Invalid)?;
        let mut raw = [0u8; 16];
        raw[..8].copy_from_slice(&did.to_le_bytes());
        // M0 uses sixteen ASCII lowercase hex characters as IV, not raw UUID bytes.
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|_| StoreError::Unavailable)?;
        let mut iv_bytes = [0u8; 16];
        for (index, byte) in random.into_iter().enumerate() {
            iv_bytes[index * 2] = b"0123456789abcdef"[(byte >> 4) as usize];
            iv_bytes[index * 2 + 1] = b"0123456789abcdef"[(byte & 15) as usize];
        }
        let iv = &iv_bytes;
        let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(&wrapping.0, iv)
            .map_err(|_| StoreError::Invalid)?;
        let encrypted = cipher.encrypt_padded_vec_mut::<Pkcs7>(&raw);
        let mut content = iv.to_vec();
        content.extend_from_slice(&encrypted);
        let body = KeyRegisterRequest {
            content: STANDARD.encode(content),
            keyver: 1,
        };
        // No sensitive wrapped body is needed for recovery; record intent only.
        write_json(&pending, &true)?;
        let key = client.register_key(&self.identity, &body, ticket)?;
        self.save(&key)?;
        fs::remove_file(pending).map_err(|_| StoreError::Io)?;
        File::open(&self.root)
            .and_then(|f| f.sync_all())
            .map_err(|_| StoreError::Io)?;
        Ok(key)
    }
}

fn lock(root: &Path) -> Result<File, IdentityError> {
    check_tree(root)?;
    let path = root.join("store.lock");
    if safe_metadata(&path)?.is_some_and(|m| !m.is_file()) {
        return Err(StoreError::UnsafePath.into());
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| StoreError::Io)?;
    check_file(&file)?;
    fs2::FileExt::try_lock_exclusive(&file).map_err(|_| IdentityError::Busy)?;
    Ok(file)
}

fn safe_metadata(path: &Path) -> Result<Option<fs::Metadata>, StoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(StoreError::UnsafePath),
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(StoreError::Io),
    }
}

fn private_dir(path: &Path) -> Result<(), StoreError> {
    if let Some(meta) = safe_metadata(path)? {
        if !meta.is_dir() {
            return Err(StoreError::UnsafePath);
        }
    } else {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            private_dir(parent)?;
        }
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return private_dir(path);
            }
            Err(_) => return Err(StoreError::Io),
        }
    }
    // Only directories belonging to the store are chmodded by callers below;
    // existing ancestors must not have their permissions changed.
    Ok(())
}

fn secure_dir(path: &Path) -> Result<(), StoreError> {
    private_dir(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if fs::metadata(path).map_err(|_| StoreError::Io)?.uid() != unsafe { libc::geteuid() } {
            return Err(StoreError::UnsafePath);
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|_| StoreError::Io)?;
    }
    Ok(())
}

fn check_tree(path: &Path) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        check_tree(parent)?;
    }
    if !safe_metadata(path)?.is_some_and(|meta| meta.is_dir()) {
        return Err(StoreError::UnsafePath);
    }
    Ok(())
}

fn open_private(path: &Path) -> Result<File, StoreError> {
    if safe_metadata(path)?.is_some_and(|m| !m.is_file()) {
        return Err(StoreError::UnsafePath);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| StoreError::Io)?;
    check_file(&file)?;
    Ok(file)
}

fn check_file(file: &File) -> Result<(), StoreError> {
    let meta = file.metadata().map_err(|_| StoreError::Io)?;
    if !meta.is_file() {
        return Err(StoreError::UnsafePath);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o077 != 0 || meta.uid() != unsafe { libc::geteuid() } || meta.nlink() != 1
        {
            return Err(StoreError::UnsafePath);
        }
    }
    Ok(())
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, StoreError> {
    check_tree(path.parent().ok_or(StoreError::UnsafePath)?)?;
    if safe_metadata(path)?.is_none() {
        return Ok(None);
    }
    let file = open_private(path)?;
    let mut bytes = Vec::new();
    file.take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| StoreError::Io)?;
    if bytes.len() > 65536 {
        return Err(StoreError::Corrupt);
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| StoreError::Corrupt)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    check_tree(path.parent().ok_or(StoreError::UnsafePath)?)?;
    if safe_metadata(path)?.is_some() {
        check_file(&open_private(path)?)?;
    }
    let parent = path.parent().ok_or(StoreError::UnsafePath)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| StoreError::Io)?;
    serde_json::to_writer(&mut temp, value).map_err(|_| StoreError::Invalid)?;
    temp.flush().map_err(|_| StoreError::Io)?;
    if temp.as_file().metadata().map_err(|_| StoreError::Io)?.len() > 65536 {
        return Err(StoreError::Invalid);
    }
    temp.as_file().sync_all().map_err(|_| StoreError::Io)?;
    temp.persist(path).map_err(|_| StoreError::Io)?;
    File::open(parent)
        .and_then(|f| f.sync_all())
        .map_err(|_| StoreError::Io)
}

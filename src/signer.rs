//! Bounded, synchronous JSONL bridge. Child output is untrusted and never logged.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    fmt,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
    time::Duration,
};

pub use http::HeaderMap;
use http::{HeaderName, HeaderValue};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, MapAccess, Visitor},
};

#[path = "signer_resources.rs"]
mod resources;

pub type Result<T> = std::result::Result<T, SignerError>;

/// No Debug implementation: arguments/environment may contain runtime secrets.
pub struct SignerConfig {
    pub program: OsString,
    pub args: Vec<OsString>,
    /// Explicit overrides on the inherited environment (including external asset paths).
    pub env: BTreeMap<OsString, OsString>,
    /// Covers pipe write, lazy Java/native initialization, and complete response read.
    pub request_timeout: Duration,
    pub max_request_bytes: usize,
    pub max_response_bytes: usize,
    /// Retain at most this many stderr bytes while continuously draining the pipe.
    pub max_stderr_bytes: usize,
}

impl Default for SignerConfig {
    fn default() -> Self {
        Self {
            program: "java".into(),
            args: vec![
                "-jar".into(),
                "sidecar/target/signer-sidecar-0.1.0.jar".into(),
            ],
            env: BTreeMap::new(),
            request_timeout: Duration::from_secs(30),
            max_request_bytes: 256 * 1024,
            max_response_bytes: 256 * 1024,
            max_stderr_bytes: 16 * 1024,
        }
    }
}

#[cfg(target_os = "macos")]
fn macos_signer_program(config: &SignerConfig) -> OsString {
    use std::{ffi::OsStr, os::unix::fs::PermissionsExt, path::Path};

    if config.program != "java" {
        return config.program.clone();
    }
    let environment = |key: &str| {
        config
            .env
            .get(OsStr::new(key))
            .cloned()
            .or_else(|| std::env::var_os(key))
            .filter(|value| !value.is_empty())
    };
    let executable = |path: &Path| {
        path.metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    };
    if let Some(path) = environment("PATH") {
        for directory in std::env::split_paths(&path) {
            let java = directory.join("java");
            // Finder sees Apple's launcher stub, not shell-managed JDKs.
            if executable(&java)
                && !java
                    .canonicalize()
                    .is_ok_and(|path| path == Path::new("/usr/bin/java"))
            {
                return java.into_os_string();
            }
        }
    }
    if let Some(home) = environment("JAVA_HOME") {
        let java = Path::new(&home).join("bin/java");
        if executable(&java) {
            return java.into_os_string();
        }
    }
    let sdkman = environment("SDKMAN_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| environment("HOME").map(|home| Path::new(&home).join(".sdkman")));
    if let Some(sdkman) = sdkman {
        let java = sdkman.join("candidates/java/current/bin/java");
        if executable(&java) {
            return java.into_os_string();
        }
    }
    // Keep the system launcher for JDKs registered with macOS.
    config.program.clone()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignerError {
    Config,
    StateBusy,
    Spawn,
    Input,
    RequestTooLarge,
    ResponseTooLarge,
    Io,
    Eof,
    Protocol,
    IdMismatch,
    Timeout,
    Closed,
    Init,
    Sign,
}

impl fmt::Display for SignerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Config => "invalid signer configuration",
            Self::StateBusy => "signer state directory is already in use",
            Self::Spawn => "could not start signer process",
            Self::Input => "headers cannot be represented by signer protocol",
            Self::RequestTooLarge => "signer request exceeds byte limit",
            Self::ResponseTooLarge => "signer response exceeds byte limit",
            Self::Io => "signer pipe failure",
            Self::Eof => "signer closed its response stream",
            Self::Protocol => "invalid signer response",
            Self::IdMismatch => "signer response ID mismatch",
            Self::Timeout => "signer request deadline exceeded",
            Self::Closed => "signer process is closed",
            Self::Init => "signer native initialization failed",
            Self::Sign => "signer native signing failed",
        })
    }
}
impl Error for SignerError {}

#[derive(Serialize)]
struct Request<'a> {
    id: String,
    url: &'a str,
    headers: BTreeMap<&'a str, &'a str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    id: String,
    headers: Option<UniqueHeaders>,
    error: Option<RemoteError>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteError {
    kind: String,
    // Validate shape, but never retain or surface the untrusted message.
    #[serde(rename = "message")]
    _message: String,
}

struct UniqueHeaders(HeaderMap);
impl<'de> Deserialize<'de> for UniqueHeaders {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct HeadersVisitor;
        impl<'de> Visitor<'de> for HeadersVisitor {
            type Value = UniqueHeaders;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("unique string HTTP headers")
            }
            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut headers = HeaderMap::new();
                while let Some((name, value)) = map.next_entry::<String, String>()? {
                    let name = HeaderName::from_bytes(name.as_bytes())
                        .map_err(|_| de::Error::custom("header"))?;
                    let value =
                        HeaderValue::from_str(&value).map_err(|_| de::Error::custom("header"))?;
                    if headers.contains_key(&name) {
                        return Err(de::Error::custom("duplicate header"));
                    }
                    headers
                        .try_insert(name, value)
                        .map_err(|_| de::Error::custom("header limit"))?;
                }
                Ok(UniqueHeaders(headers))
            }
        }
        deserializer.deserialize_map(HeadersVisitor)
    }
}

struct Job {
    bytes: Vec<u8>,
    reply: SyncSender<Result<Vec<u8>>>,
}

/// Owns one persistent child. Any remote/transport failure poisons and reaps it.
pub struct Signer {
    child: Child,
    jobs: Option<SyncSender<Job>>,
    worker: Option<JoinHandle<()>>,
    stderr: Option<JoinHandle<()>>,
    config: SignerConfig,
    next_id: u64,
    startup_identity: Option<(String, String)>,
    // Drop releases the lease only after Drop::stop has killed/reaped the child.
    _state_lease: Option<crate::identity::StoreLease>,
}

fn read_line(reader: &mut impl BufRead, limit: usize) -> Result<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let chunk = reader.fill_buf().map_err(|_| SignerError::Io)?;
        if chunk.is_empty() {
            return Err(SignerError::Eof);
        }
        let newline = chunk.iter().position(|byte| *byte == b'\n');
        let count = newline.map_or(chunk.len(), |index| index + 1);
        if count > limit.saturating_sub(line.len()) {
            return Err(SignerError::ResponseTooLarge);
        }
        line.extend_from_slice(&chunk[..count]);
        reader.consume(count);
        if newline.is_some() {
            return Ok(line);
        }
    }
}

impl Signer {
    /// Starts the process. The wire protocol has no ready frame: initialization
    /// is confirmed only by the first correlated sign response, under its deadline.
    pub fn start(mut config: SignerConfig) -> Result<Signer> {
        let executable = std::env::current_exe().map_err(|_| SignerError::Config)?;
        resources::apply(&mut config, &executable)?;
        if config.request_timeout.is_zero()
            || config.max_request_bytes == 0
            || config.max_response_bytes == 0
            || config.max_request_bytes > 16 * 1024 * 1024
            || config.max_response_bytes > 16 * 1024 * 1024
            || config.max_stderr_bytes > 1024 * 1024
        {
            return Err(SignerError::Config);
        }
        #[cfg(target_os = "macos")]
        let program = macos_signer_program(&config);
        #[cfg(not(target_os = "macos"))]
        let program = config.program.clone();
        let mut command = Command::new(program);
        // Freeze exactly the identity environment delivered to this child,
        // including inherited values. Later config/env changes cannot rebind it.
        let device = config
            .env
            .get(std::ffi::OsStr::new("HG_DEVICE_ID"))
            .cloned()
            .or_else(|| std::env::var_os("HG_DEVICE_ID"))
            .unwrap_or_default();
        let install = config
            .env
            .get(std::ffi::OsStr::new("HG_INSTALL_ID"))
            .cloned()
            .or_else(|| std::env::var_os("HG_INSTALL_ID"))
            .unwrap_or_default();
        let startup_identity = device
            .to_str()
            .zip(install.to_str())
            .filter(|(did, iid)| {
                crate::identity::positive_id(did) && crate::identity::positive_id(iid)
            })
            .map(|(did, iid)| (did.to_owned(), iid.to_owned()));
        let state = config
            .env
            .get(std::ffi::OsStr::new("HG_SIGNER_STATE_DIR"))
            .cloned()
            .or_else(|| std::env::var_os("HG_SIGNER_STATE_DIR"));
        let state_lease = state
            .as_ref()
            .map(|path| {
                crate::identity::lock(std::path::Path::new(path)).map_err(|error| match error {
                    crate::identity::IdentityError::Busy => SignerError::StateBusy,
                    _ => SignerError::Config,
                })
            })
            .transpose()?;
        command
            .args(&config.args)
            .envs(&config.env)
            .env("HG_DEVICE_ID", device)
            .env("HG_INSTALL_ID", install)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(state) = state {
            command.env("HG_SIGNER_STATE_DIR", state);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|_| SignerError::Spawn)?;
        let mut stdin = child.stdin.take().ok_or(SignerError::Spawn)?;
        let stdout = child.stdout.take().ok_or(SignerError::Spawn)?;
        let mut stderr = child.stderr.take().ok_or(SignerError::Spawn)?;
        let response_limit = config.max_response_bytes;
        let stderr_limit = config.max_stderr_bytes;
        let (sender, jobs): (SyncSender<Job>, Receiver<Job>) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(job) = jobs.recv() {
                let result = stdin
                    .write_all(&job.bytes)
                    .and_then(|_| stdin.flush())
                    .map_err(|_| SignerError::Io)
                    .and_then(|_| read_line(&mut reader, response_limit));
                let failed = result.is_err();
                let _ = job.reply.send(result);
                if failed {
                    break;
                }
            }
        });
        let stderr = thread::spawn(move || {
            let mut retained = Vec::new();
            let mut chunk = [0; 4096];
            while let Ok(count) = stderr.read(&mut chunk) {
                if count == 0 {
                    break;
                }
                let keep = count.min(stderr_limit.saturating_sub(retained.len()));
                retained.extend_from_slice(&chunk[..keep]);
            }
            // Deliberately never expose diagnostics: native dependencies may leak values.
        });
        Ok(Self {
            child,
            jobs: Some(sender),
            worker: Some(worker),
            stderr: Some(stderr),
            config,
            next_id: 0,
            startup_identity,
            _state_lease: state_lease,
        })
    }

    pub(crate) fn matches_identity(&self, device: &str, install: &str) -> bool {
        self.startup_identity
            .as_ref()
            .is_some_and(|(did, iid)| did == device && iid == install)
    }

    pub fn sign(&mut self, url: &str, headers: &HeaderMap) -> Result<HeaderMap> {
        if self.jobs.is_none() {
            return Err(SignerError::Closed);
        }
        let mut size = url.len();
        let mut wire_headers = BTreeMap::new();
        for (name, value) in headers {
            if headers.get_all(name).iter().count() != 1 {
                return Err(SignerError::Input);
            }
            let value = value.to_str().map_err(|_| SignerError::Input)?;
            size = size
                .saturating_add(name.as_str().len())
                .saturating_add(value.len());
            wire_headers.insert(name.as_str(), value);
        }
        if size > self.config.max_request_bytes {
            return Err(SignerError::RequestTooLarge);
        }
        self.next_id = self.next_id.checked_add(1).ok_or(SignerError::Closed)?;
        let id = self.next_id.to_string();
        let request = Request {
            id: id.clone(),
            url,
            headers: wire_headers,
        };
        let mut bytes = serde_json::to_vec(&request).map_err(|_| SignerError::Input)?;
        bytes.push(b'\n');
        if bytes.len() > self.config.max_request_bytes {
            return Err(SignerError::RequestTooLarge);
        }
        let result = self.exchange(bytes).and_then(|line| {
            let response: Response =
                serde_json::from_slice(&line).map_err(|_| SignerError::Protocol)?;
            if response.id != id {
                return Err(SignerError::IdMismatch);
            }
            match (response.headers, response.error) {
                (Some(headers), None) if !headers.0.is_empty() => Ok(headers.0),
                (None, Some(error)) => Err(match error.kind.as_str() {
                    "init" => SignerError::Init,
                    "sign" => SignerError::Sign,
                    _ => SignerError::Protocol,
                }),
                _ => Err(SignerError::Protocol),
            }
        });
        if result.is_err() {
            self.stop();
        }
        result
    }

    fn exchange(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let (reply, response) = mpsc::sync_channel(1);
        self.jobs
            .as_ref()
            .ok_or(SignerError::Closed)?
            .send(Job { bytes, reply })
            .map_err(|_| SignerError::Closed)?;
        response
            .recv_timeout(self.config.request_timeout)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => SignerError::Timeout,
                mpsc::RecvTimeoutError::Disconnected => SignerError::Eof,
            })?
    }

    fn stop(&mut self) {
        if self.jobs.take().is_none() {
            return;
        }
        #[cfg(unix)]
        unsafe {
            // The child is group leader; kill inherited pipe holders before joining.
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(stderr) = self.stderr.take() {
            let _ = stderr.join();
        }
    }
}

impl Drop for Signer {
    fn drop(&mut self) {
        self.stop();
    }
}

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

pub type Result<T> = std::result::Result<T, SignerError>;

/// No Debug implementation: arguments/environment may contain runtime secrets.
pub struct SignerConfig {
    pub program: OsString,
    pub args: Vec<OsString>,
    /// Explicit overrides on the inherited environment (including external asset paths).
    pub env: BTreeMap<OsString, OsString>,
    /// Covers pipe write, lazy child initialization, and complete response read.
    pub request_timeout: Duration,
    pub max_request_bytes: usize,
    pub max_response_bytes: usize,
    /// Retain at most this many stderr bytes while continuously draining the pipe.
    pub max_stderr_bytes: usize,
}

impl Default for SignerConfig {
    fn default() -> Self {
        Self {
            program: OsString::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            request_timeout: Duration::from_secs(30),
            max_request_bytes: 256 * 1024,
            max_response_bytes: 256 * 1024,
            max_stderr_bytes: 16 * 1024,
        }
    }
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

fn build_command(
    program: &std::ffi::OsStr,
    config: &SignerConfig,
    device: &std::ffi::OsStr,
    install: &std::ffi::OsStr,
    state: Option<&std::ffi::OsStr>,
) -> Command {
    let mut command = Command::new(program);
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
    command
}

fn spawn_with_python_fallback<T>(
    program: &std::ffi::OsStr,
    is_windows: bool,
    mut spawn: impl FnMut(&std::ffi::OsStr) -> std::io::Result<T>,
) -> Result<T> {
    match spawn(program) {
        Ok(child) => Ok(child),
        Err(error)
            if is_windows
                && error.kind() == std::io::ErrorKind::NotFound
                && program == std::ffi::OsStr::new("python3") =>
        {
            spawn(std::ffi::OsStr::new("python")).map_err(|_| SignerError::Spawn)
        }
        Err(_) => Err(SignerError::Spawn),
    }
}

impl Signer {
    /// Starts the process. The wire protocol has no ready frame: initialization
    /// is confirmed only by the first correlated sign response, under its deadline.
    pub fn start(config: SignerConfig) -> Result<Signer> {
        if config.program.is_empty()
            || config.request_timeout.is_zero()
            || config.max_request_bytes == 0
            || config.max_response_bytes == 0
            || config.max_request_bytes > 16 * 1024 * 1024
            || config.max_response_bytes > 16 * 1024 * 1024
            || config.max_stderr_bytes > 1024 * 1024
        {
            return Err(SignerError::Config);
        }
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
        let is_windows = {
            #[cfg(windows)]
            {
                true
            }
            #[cfg(not(windows))]
            {
                false
            }
        };
        let mut child = spawn_with_python_fallback(&config.program, is_windows, |program| {
            build_command(program, &config, &device, &install, state.as_deref()).spawn()
        })?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::io::{Error as IoError, ErrorKind};

    #[test]
    fn windows_python3_not_found_retries_with_python_only_when_applicable() {
        let mut calls = Vec::new();
        let outcome = spawn_with_python_fallback(OsStr::new("python3"), true, |program| {
            calls.push(program.to_string_lossy().into_owned());
            if program == OsStr::new("python3") {
                Err(IoError::new(ErrorKind::NotFound, "missing python3"))
            } else {
                Ok(42usize)
            }
        });
        assert_eq!(outcome, Ok(42));
        assert_eq!(calls, vec!["python3", "python"]);

        let mut non_windows_calls = Vec::new();
        let outcome = spawn_with_python_fallback(OsStr::new("python3"), false, |program| {
            non_windows_calls.push(program.to_string_lossy().into_owned());
            Err::<usize, _>(IoError::new(ErrorKind::NotFound, "missing python3"))
        });
        assert_eq!(outcome, Err(SignerError::Spawn));
        assert_eq!(non_windows_calls, vec!["python3"]);

        let mut other_program_calls = Vec::new();
        let outcome = spawn_with_python_fallback(OsStr::new("other"), true, |program| {
            other_program_calls.push(program.to_string_lossy().into_owned());
            Err::<usize, _>(IoError::new(ErrorKind::NotFound, "missing other"))
        });
        assert_eq!(outcome, Err(SignerError::Spawn));
        assert_eq!(other_program_calls, vec!["other"]);

        let mut permission_calls = Vec::new();
        let outcome = spawn_with_python_fallback(OsStr::new("python3"), true, |program| {
            permission_calls.push(program.to_string_lossy().into_owned());
            Err::<usize, _>(IoError::new(ErrorKind::PermissionDenied, "denied"))
        });
        assert_eq!(outcome, Err(SignerError::Spawn));
        assert_eq!(permission_calls, vec!["python3"]);
    }
}

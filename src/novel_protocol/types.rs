use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub model: String,
    pub brand: String,
    pub channel: String,
    pub os_api: u32,
    pub os_version: String,
    pub build: String,
    pub resolution: String,
    pub dpi: u32,
    #[serde(default)]
    pub pad: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RegistrationIdentity {
    pub cdid: String,
    pub openudid: String,
    pub clientudid: String,
    pub oaid: String,
    pub req_id: String,
    pub device: DeviceProfile,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RegisteredIdentity {
    pub device_id: String,
    pub install_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    InvalidInput,
    InvalidResponse,
    Business(i64),
    EmptyResponse,
    TooLarge,
    Timeout,
    Transport,
    Http(u16),
    PendingRegistration,
    IdentityMismatch,
    KeyRegistrationRequired,
    KeyVersionMismatch,
    UnsupportedSignatureVariant,
    Storage,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidInput => "invalid novel protocol input",
            Self::InvalidResponse => "invalid novel protocol response",
            Self::Business(_) => "novel service rejected the request",
            Self::EmptyResponse => "novel service returned an empty response",
            Self::TooLarge => "novel protocol payload exceeds the size limit",
            Self::Timeout => "novel protocol request timed out",
            Self::Transport => "novel protocol transport failed",
            Self::Http(_) => "novel protocol HTTP request was rejected",
            Self::PendingRegistration => "novel registration requires explicit recovery",
            Self::IdentityMismatch => "novel identity does not match the stored state",
            Self::KeyRegistrationRequired => "novel content key registration is required",
            Self::KeyVersionMismatch => "novel content key version does not match",
            Self::UnsupportedSignatureVariant => "unsupported novel signature variant",
            Self::Storage => "novel protocol state is unavailable",
        })
    }
}

impl Error for ProtocolError {}

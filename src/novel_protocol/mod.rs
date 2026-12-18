//! Pure Rust novel retrieval protocol, isolated from the existing reader backend.
//!
//! Ported against openhongguo b6504425279a0a22714649d38e53825459f78063.

pub mod profile;
pub mod query;
pub mod registration;
pub mod reader;
pub mod signing;
pub mod transport;
pub mod types;

pub use types::{DeviceProfile, ProtocolError, RegisteredIdentity, RegistrationIdentity};

pub(crate) fn client_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 25
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|v| v > 0)
}
pub mod client;

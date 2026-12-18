//! Adapt the new protocol's ciphertext to the existing, bounded decoder.
use super::{ProtocolError, client::EncryptedChapter, profile::KeyBinding};
use crate::{
    crypto::{self, CryptoError},
    identity::WrappingKey,
    model::{KeyRegisterResponse, RegisteredKey},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderError {
    Protocol(ProtocolError),
    Crypto(CryptoError),
}

pub fn decode_chapter(
    chapter: &EncryptedChapter,
    binding: &KeyBinding,
    wrapping: &WrappingKey,
) -> Result<String, ReaderError> {
    if chapter.key_version != binding.key_version {
        return Err(ReaderError::Protocol(ProtocolError::KeyVersionMismatch));
    }
    if chapter.crypt_status != 0 || !matches!(chapter.compress_status, 0 | 1) {
        return Err(ReaderError::Protocol(ProtocolError::InvalidResponse));
    }
    if binding.response.len() > 8 * 1024 * 1024 {
        return Err(ReaderError::Protocol(ProtocolError::TooLarge));
    }
    #[derive(serde::Deserialize)]
    struct Envelope {
        code: i64,
        data: KeyRegisterResponse,
    }
    let envelope: Envelope = serde_json::from_slice(&binding.response)
        .map_err(|_| ReaderError::Protocol(ProtocolError::InvalidResponse))?;
    if envelope.code != 0 {
        return Err(ReaderError::Protocol(ProtocolError::Business(
            envelope.code,
        )));
    }
    let response = envelope.data;
    if response.keyver != binding.key_version {
        return Err(ReaderError::Protocol(ProtocolError::KeyVersionMismatch));
    }
    let registered = RegisteredKey {
        legacy_key: response.key,
        key_version: response.keyver,
        key_register_ts: None,
    };
    let key = crypto::unwrap_legacy_key(&registered, wrapping).map_err(ReaderError::Crypto)?;
    let html = crypto::decrypt_chapter(&chapter.content, &key, chapter.compress_status == 1)
        .map_err(ReaderError::Crypto)?;
    let text = crypto::html_to_readable(&html).map_err(ReaderError::Crypto)?;
    if text.trim().is_empty() {
        return Err(ReaderError::Protocol(ProtocolError::InvalidResponse));
    }
    Ok(text)
}

//! Offline legacy CBC pipeline. CBC is unauthenticated: successful padding is
//! not proof of key correctness or authenticity. No input-bearing diagnostics.
use std::{cell::RefCell, error::Error, fmt, io::Read};

use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use base64::{Engine, engine::general_purpose::STANDARD};
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    states::RawKind,
};
use zeroize::Zeroizing;

use crate::{identity::WrappingKey, model::RegisteredKey};

pub const MAX_CONTENT_B64_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PLAINTEXT_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_WRAPPED_KEY_B64_BYTES: usize = 128;

// Bound html5ever's per-tag duplicate-attribute scan BEFORE it sees any input.
// Independently inspect EVERY '<', including those within earlier quotes/comments.
// At most 64 attributes and 4096 bytes per candidate keep upstream scans bounded.
// Overlapping candidates share a linear work budget; this is conservative admission,
// not an attempt to infer the tokenizer's comment/raw-text context.
const MAX_HTML_TAG_BYTES: usize = 4096;
const MAX_HTML_ATTRIBUTES: usize = 64;

fn check_html_tags(html: &str) -> Result<(), CryptoError> {
    #[derive(Clone, Copy)]
    enum State {
        Name,
        BeforeAttribute,
        Attribute,
        AfterAttribute,
        BeforeValue,
        Quoted(u8),
        Value,
    }
    let bytes = html.as_bytes();
    let mut work_left = bytes.len().saturating_mul(8);
    for (start, &byte) in bytes.iter().enumerate() {
        if byte != b'<' {
            continue;
        }
        let mut i = start + 1;
        if bytes.get(i) == Some(&b'/') {
            i += 1;
        }
        if !bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        let mut state = State::Name;
        let mut attributes = 0;
        while let Some(&b) = bytes.get(i) {
            if work_left == 0 {
                return Err(CryptoError::Html);
            }
            work_left -= 1;
            if i - start >= MAX_HTML_TAG_BYTES {
                return Err(CryptoError::Html);
            }
            // HTML whitespace is ASCII only; NBSP and other Unicode are name/value bytes.
            let space = matches!(b, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ');
            if b == b'>' && !matches!(state, State::Quoted(_)) {
                break;
            }
            state = match state {
                State::Name if space || b == b'/' => State::BeforeAttribute,
                State::BeforeAttribute if space || b == b'/' => State::BeforeAttribute,
                State::AfterAttribute if space => State::AfterAttribute,
                State::AfterAttribute if b == b'/' => State::BeforeAttribute,
                State::AfterAttribute if b == b'=' => State::BeforeValue,
                State::BeforeAttribute | State::AfterAttribute => {
                    attributes += 1;
                    if attributes > MAX_HTML_ATTRIBUTES {
                        return Err(CryptoError::Html);
                    }
                    State::Attribute
                }
                State::Attribute if space => State::AfterAttribute,
                State::Attribute if b == b'/' => State::BeforeAttribute,
                State::Attribute if b == b'=' => State::BeforeValue,
                State::BeforeValue if space => State::BeforeValue,
                State::BeforeValue if b == b'\'' || b == b'"' => State::Quoted(b),
                State::BeforeValue => State::Value,
                State::Quoted(quote) if b == quote => State::BeforeAttribute,
                State::Value if space => State::BeforeAttribute,
                other => other,
            };
            i += 1;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoError {
    Base64,
    Ciphertext,
    Padding,
    Key,
    Gzip,
    Utf8,
    Html,
    TooLarge,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Base64 => "invalid canonical Base64",
            Self::Ciphertext => "invalid IV or ciphertext block length",
            Self::Padding => "AES-CBC PKCS7 validation failed",
            Self::Key => "invalid AES key or key version",
            Self::Gzip => "invalid GZIP payload",
            Self::Utf8 => "decrypted text is not UTF-8",
            Self::Html => "invalid or unsupported readable HTML",
            Self::TooLarge => "chapter processing byte limit exceeded",
        })
    }
}
impl Error for CryptoError {}

/// In-memory only; no Serialize, byte getter or unredacted Debug implementation.
pub struct ChapterKey(Zeroizing<Vec<u8>>);

impl fmt::Debug for ChapterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChapterKey [redacted]")
    }
}

impl ChapterKey {
    /// Strict ASCII hex pairs, no trimming, prefixes or lossy parsing.
    pub fn from_hex(hex: &str) -> Result<Self, CryptoError> {
        if !matches!(hex.len(), 32 | 48 | 64) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CryptoError::Key);
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(hex.len() / 2));
        for pair in hex.as_bytes().as_chunks::<2>().0 {
            let nibble = |b: u8| {
                if b <= b'9' {
                    b - b'0'
                } else {
                    b.to_ascii_lowercase() - b'a' + 10
                }
            };
            bytes.push(nibble(pair[0]) * 16 + nibble(pair[1]));
        }
        Ok(Self(bytes))
    }
}

/// Task 5's persisted response projection, plus the same externally configured
/// wrapper used at registration. M0 unwraps raw AES bytes, NOT a hex text string.
pub fn unwrap_legacy_key(
    registered: &RegisteredKey,
    wrapping: &WrappingKey,
) -> Result<ChapterKey, CryptoError> {
    if registered.key_version <= 0 {
        return Err(CryptoError::Key);
    }
    let bytes = decrypt_bytes(
        &registered.legacy_key,
        wrapping.bytes(),
        MAX_WRAPPED_KEY_B64_BYTES,
    )?;
    if !matches!(bytes.len(), 16 | 24 | 32) {
        return Err(CryptoError::Key);
    }
    Ok(ChapterKey(bytes))
}

fn decrypt_bytes(
    content: &str,
    key: &[u8],
    limit: usize,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if content.len() > limit {
        return Err(CryptoError::TooLarge);
    }
    let mut bytes = Zeroizing::new(STANDARD.decode(content).map_err(|_| CryptoError::Base64)?);
    if bytes.len() < 32 || bytes.len() % 16 != 0 {
        return Err(CryptoError::Ciphertext);
    }
    let (iv, body) = bytes.split_at_mut(16);
    macro_rules! decrypt {
        ($aes:ty) => {
            cbc::Decryptor::<$aes>::new_from_slices(key, iv)
                .map_err(|_| CryptoError::Key)?
                .decrypt_padded_mut::<Pkcs7>(body)
                .map_err(|_| CryptoError::Padding)?
                .len()
        };
    }
    let length = match key.len() {
        16 => decrypt!(aes::Aes128),
        24 => decrypt!(aes::Aes192),
        32 => decrypt!(aes::Aes256),
        _ => return Err(CryptoError::Key),
    };
    // Keep the entire decrypted allocation zeroized, including discarded padding.
    Ok(Zeroizing::new(body[..length].to_vec()))
}

/// Returns UTF-8 HTML (not rendered text). Compression is selected only by the
/// caller's validated metadata; no sniffing, alternate keys or fallback decode.
pub fn decrypt_chapter(
    content_b64: &str,
    key: &ChapterKey,
    compressed: bool,
) -> Result<String, CryptoError> {
    let plain = decrypt_bytes(content_b64, &key.0, MAX_CONTENT_B64_BYTES)?;
    let plain = if compressed {
        let decoder = flate2::bufread::MultiGzDecoder::new(plain.as_slice());
        let mut expanded = Zeroizing::new(Vec::new());
        decoder
            .take((MAX_PLAINTEXT_BYTES + 1) as u64)
            .read_to_end(&mut expanded)
            .map_err(|_| CryptoError::Gzip)?;
        expanded
    } else {
        plain
    };
    if plain.len() > MAX_PLAINTEXT_BYTES {
        return Err(CryptoError::TooLarge);
    }
    std::str::from_utf8(&plain)
        .map(str::to_owned)
        .map_err(|_| CryptoError::Utf8)
}

#[derive(Default)]
struct Readable {
    text: String,
    // (name, suppressed, foreign). Bounded; no DOM or resource execution.
    stack: Vec<(String, bool, bool)>,
    invalid: bool,
}

impl Readable {
    fn suppressed(&self) -> bool {
        self.stack
            .last()
            .is_some_and(|(_, suppressed, _)| *suppressed)
    }

    fn boundary(&mut self, explicit_break: bool) {
        let trimmed = self
            .text
            .trim_end_matches(|c: char| c.is_whitespace() && c != '\n')
            .len();
        self.text.truncate(trimmed);
        if !self.text.is_empty() {
            if explicit_break {
                self.text.push('\n');
            } else {
                if !self.text.ends_with('\n') {
                    self.text.push('\n');
                }
                if !self.text.ends_with("\n\n") {
                    self.text.push('\n');
                }
            }
        }
    }
}

struct ReadableSink(RefCell<Readable>);

impl TokenSink for ReadableSink {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut state = self.0.borrow_mut();
        if state.invalid {
            return TokenSinkResult::Continue;
        }
        match token {
            Token::CharacterTokens(text) if !state.suppressed() => {
                if !state.text.is_empty() || !text.trim().is_empty() {
                    state.text.push_str(&text);
                }
            }
            Token::NullCharacterToken => state.invalid = true,
            Token::TagToken(tag) => {
                let name = tag.name.as_ref();
                let block = matches!(
                    name,
                    "p" | "div"
                        | "section"
                        | "article"
                        | "li"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "blockquote"
                        | "tr"
                );
                if tag.kind == TagKind::EndTag {
                    if !state.suppressed() && block {
                        state.boundary(false);
                    }
                    if let Some(index) = state.stack.iter().rposition(|(n, _, _)| n == name) {
                        state.stack.truncate(index);
                    }
                } else {
                    // Common omitted </p> handling without a browser DOM.
                    if name == "p"
                        && !state.suppressed()
                        && let Some(index) = state.stack.iter().rposition(|(n, _, _)| n == "p")
                    {
                        state.stack.truncate(index);
                    }
                    if !state.suppressed() {
                        if block {
                            state.boundary(false);
                        }
                        if name == "br" {
                            state.boundary(true);
                        }
                    }
                    let foreign = matches!(name, "svg" | "math")
                        || state.stack.last().is_some_and(|(_, _, foreign)| *foreign);
                    // A foreign slash closes only this token, including script/style;
                    // it must not enter a raw-text state consuming the rest of the body.
                    if foreign && tag.self_closing {
                        return TokenSinkResult::Continue;
                    }
                    if !matches!(
                        name,
                        "area"
                            | "base"
                            | "br"
                            | "col"
                            | "embed"
                            | "hr"
                            | "img"
                            | "input"
                            | "link"
                            | "meta"
                            | "param"
                            | "source"
                            | "track"
                            | "wbr"
                    ) {
                        if state.stack.len() >= 256 {
                            state.invalid = true;
                            return TokenSinkResult::Continue;
                        }
                        let suppressed = state.suppressed()
                            || matches!(
                                name,
                                "head"
                                    | "title"
                                    | "script"
                                    | "style"
                                    | "template"
                                    | "noscript"
                                    | "iframe"
                                    | "object"
                                    | "svg"
                                    | "math"
                            );
                        state.stack.push((name.to_owned(), suppressed, foreign));
                    }
                    // Honor raw-text states so '<p>' within code cannot escape suppression.
                    return match name {
                        "script" => TokenSinkResult::RawData(RawKind::ScriptData),
                        "style" | "iframe" | "noscript" => {
                            TokenSinkResult::RawData(RawKind::Rawtext)
                        }
                        "title" | "textarea" => TokenSinkResult::RawData(RawKind::Rcdata),
                        _ => TokenSinkResult::Continue,
                    };
                }
            }
            _ => {}
        }
        if state.text.len() > MAX_PLAINTEXT_BYTES {
            state.invalid = true;
        }
        TokenSinkResult::Continue
    }
}

/// Inert text only. Entities decoded once by HTML5 tokenization; attributes,
/// comments and active/embedded content discarded. Tolerates ordinary broken
/// markup; rejects NULs, excessive nesting and textless bodies. Not an HTML sanitizer.
pub fn html_to_readable(html: &str) -> Result<String, CryptoError> {
    if html.len() > MAX_PLAINTEXT_BYTES {
        return Err(CryptoError::TooLarge);
    }
    check_html_tags(html)?;
    let input = BufferQueue::default();
    input.push_back(html.into());
    let tokenizer = Tokenizer::new(
        ReadableSink(RefCell::new(Readable::default())),
        TokenizerOpts::default(),
    );
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let state = tokenizer.sink.0.into_inner();
    if state.invalid || state.text.trim().is_empty() {
        return Err(CryptoError::Html);
    }
    Ok(state.text.trim().to_owned())
}

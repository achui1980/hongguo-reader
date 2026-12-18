//! Local signature algorithms ported from the pinned Apache-2.0 SDK.
mod aes_v3;
mod f13;
mod gorgon;
mod helios;
mod medusa;
mod medusa_cipher;
mod primitives;
mod proto;

pub use medusa::{Entropy, SignedRequest, SigningEnvironment, sign_request};

/// Fixed-input comparisons for the protocol port; contains no runtime identity.
pub mod conformance {
    pub use super::aes_v3::{aes_block, aes_encrypt, aes_keys};
    pub use super::f13::{f13, f13_variant};
    pub use super::gorgon::gorgon;
    pub use super::helios::helios;
    pub use super::primitives::{get_iv, sm3, sum_md5, zigzag};
    pub use super::proto::{proto_bytes, proto_float, proto_sint, varint};
}

//! Fixed-width primitives from internal/protocol/sign/{prim,sm3}.go.
use md5::{Digest, Md5};

pub fn zigzag(value: i64) -> u64 {
    ((value as u64) << 1) ^ ((value >> 63) as u64)
}

pub(super) fn md5(input: &[u8]) -> [u8; 16] {
    Md5::digest(input).into()
}

pub(super) fn hex(input: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(input.len() * 2);
    for b in input {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

pub fn get_iv(mut value: u32, data: &[u8]) -> u32 {
    for (i, b) in data.iter().enumerate() {
        value = if i & 1 == 0 {
            (value >> 4) ^ value ^ (value << 6) ^ u32::from(*b)
        } else {
            !((value >> 7) ^ value ^ (u32::from(*b) | (value << 12)))
        };
    }
    value
}

pub fn sum_md5(digest: &[u8; 16]) -> u32 {
    let mut check = 0x20220420u32;
    for (i, b) in digest[..12].iter().enumerate() {
        let temp;
        if i & 1 == 0 {
            temp = (check >> 3) ^ check;
            check = u32::from(*b) ^ (check << 7);
        } else {
            temp = (check >> 5) ^ check;
            check = !(u32::from(*b) | (check << 11));
        }
        check ^= temp;
    }
    (check | 4) ^ 0x01000000
}

pub fn sm3(input: &[u8]) -> [u8; 32] {
    let mut h = [
        0x7380166fu32,
        0x4914b2b9,
        0x172442d7,
        0xda8a0600,
        0xa96f30bc,
        0x163138aa,
        0xe38dee4d,
        0xb0fb0e4e,
    ];
    let mut padded = input.to_vec();
    padded.push(0x80);
    while (padded.len() + 8) % 64 != 0 {
        padded.push(0);
    }
    padded.extend_from_slice(&(input.len() as u64).wrapping_mul(8).to_be_bytes());
    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 68];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes(word.try_into().expect("four-byte chunk"));
        }
        for j in 16..68 {
            let x = w[j - 16] ^ w[j - 9] ^ w[j - 3].rotate_left(15);
            w[j] = x ^ x.rotate_left(15) ^ x.rotate_left(23) ^ w[j - 13].rotate_left(7) ^ w[j - 6];
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for j in 0..64 {
            let tj = if j < 16 { 0x79cc4519u32 } else { 0x7a879d8a };
            let ss1 = a
                .rotate_left(12)
                .wrapping_add(e)
                .wrapping_add(tj.rotate_left(j as u32))
                .rotate_left(7);
            let ss2 = ss1 ^ a.rotate_left(12);
            let ff = if j < 16 {
                a ^ b ^ c
            } else {
                (a & b) | (a & c) | (b & c)
            };
            let gg = if j < 16 {
                e ^ f ^ g
            } else {
                (e & f) | (!e & g)
            };
            let tt1 = ff
                .wrapping_add(d)
                .wrapping_add(ss2)
                .wrapping_add(w[j] ^ w[j + 4]);
            let tt2 = gg.wrapping_add(hh).wrapping_add(ss1).wrapping_add(w[j]);
            d = c;
            c = b.rotate_left(9);
            b = a;
            a = tt1;
            hh = g;
            g = f.rotate_left(19);
            f = e;
            e = tt2 ^ tt2.rotate_left(9) ^ tt2.rotate_left(17);
        }
        for (state, word) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *state ^= word;
        }
    }
    let mut out = [0; 32];
    for (chunk, word) in out.chunks_exact_mut(4).zip(h) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    out
}

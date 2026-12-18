use super::primitives::get_iv;
use crate::novel_protocol::ProtocolError;

pub fn f13_variant(query: &[u8; 32], body: &[u8; 16], timestamp: u32) -> u32 {
    get_iv(
        get_iv(get_iv(0x20230928, query), body),
        &timestamp.to_le_bytes(),
    ) & 15
}

pub fn f13(query: &[u8; 32], body: &[u8; 16], timestamp: u32) -> Result<[u8; 20], ProtocolError> {
    let head = match f13_variant(query, body, timestamp) {
        5 => head_md5(query, body, timestamp),
        12 => head_sha(query, body, timestamp),
        _ => return Err(ProtocolError::UnsupportedSignatureVariant),
    };
    let mut h = 0x20220420u32;
    for (i, b) in head[..8].iter().enumerate() {
        h = if i & 1 == 0 {
            (h << 7) ^ u32::from(*b) ^ (h >> 3) ^ h
        } else {
            !(((h << 11) | u32::from(*b)) ^ (h >> 5) ^ h)
        };
    }
    let mut tail = h.to_le_bytes();
    tail[0] &= 0xdb;
    tail[3] ^= 1;
    let mut out = [0; 20];
    out[..16].copy_from_slice(&head);
    out[16..].copy_from_slice(&tail);
    Ok(out)
}

fn head_md5(query: &[u8; 32], body: &[u8; 16], ts: u32) -> [u8; 16] {
    let mut input = [0; 52];
    input[..32].copy_from_slice(query);
    input[32..48].copy_from_slice(body);
    input[48..].copy_from_slice(&ts.to_le_bytes());
    let w = |at| u32::from_le_bytes(input[at..at + 4].try_into().expect("four-byte word"));
    let pad = [0x84u8, 0x96, 0x77, 0x9d, 0xd4, 0x15, 0x0b, 0xf8]
        .map(|b| b.rotate_right(ts.wrapping_sub(1) & 7));
    let m = [
        w(36),
        w(32),
        u32::from_le_bytes(pad[..4].try_into().unwrap()),
        w(24),
        w(40),
        w(28),
        u32::from_le_bytes(pad[4..].try_into().unwrap()),
        w(44),
        w(0),
        w(4),
        w(8),
        0x1a0,
        w(48),
        w(16),
        w(20),
        w(12),
    ];
    let iv = [0x79e0f2fbu32, 0xc8b52570, 0xebc2f8cd, 0x7c104d93]
        .map(|v| v.rotate_right(ts.wrapping_add(2)));
    let [mut a, mut b, mut c, mut d] = iv;
    for i in 0..64 {
        let f = match i / 16 {
            0 => d ^ (b & (c ^ d)),
            1 => c ^ (d & (b ^ c)),
            2 => b ^ c ^ d,
            _ => c ^ (b | !d),
        };
        let k = K[i].rotate_right(ts.wrapping_add(3).wrapping_add((i / 16) as u32));
        let x = a.wrapping_add(f).wrapping_add(m[ORDER[i]]).wrapping_add(k);
        (a, b, c, d) = (d, b.wrapping_add(x.rotate_left(SHIFT[i])), b, c);
    }
    let finals = [0x19be4866u32, 0xe85986b4, 0xe19b326e, 0x71d1d7d4];
    let mut out = [0; 16];
    for (i, v) in [a, b, c, d].into_iter().enumerate() {
        let v = iv[i].wrapping_add(v) ^ finals[i].rotate_right(ts.wrapping_add(8));
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn head_sha(query: &[u8; 32], body: &[u8; 16], ts: u32) -> [u8; 16] {
    let seed = 0x9d4a97c2u32;
    let count = seed.wrapping_add(ts);
    let table = TT.map(|v| v.rotate_right(count.wrapping_add(1)));
    let pad = [0xfau8, 0x45, 0x61, 0xd7].map(|b| b.rotate_right(count.wrapping_add(2) & 7));
    let mut input = query.to_vec();
    input.extend_from_slice(body);
    input.extend_from_slice(&ts.to_le_bytes());
    input.extend_from_slice(&pad);
    input.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1, 0xa0]);
    let mut words: Vec<u32> = input
        .chunks_exact(4)
        .map(|c| u32::from_be_bytes(c.try_into().unwrap()))
        .collect();
    for i in 0..112 {
        let x = words[i + 1];
        let y = words[i + 14];
        let r1 = x.rotate_left(14) ^ x.rotate_left(25) ^ (x >> 3);
        let r2 = y.rotate_left(13) ^ y.rotate_left(15) ^ (y >> 10);
        words.push(
            words[i]
                .wrapping_add(words[i + 9])
                .wrapping_add(r1)
                .wrapping_add(r2),
        );
    }
    let initial = [
        0x7aba4fc8u32,
        0x67166507,
        0x6403fa00,
        0x340f512f,
        984304912,
        3005047866,
        2874125293,
        2152413264,
    ]
    .map(|v| v.rotate_right(count));
    let mut state = initial;
    for i in 0u32..96 {
        let base = seed.wrapping_add(i);
        let n1 = ((state[4] ^ state[0]) & state[1]) ^ state[4];
        let n2 = state[1].rotate_left(26) ^ state[1].rotate_left(21) ^ state[1].rotate_left(7);
        let n4 = words[(base & 127) as usize]
            .wrapping_add(n1)
            .wrapping_add(n2)
            .wrapping_add(table[(base & 63) as usize])
            .wrapping_add(state[6]);
        let n5 = state[3].rotate_left(30) ^ state[3].rotate_left(19) ^ state[3].rotate_left(10);
        let n6 = (state[3] & state[5]) | ((state[3] | state[5]) & state[2]);
        let old = state[7];
        state.rotate_right(1);
        state[7] = n5.wrapping_add(n6).wrapping_add(n4);
        state[0] = old.wrapping_add(n4);
    }
    let mut result = [0; 32];
    for i in 0..8 {
        result[i * 4..i * 4 + 4].copy_from_slice(&state[i].wrapping_add(initial[i]).to_be_bytes());
    }
    let mut out = [0; 16];
    for i in 0..16 {
        out[i] = result[i] ^ result[i + 16];
    }
    out
}

const TT: [u32; 64] = [
    0xebb64faf, 0x07aadcc2, 0xcf3187bf, 0xe01138ff, 0x6d0bfcff, 0x5a30a3be, 0xb41ad638, 0x34180eb8,
    0xf233eb6f, 0xb1a584cc, 0xccc30dc7, 0x47d1db51, 0xd55653de, 0x70a84fa1, 0x57473c12, 0xf76f0288,
    0x2c077f0a, 0xda0dcad0, 0xfbb86f6c, 0xfdc4cf00, 0x688a020d, 0xe676c6a6, 0x8cd6338b, 0x1a3c8d0e,
    0xcce8b06b, 0x6ad0ed0b, 0xa0522717, 0xdc71ac83, 0x2285db71, 0xd5b4dda6, 0x736f8650, 0x6560306c,
    0x617ce2a6, 0xe423417e, 0x0a40e143, 0x544e4032, 0x88dffb2a, 0x716c1ae0, 0x4c467a88, 0x05b23bb3,
    0xe1d0b866, 0xbaa3dcb8, 0xae3374d3, 0xc3381a50, 0x1702f75b, 0xfe6da368, 0xf0b4cf48, 0x4e0ffbb8,
    0x72aad10d, 0x26c53a3d, 0xf2bce0f6, 0xb4557581, 0x4a257fdd, 0x8c3182a2, 0xab0b3b86, 0x3d5dfb14,
    0x4f103634, 0xd37b52d7, 0x444eff16, 0xeb0a33d1, 0x6ca86f6e, 0x00284ba7, 0x08387cfa, 0x5fb37586,
];
const K: [u32; 64] = [
    0xa7aefe20, 0x7149f1d6, 0x47e4ca07, 0xe9b58f67, 0x93b924de, 0xc614d0f5, 0x38afe0ef, 0xb2bbad73,
    0xe24444c3, 0x9d3aec9b, 0xdf7b37e4, 0xd8b16d40, 0xf8ac31b8, 0x76b9a90b, 0x31d833ee, 0x953fce64,
    0x6a6b2b48, 0x8c138276, 0x6d24a010, 0x18da124b, 0xbbeb82ee, 0x39f7ea56, 0x149f4fe1, 0x229946bc,
    0x0327f309, 0xf4f50e66, 0x62d569aa, 0x78419f92, 0x4db088a7, 0x7430a018, 0xf31d88f4, 0x2f4ed651,
    0x9b13fe59, 0x45c5910d, 0x374bf0ec, 0xd5a5b69e, 0xefaceb16, 0x714f4811, 0x4c98233b, 0xc9e6e7b1,
    0xd0623b3f, 0xdf5e4f6f, 0xccb31244, 0xaddab856, 0x6faf9c9e, 0x62804e10, 0x6fa7e29d, 0x7e429d51,
    0xcdb31e01, 0xb339e419, 0xe497a8a3, 0xebeca6bc, 0x1746cd57, 0xfbf4f54a, 0xd5ea2a8b, 0xb4f02ed2,
    0x0512b192, 0xefad4d29, 0xd59bec05, 0x2a1436e2, 0xfaea73c1, 0x1ebdbae8, 0x8ff257bd, 0x2d59351d,
];
const ORDER: [usize; 64] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 10, 5, 14, 3, 4, 15, 13, 6, 1, 12, 8,
    9, 7, 11, 2, 8, 10, 3, 1, 14, 3, 7, 2, 5, 0, 13, 9, 11, 4, 15, 12, 8, 9, 15, 10, 2, 6, 5, 13,
    13, 1, 7, 3, 11, 14, 4, 12,
];
const SHIFT: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

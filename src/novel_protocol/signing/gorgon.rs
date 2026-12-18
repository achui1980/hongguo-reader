use super::primitives::{hex, md5};

// The SDK deliberately uses this non-standard RC4-like update, not RC4 swaps.
fn cipher(data: &[u8], key: &[u8; 8]) -> Vec<u8> {
    let mut s = [0u8; 256];
    for (i, slot) in s.iter_mut().enumerate() {
        *slot = i as u8;
    }
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + usize::from(s[i]) + usize::from(key[i % 8])) & 255;
        s[i] = s[j];
    }
    let mut out = Vec::with_capacity(data.len());
    j = 0;
    for (index, b) in data.iter().enumerate() {
        let i = index + 1;
        j += usize::from(s[i & 255]);
        let y = s[j & 255];
        s[i & 255] = y;
        out.push(*b ^ s[(usize::from(y) * 2) & 255]);
    }
    out
}

pub fn gorgon(
    query: &str,
    body: Option<&[u8]>,
    timestamp: u32,
    random: u32,
    flags: [u8; 2],
) -> String {
    let q = md5(query.as_bytes());
    let b = body.map(md5).unwrap_or([0; 16]);
    let mut input = Vec::with_capacity(20);
    input.extend_from_slice(&q[..4]);
    input.extend_from_slice(&b[..4]);
    input.extend_from_slice(&[0; 4]);
    input.extend_from_slice(&0x040a0300u32.to_le_bytes());
    input.extend_from_slice(&timestamp.to_be_bytes());
    let key = [
        0x4a,
        flags[0],
        0x16,
        (random >> 8) as u8,
        0x47,
        0x6c,
        flags[1],
        random as u8,
    ];
    let mut out = cipher(&input, &key);
    for i in 0..out.len() {
        let swapped = out[i].rotate_left(4);
        let next = out.get(i + 1).copied().unwrap_or(out[0]);
        out[i] = !((next ^ swapped).reverse_bits() ^ 20);
    }
    let mut result = vec![
        0x84,
        0x04,
        random as u8,
        (random >> 8) as u8,
        flags[0],
        flags[1],
    ];
    result.extend(out);
    hex(&result)
}

use crate::novel_protocol::ProtocolError;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::OnceLock;

// Public substitution tables from the pinned SDK's sign/const.go (Apache-2.0).
const SBOX: &str = "+n0Ia5xZs0sEXznQOEqRmQBnpiCf9U2Ccybu3xhmgzOAAxn72f6uqqmwUsYL83klTni0NqxdGieeiNu9PGPsSRXBMB/cuFbUbM3KCUPINaPvHvSW0vwOcnuUhNHqRVpiAj/TEoE0K91+5ijypUYTATsh9mE3KSoN7Yyvv51cuyR2D3XkU4nhmI2xmmVwT1RMWKtub4sjxAcRDLrPoKSO2AU9FLLadMPX577Wf95IFj6FkKFVt3dCIsmGUC4X+WQxLJvxbRxEaOPpqJOXyzJX6+Vxaq3AzMfF/WAdoi1Hp+JRaV56zgpBtpWP97mH4DoGEIq1+FvV8LyS/3wvwugbQOwb2r26mJEMsiuDQTRn+wrYdrVGBVlhI3WQhyrjUBVMrLF5667llUcEaPCGPVGLD8qO5LlO8hKCvA7V9+8oJc9bXelqVQLhM76T5/WtnT45JKji+hdX0HoNCDDWuKON/QeaxB5uImSX0h2wv0VmP2zd2yeApxHcpsVS+MC2yFwAc2B7oBkTqsk1SEvTpM2fmfMQREBUfin0Bh+iq6EvPPavhWI2IX9e3yAas7Tm/3KEj2UmlFp36kN4x0rMLBRrxuh0U/zUHM4xcAMYjJY4MonxOl/X+alpt2M3WMI7w3HLnpIBigtNiJu7T21v4P6lSd5WFgntnMEt7oF92XzRLkJbTcGmXepE/UVOG6E/0YnhfS+q26utWcuxzpooyeD2cDlK1/8w9d28VzsRjbLuALbmGlp8+d7EzS6Au7lMpZ+ECMZvQmzwJ+eLOpxR+2chdUExp8ogQyq3v9l68rX4jCwjg0+PYKAEEzcU4wHFY2ZcdIHfWL1okD3SszT0GZMyKdZJrg1L2AeerB4tC0C4crp2EHGo5FYdSP7lwkeR2ocmnR+Ia8CYviUJlzOjhRZef9xuVOn3qcjow3fQgivsAmKKkg4+sA8F8/GWeDiGNhg8JM8KtFPMYWWkx5TVFX5t73kiNRJqjlIGVXtGZFCV4gzt0xcDopuZ6xz8r9Rzafpf9ywev8jh8592gHFIqpStZPuJxmDDMrNN0uBE3V+oscdoIzTJbRJ/t+sVvqnReJOgDJKk10fjisJwqyZBmnmn2BSFj8BvVtCMEbkuPOKdzw7eA11GPs04Qw8zWtkaZWwiO/wwpojqN6K0jY5RnNZA7vn4hPSul+nKCkVnVwQvg1zVxcSCtqORmB9KrJaBbssbCQivGJVJfVTt+hYxOtq4ZvWl8f4QAQZ0zGPffCgl9s6yT4vlvIdpu4YhBwA25wtQWZsc6GJYGWHyvSdeuh3mmUI9DSq13Fsp8C1MU3tqc04/df9LoTUXVXI5INOw/e8C7Hd+5CvbkMEFnnrUUmskEw==";
const CON: [[usize; 4]; 4] = [[1, 0, 2, 3], [2, 0, 3, 1], [0, 1, 3, 2], [1, 0, 2, 3]];
const ORDER: [[usize; 16]; 4] = [
    [0, 9, 14, 11, 4, 13, 2, 7, 8, 1, 6, 15, 12, 5, 10, 3],
    [0, 9, 14, 15, 4, 13, 2, 7, 8, 1, 6, 3, 12, 5, 10, 11],
    [0, 9, 14, 7, 4, 13, 2, 11, 8, 1, 6, 3, 12, 5, 10, 15],
    [0, 9, 14, 11, 4, 13, 2, 7, 8, 1, 6, 15, 12, 5, 10, 3],
];
const INIT: [u32; 4] = [0xca025ddc, 0x823dc546, 0xc9420583, 0xc298225f];
fn table(word: usize) -> &'static [u8] {
    static TABLES: OnceLock<Vec<u8>> = OnceLock::new();
    let all = TABLES.get_or_init(|| {
        STANDARD
            .decode(SBOX)
            .expect("fixed SDK substitution tables")
    });
    &all[word * 256..(word + 1) * 256]
}

pub fn aes_keys(key: &[u8; 16], timestamp: u32) -> [u8; 48] {
    let word = (timestamp & 3) as usize;
    let init = INIT[word];
    let box_ = table(word);
    expand(key, init, box_)
}
pub(super) fn expand(key: &[u8; 16], init: u32, box_: &[u8]) -> [u8; 48] {
    let le = init.to_le_bytes();
    let mut expanded = [0; 48];
    for i in 0..16 {
        expanded[i] = le[i % 4] ^ key[i];
    }
    let mut rounds = 8u32;
    for i in 4..12 {
        let at = 4 * (i - 1);
        let [mut a, mut b, mut c, mut d] = expanded[at..at + 4].try_into().expect("four-byte word");
        if i & 3 == 0 {
            let t = ((init >> (rounds & 24)) ^ u32::from(box_[b as usize])) as u8;
            b = box_[c as usize];
            c = box_[d as usize];
            d = box_[a as usize];
            a = t;
        }
        rounds += 2;
        for (j, v) in [a, b, c, d].into_iter().enumerate() {
            expanded[at + 4 + j] = v ^ expanded[at - 12 + j];
        }
    }
    expanded
}

fn add(state: &mut [[u8; 4]; 4], keys: &[u8], con: [usize; 4]) {
    for i in 0..4 {
        for j in 0..4 {
            state[i][j] ^= keys[i * 4 + con[j]];
        }
    }
}
fn block(key: &[u8; 16], value: &[u8; 16], timestamp: u32) -> [u8; 16] {
    let word = (timestamp & 3) as usize;
    let con = CON[word];
    let box_ = table(word);
    let keys = aes_keys(key, timestamp);
    block_with(value, &keys, box_, con, ORDER[word])
}
pub(super) fn block_with(
    value: &[u8; 16],
    keys: &[u8; 48],
    box_: &[u8],
    con: [usize; 4],
    order: [usize; 16],
) -> [u8; 16] {
    let mut state = [[0; 4]; 4];
    for i in 0..4 {
        state[i].copy_from_slice(&value[i * 4..i * 4 + 4]);
    }
    add(&mut state, &keys[..16], con);
    for round in 1..3 {
        for row in &mut state {
            for b in row {
                *b = box_[*b as usize];
            }
        }
        let old = state;
        for i in 0..4 {
            state[i] = old[con[i]];
        }
        let old = state;
        for i in 0..16 {
            let at = order[i];
            state[i / 4][i % 4] = old[at / 4][at % 4];
        }
        if round == 1 {
            let old = state;
            for i in 0..4 {
                for j in 0..4 {
                    state[i][j] = old[i][con[j]];
                }
            }
            let xt = |x: u8| (x << 1) ^ if x & 128 != 0 { 0x1b } else { 0 };
            for i in 0..4 {
                let t = state[0][i] ^ state[1][i] ^ state[2][i] ^ state[3][i];
                let u = state[0][i];
                state[0][i] ^= t ^ xt(state[0][i] ^ state[1][i]);
                state[1][i] ^= t ^ xt(state[1][i] ^ state[2][i]);
                state[2][i] ^= t ^ xt(state[2][i] ^ state[3][i]);
                state[3][i] ^= t ^ xt(state[3][i] ^ u);
            }
        }
        add(&mut state, &keys[round * 16..round * 16 + 16], con);
    }
    let mut out = [0; 16];
    for i in 0..4 {
        for j in 0..4 {
            out[i * 4 + j] = state[i][j] ^ keys[(4 + i) * 4 + j];
        }
    }
    out
}
pub fn aes_block(key: &[u8; 16], value: &[u8; 16], timestamp: u32) -> [u8; 16] {
    block(key, value, timestamp)
}

pub fn aes_encrypt(
    key: &[u8; 16],
    iv: &[u8; 16],
    data: &[u8],
    timestamp: u32,
) -> Result<Vec<u8>, ProtocolError> {
    if data.len() > 8 * 1024 * 1024 {
        return Err(ProtocolError::TooLarge);
    }
    if data.len() < 248 {
        return Err(ProtocolError::InvalidInput);
    }
    let mut plain = [0; 32];
    for i in 0..31 {
        let d = &data[i * 8..i * 8 + 8];
        plain[i] = ((d[0] >> 4) & 2)
            | (d[1] & 64)
            | ((d[2] >> 2) & 1)
            | ((d[3] << 3) & 128)
            | ((d[4] >> 1) & 4)
            | ((d[5] << 3) & 16)
            | ((d[6] << 5) & 32)
            | ((d[7] >> 4) & 8);
    }
    plain[31] = 1;
    let mut previous = *iv;
    let mut blocks = [0; 32];
    for offset in [0, 16] {
        let mut value = [0; 16];
        for j in 0..16 {
            value[j] = plain[offset + j] ^ previous[j];
        }
        previous = block(key, &value, timestamp);
        blocks[offset..offset + 16].copy_from_slice(&previous);
    }
    let mut out = Vec::with_capacity(data.len() + 1);
    out.push(blocks[31]);
    out.extend_from_slice(data);
    for i in 0..31 {
        let k = blocks[i];
        let at = 1 + i * 8;
        out[at] = (out[at] & 0xdf) | ((k << 4) & 32);
        out[at + 1] = (out[at + 1] & 0xbf) | (k & 64);
        out[at + 2] = (out[at + 2] & 0xfb) | ((k << 2) & 4);
        out[at + 3] = (out[at + 3] & 0xef) | ((k >> 3) & 16);
        out[at + 4] = (out[at + 4] & 0xf7) | (k.wrapping_mul(2) & 8);
        out[at + 5] = (out[at + 5] & 0xfd) | ((k >> 3) & 2);
        out[at + 6] = (out[at + 6] & 0xfe) | ((k >> 5) & 1);
        out[at + 7] = (out[at + 7] & 0x7f) | ((k << 4) & 128);
    }
    Ok(out)
}

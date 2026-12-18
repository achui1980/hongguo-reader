use super::primitives::{hex, md5};
use base64::{Engine, engine::general_purpose::STANDARD};

pub fn helios(timestamp: u32, random: u32) -> String {
    let mut seed = random.to_le_bytes().to_vec();
    seed.extend_from_slice(b"8662");
    let ascii = hex(&md5(&seed));
    let mut words = [0; 4];
    for (word, chunk) in words.iter_mut().zip(ascii.as_bytes().chunks_exact(8)) {
        *word = u64::from_le_bytes(chunk.try_into().expect("eight-byte chunk"));
    }
    let mut table = vec![words[0]];
    let (mut b0, mut b8) = (words[0], words[1]);
    let mut queue = vec![words[2], words[3]];
    for i in 0u64..34 {
        let x8 = b8.rotate_right(8).wrapping_add(b0) ^ i;
        queue.push(x8);
        let x8 = x8 ^ b0.rotate_right(61);
        table.push(x8);
        b0 = x8;
        b8 = queue[i as usize];
    }
    let mut text = format!("{timestamp}-646637794-8662").into_bytes();
    let padding = 16 - text.len() % 16;
    text.extend(std::iter::repeat_n(padding as u8, padding));
    let mut out = random.to_le_bytes().to_vec();
    for block in text.chunks_exact(16) {
        let mut a = u64::from_le_bytes(block[..8].try_into().expect("eight-byte chunk"));
        let mut b = u64::from_le_bytes(block[8..].try_into().expect("eight-byte chunk"));
        for key in &table[..34] {
            b = *key ^ a.wrapping_add(b.rotate_right(8));
            a = b ^ a.rotate_right(61);
        }
        out.extend_from_slice(&a.to_le_bytes());
        out.extend_from_slice(&b.to_le_bytes());
    }
    STANDARD.encode(out)
}

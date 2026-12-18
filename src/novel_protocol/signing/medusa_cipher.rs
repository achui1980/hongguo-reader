use super::aes_v3::{block_with, expand};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::OnceLock;

// Separate public V5 substitution tables from playback_v5_constants.go.
const SBOX: &str = concat!(
    "UykP6eUfMW+Q90p+A002d4SrSSN80BNc3GMsMi/Tvg4mJKQX7NkVGn/2T2BzCof5RF7GraL4ZdIraWxBiPJMDfN7",
    "dVELk59rwv5og+aLyMciGBugvbCMmHG1DJoWtG7qju0gukuKFOD88UaNu+8FqT5anX3PBomGNcH9mfXeKHqAxZTa",
    "qrGbYnn711Bwy1LrJVXEVuOeeDmFOHTi8AE6wLZHQtjKEOS3nJVd6LhDzk7UZKanLtUICRyS57Pu3R4d0Sr6wyFh",
    "j6PWX5FnyYL0PWalPGoZl1hbNG2/lnL/N828BzstrhFFMwTfAIFUdrKhP8zbMLlXqKyv4SdAAkhZEjiSJWPjZAbT",
    "eiQQC3kCoCgETiGEU8KjmRmcnRPcQMVbpn5QInOFDr3BouIYi48tnjy5CbjEaiqfSm3ZMAfq+mW3s6iBqpCMx08K",
    "12u7tYYXw3ASygWkaf1E5i7s8eQnLOhgwK5erfmbINjwI0F0AG8/EQ12V9AWRdTv+PcUccv+HLL1Jkhye/PJ3lUV",
    "PgMbTWF1fbY9v3eC7q/pAYqIkTYvsUdZrDK6sDs0mutaN3xRVr5MjfvhOmhL2jnPg2aXyJRUX+DySRrOqfxiUvT/",
    "Hg/nK9Lfbmen9jXlvMbRpd2VHYmWCIehjrQMeFzbH4DtQimTM6uYzdZ/MWzVQ0ZYXczXWftyJ4mwiAfMD9opP35e",
    "GBm7A1NRcCCzHT0AN0lSvqLEIehiBAqeyJKgWyZreg0Mwxb0g7ga85cVZX/+Mq2N4MEwd2RgNSNu5TY+X5AOmnz4",
    "UKgc2ZYLbfczFyJvmeqm//Fc7DSsuYJGY5uRirKFFGanzfxK0bUsKulaWNNzTkfd1bdWAZP2RO+cQIt97jm01qq/",
    "Tedh4yUtTHujhDGHdF1V5qXbBdQrRcrtQ8DF0LZL+p2UpKnY8vDhoQjc/SiP0rwfx71nVBITgWnLCSSYdbo7aM+x",
    "EYCvrhBPyXiVccbfzgJBOIZ5auIePEiMwhufQjoGbC6r+Y4v3utXduT10JpRW6WMu6s+N7Cf1PbZJE34BRLoTNeV",
    "a+MBz2TxQp1YV3zCQfOixlUUT4Gq+VpOEI2olLOJcFYa6QAmGfu6yR+pIu0gK/xiywjg3ip/NjFDX4tHyKPFY7Tb",
    "QHHOdMRtpvppap4oLR6CXWY7k7/VbEjc4YhLsQ/M6gY5KfdGRD/YMKQjLlPaIaHy0b3+vDoCwQobitMdBP1hZZDS",
    "cqxzfpjrM69gUocWvueOwO6GmQMRdyd9nP8yVCxnyvX0RZFoEzWuDhePNAmngD24OJLd5bm38MdQ4krvB3ut1nig",
    "m4ULhOwVl+SWPLXmdd8cDW+2GEluzXbDXHmDJVkML7J6Xg==",
);

pub(super) fn encrypt(data: &[u8], key: &[u8; 16], iv: &[u8; 16], timestamp: u32) -> Vec<u8> {
    static TABLES: OnceLock<Vec<u8>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| STANDARD.decode(SBOX).expect("fixed V5 tables"));
    let word = (timestamp & 3) as usize;
    let box_ = &tables[word * 256..(word + 1) * 256];
    let con = [[2, 0, 3, 1], [1, 3, 2, 0], [3, 2, 1, 0], [2, 3, 1, 0]][word];
    let order = [
        [0, 9, 14, 15, 4, 13, 2, 7, 8, 1, 6, 3, 12, 5, 10, 11],
        [0, 9, 14, 11, 4, 13, 2, 3, 8, 1, 6, 15, 12, 5, 10, 7],
        [0, 9, 14, 3, 4, 13, 2, 15, 8, 1, 6, 11, 12, 5, 10, 7],
        [0, 9, 14, 15, 4, 13, 2, 3, 8, 1, 6, 11, 12, 5, 10, 7],
    ][word];
    let keys = expand(
        key,
        [0xbbb5de72, 0xd4638d5b, 0x92a5f73b, 0x89f8a1c9][word],
        box_,
    );
    let wire = [6, 5, 3, 4, 2, 7, 1, 0];
    let compact = [1, 7, 3, 6, 2, 0, 4, 5];
    let mut plain = [0u8; 32];
    for i in 0..31 {
        for j in 0..8 {
            if let Some(&b) = data.get(i * 8 + j) {
                plain[i] |= ((b >> wire[j]) & 1) << compact[j];
            }
        }
    }
    plain[31] = 1;
    let mut previous = *iv;
    let mut bits = [0u8; 32];
    for offset in [0, 16] {
        let mut value = [0u8; 16];
        for j in 0..16 {
            value[j] = plain[offset + j] ^ previous[j];
        }
        previous = block_with(&value, &keys, box_, con, order);
        bits[offset..offset + 16].copy_from_slice(&previous);
    }
    let mut out = Vec::with_capacity(data.len() + 1);
    out.push(bits[31]);
    out.extend_from_slice(data);
    for i in 0..31 {
        for j in 0..8 {
            if let Some(b) = out.get_mut(1 + i * 8 + j) {
                *b = (*b & !(1 << wire[j])) | (((bits[i] >> compact[j]) & 1) << wire[j]);
            }
        }
    }
    out
}

use super::primitives::zigzag;

pub fn varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while value > 127 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
    out
}
fn key(tag: u32, wire: u8) -> Vec<u8> {
    varint((u64::from(tag) << 3) | u64::from(wire))
}
pub fn proto_bytes(tag: u32, body: &[u8]) -> Vec<u8> {
    if body.is_empty() {
        return Vec::new();
    }
    let mut out = key(tag, 2);
    out.extend(varint(body.len() as u64));
    out.extend_from_slice(body);
    out
}
pub fn proto_sint(tag: u32, value: i64) -> Vec<u8> {
    let mut out = key(tag, 0);
    out.extend(varint(zigzag(value)));
    out
}
pub fn proto_float(tag: u32, value: f32) -> Vec<u8> {
    let mut out = key(tag, 5);
    out.extend_from_slice(&value.to_bits().to_le_bytes());
    out
}

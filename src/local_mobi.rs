use super::{INVALID, LocalBookError, LocalFormat, ParseResult, ParsedBook, finish, split_text};
use crate::crypto::{MAX_PLAINTEXT_BYTES, html_to_readable};

fn u16_at(bytes: &[u8], at: usize) -> ParseResult<u16> {
    Ok(u16::from_be_bytes(bytes.get(at..at + 2).ok_or(INVALID)?.try_into().unwrap()))
}

fn u32_at(bytes: &[u8], at: usize) -> ParseResult<u32> {
    Ok(u32::from_be_bytes(bytes.get(at..at + 4).ok_or(INVALID)?.try_into().unwrap()))
}

pub(super) fn parse(bytes: &[u8], fallback: &str) -> ParseResult<ParsedBook> {
    if bytes.get(60..68) != Some(b"BOOKMOBI") {
        return Err(INVALID);
    }
    let count = u16_at(bytes, 76)? as usize;
    let table_end = 78 + count * 8;
    if count < 2 || table_end > bytes.len() {
        return Err(INVALID);
    }
    let mut offsets = Vec::with_capacity(count + 1);
    let mut floor = table_end;
    for i in 0..count {
        let offset = u32_at(bytes, 78 + i * 8)? as usize;
        if offset < floor || offset > bytes.len() {
            return Err(INVALID);
        }
        offsets.push(offset);
        floor = offset;
    }
    offsets.push(bytes.len());
    let header = &bytes[offsets[0]..offsets[1]];
    if header.get(16..20) != Some(b"MOBI") {
        return Err(INVALID);
    }
    if u16_at(header, 12)? != 0 {
        return Err(LocalBookError::ProtectedMobi);
    }
    let compression = u16_at(header, 0)?;
    let text_len = u32_at(header, 4)? as usize;
    let text_count = u16_at(header, 8)? as usize;
    let record_size = u16_at(header, 10)? as usize;
    let mobi_len = u32_at(header, 20)? as usize;
    let mobi = header.get(16..).and_then(|b| b.get(..mobi_len)).ok_or(INVALID)?;
    let version = u32_at(mobi, 20)?;
    let encoding = u32_at(mobi, 12)?;
    if version >= 8 || !matches!(compression, 1 | 2) || encoding != 65001 {
        return Err(LocalBookError::UnsupportedMobi);
    }
    if text_len > MAX_PLAINTEXT_BYTES {
        return Err(LocalBookError::TooLarge);
    }
    if text_count == 0 || text_count >= count || record_size == 0 {
        return Err(INVALID);
    }
    let flags = if mobi.len() >= 228 && version >= 5 { u16_at(mobi, 226)? } else { 0 };
    let mut text = Vec::with_capacity(text_len);
    for pair in offsets[1..=text_count + 1].windows(2) {
        let record = strip_trailer(&bytes[pair[0]..pair[1]], flags)?;
        let limit = record_size.min(text_len - text.len());
        if compression == 2 {
            decode_palmdoc(record, &mut text, limit)?;
        } else if record.len() <= limit {
            text.extend_from_slice(record);
        } else {
            return Err(INVALID);
        }
    }
    if text.len() != text_len {
        return Err(INVALID);
    }
    let html = std::str::from_utf8(&text).map_err(|_| INVALID)?;
    let text = html_to_readable(html).map_err(|_| INVALID)?;
    let title = title(header, mobi).unwrap_or(fallback);
    let author = author(header.get(16 + mobi_len..).unwrap_or_default()).unwrap_or("未知作者");
    finish(LocalFormat::Mobi, title, author, split_text(&text, "正文"))
}

fn title<'a>(header: &'a [u8], mobi: &[u8]) -> Option<&'a str> {
    let start = u32_at(mobi, 68).ok()? as usize;
    let len = u32_at(mobi, 72).ok()? as usize;
    metadata(header.get(start..start.checked_add(len)?)?)
}

fn author(mut exth: &[u8]) -> Option<&str> {
    if !exth.starts_with(b"EXTH") {
        return None;
    }
    let count = u32_at(exth, 8).ok()?;
    exth = exth.get(12..u32_at(exth, 4).ok()? as usize)?;
    for _ in 0..count {
        let len = u32_at(exth, 4).ok()? as usize;
        if len < 8 {
            return None;
        }
        if u32_at(exth, 0).ok()? == 100 {
            return metadata(exth.get(8..len)?);
        }
        exth = exth.get(len..)?;
    }
    None
}

fn metadata(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?.trim();
    (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

fn strip_trailer(mut record: &[u8], flags: u16) -> ParseResult<&[u8]> {
    for _ in 0..(flags >> 1).count_ones() {
        let mut size = 0;
        let mut found = false;
        for (i, &byte) in record.iter().rev().take(4).enumerate() {
            size |= usize::from(byte & 0x7f) << (7 * i);
            if byte & 0x80 != 0 {
                if size <= i || size > record.len() {
                    return Err(INVALID);
                }
                found = true;
                break;
            }
        }
        if !found {
            return Err(INVALID);
        }
        record = &record[..record.len() - size];
    }
    if flags & 1 != 0 {
        let size = usize::from(record.last().ok_or(INVALID)? & 3) + 1;
        record = &record[..record.len().checked_sub(size).ok_or(INVALID)?];
    }
    Ok(record)
}

fn decode_palmdoc(mut input: &[u8], out: &mut Vec<u8>, limit: usize) -> ParseResult<()> {
    let start = out.len();
    let end = start + limit;
    while let Some((&byte, rest)) = input.split_first() {
        input = rest;
        match byte {
            1..=8 => {
                let count = usize::from(byte);
                if out.len() + count > end {
                    return Err(INVALID);
                }
                out.extend_from_slice(input.get(..count).ok_or(INVALID)?);
                input = &input[count..];
            }
            0x80..=0xbf => {
                let (&next, rest) = input.split_first().ok_or(INVALID)?;
                input = rest;
                let code = u16::from_be_bytes([byte, next]);
                let distance = usize::from((code >> 3) & 0x7ff);
                let count = usize::from(code & 7) + 3;
                if distance == 0 || distance > out.len() - start || out.len() + count > end {
                    return Err(INVALID);
                }
                for _ in 0..count {
                    out.push(out[out.len() - distance]);
                }
            }
            0xc0..=0xff => {
                if out.len() + 2 > end {
                    return Err(INVALID);
                }
                out.extend_from_slice(&[b' ', byte ^ 0x80]);
            }
            _ => {
                if out.len() == end {
                    return Err(INVALID);
                }
                out.push(byte);
            }
        }
    }
    Ok(())
}

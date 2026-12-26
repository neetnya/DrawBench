use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const MAX_TAG_BYTES: usize = 16 * 1024 * 1024;
const MAX_IFD_DEPTH: usize = 2;

const TAG_IMAGE_DESCRIPTION: u16 = 0x010E;
const TAG_MAKE: u16 = 0x010F;
const TAG_MODEL: u16 = 0x0110;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_SOFTWARE: u16 = 0x0131;
const TAG_DATE_TIME: u16 = 0x0132;
const TAG_ARTIST: u16 = 0x013B;
const TAG_EXIF_IFD_POINTER: u16 = 0x8769;
const TAG_USER_COMMENT: u16 = 0x9286;

/// 读取 TIFF/EXIF 块中的文本标签（IFD0 + Exif SubIFD）。
pub fn read_text_tags(tiff: &[u8]) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    let Some(little_endian) = detect_endian(tiff) else {
        return result;
    };
    let ifd_offset = read_u32(tiff, 4, little_endian) as usize;
    let mut visited = HashSet::new();
    read_ifd(tiff, ifd_offset, little_endian, 0, &mut visited, &mut result);
    result
}

/// 读取 TIFF/EXIF 块中的 Orientation (0x0112)，范围 1..=8。
pub fn read_orientation_from_tiff(tiff: &[u8]) -> Option<u16> {
    let little_endian = detect_endian(tiff)?;
    let ifd_offset = read_u32(tiff, 4, little_endian) as usize;
    if ifd_offset.checked_add(2).is_none_or(|end| end > tiff.len()) {
        return None;
    }
    let count = read_u16(tiff, ifd_offset, little_endian) as usize;
    let mut pos = ifd_offset + 2;
    for _ in 0..count {
        if pos.checked_add(12).is_none_or(|end| end > tiff.len()) {
            break;
        }
        let tag = read_u16(tiff, pos, little_endian);
        let typ = read_u16(tiff, pos + 2, little_endian);
        if tag == TAG_ORIENTATION && typ == 3 {
            let val = read_u16(tiff, pos + 8, little_endian);
            if (1..=8).contains(&val) {
                return Some(val);
            }
        }
        pos += 12;
    }
    None
}

/// 从 JPEG / WebP / TIFF 文件快速提取 EXIF Orientation（未找到或 PNG 等返回 None）。
pub fn read_image_orientation(path: &Path) -> Option<u16> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let mut head = [0u8; 12];
    let n = file.read(&mut head).ok()?;
    if n < 4 {
        return None;
    }

    // TIFF directly
    if (head[0] == b'I' && head[1] == b'I') || (head[0] == b'M' && head[1] == b'M') {
        file.seek(SeekFrom::Start(0)).ok()?;
        let mut buf = vec![0u8; 64 * 1024];
        let read = file.read(&mut buf).ok()?;
        return read_orientation_from_tiff(&buf[..read]);
    }

    // JPEG APP1
    if head[0] == 0xFF && head[1] == 0xD8 {
        file.seek(SeekFrom::Start(2)).ok()?;
        let mut b = [0u8; 1];
        loop {
            if file.read_exact(&mut b).is_err() {
                break;
            }
            if b[0] != 0xFF {
                continue;
            }
            let mut code = 0xFF;
            while code == 0xFF {
                if file.read_exact(&mut b).is_err() {
                    return None;
                }
                code = b[0];
            }
            if code == 0x00 || code == 0xD8 || code == 0x01 || (0xD0..=0xD7).contains(&code) {
                continue;
            }
            if code == 0xD9 || code == 0xDA {
                break;
            }
            let mut len_bytes = [0u8; 2];
            if file.read_exact(&mut len_bytes).is_err() {
                break;
            }
            let seg_len = u16::from_be_bytes(len_bytes) as usize;
            if seg_len < 2 {
                break;
            }
            let payload_len = seg_len - 2;
            if code == 0xE1 && payload_len <= 1024 * 1024 {
                let mut data = vec![0u8; payload_len];
                if file.read_exact(&mut data).is_err() {
                    break;
                }
                if data.len() > 6 && &data[..6] == b"Exif\0\0" {
                    if let Some(o) = read_orientation_from_tiff(&data[6..]) {
                        return Some(o);
                    }
                }
            } else if file.seek(SeekFrom::Current(payload_len as i64)).is_err() {
                break;
            }
        }
    }

    // WebP EXIF chunk
    if n >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        file.seek(SeekFrom::Start(12)).ok()?;
        let mut chunk_hdr = [0u8; 8];
        while file.read_exact(&mut chunk_hdr).is_ok() {
            let size = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]) as usize;
            if &chunk_hdr[0..4] == b"EXIF" && size <= 1024 * 1024 {
                let mut data = vec![0u8; size];
                if file.read_exact(&mut data).is_ok() {
                    let slice = if data.len() > 6 && &data[..6] == b"Exif\0\0" {
                        &data[6..]
                    } else {
                        &data[..]
                    };
                    if let Some(o) = read_orientation_from_tiff(slice) {
                        return Some(o);
                    }
                }
                break;
            } else {
                let skip = size + (size % 2);
                if file.seek(SeekFrom::Current(skip as i64)).is_err() {
                    break;
                }
            }
        }
    }

    None
}

fn detect_endian(tiff: &[u8]) -> Option<bool> {
    if tiff.len() < 8 {
        return None;
    }
    if tiff[0] == b'I' && tiff[1] == b'I' {
        Some(true)
    } else if tiff[0] == b'M' && tiff[1] == b'M' {
        Some(false)
    } else {
        None
    }
}

fn tag_name(tag: u16) -> Option<&'static str> {
    match tag {
        TAG_IMAGE_DESCRIPTION => Some("ImageDescription"),
        TAG_MAKE => Some("Make"),
        TAG_MODEL => Some("Model"),
        TAG_SOFTWARE => Some("Software"),
        TAG_DATE_TIME => Some("DateTime"),
        TAG_ARTIST => Some("Artist"),
        TAG_USER_COMMENT => Some("UserComment"),
        _ => None,
    }
}

fn read_ifd(
    tiff: &[u8],
    ifd_offset: usize,
    little_endian: bool,
    depth: usize,
    visited: &mut HashSet<usize>,
    result: &mut BTreeMap<String, String>,
) {
    if depth > MAX_IFD_DEPTH
        || !visited.insert(ifd_offset)
        || ifd_offset.checked_add(2).is_none_or(|end| end > tiff.len())
    {
        return;
    }

    let count = read_u16(tiff, ifd_offset, little_endian) as usize;
    let mut pos = ifd_offset + 2;

    for _ in 0..count {
        if pos.checked_add(12).is_none_or(|end| end > tiff.len()) {
            break;
        }
        let tag = read_u16(tiff, pos, little_endian);
        let typ = read_u16(tiff, pos + 2, little_endian);
        let value_count = read_u32(tiff, pos + 4, little_endian) as usize;
        let value_offset = read_u32(tiff, pos + 8, little_endian) as usize;

        if tag == TAG_EXIF_IFD_POINTER && value_count == 1 {
            read_ifd(tiff, value_offset, little_endian, depth + 1, visited, result);
            pos += 12;
            continue;
        }

        if let Some(name) = tag_name(tag) {
            if value_count > 0 && value_count <= MAX_TAG_BYTES {
                let data_offset = if value_count <= 4 { pos + 8 } else { value_offset };
                if let Some(end) = data_offset
                    .checked_add(value_count)
                    .filter(|&end| end <= tiff.len())
                {
                    let slice = &tiff[data_offset..end];
                    let decoded = match typ {
                        2 => Some(decode_utf8_or_latin1(slice)),
                        7 => Some(read_user_comment(slice, little_endian)),
                        _ => None,
                    };
                    if let Some(raw) = decoded {
                        let trimmed = raw.trim_matches(|c| c == '\0' || c == ' ' || c == '\r' || c == '\n');
                        if !trimmed.is_empty() && !result.contains_key(name) {
                            result.insert(name.to_string(), trimmed.to_string());
                        }
                    }
                }
            }
        }

        pos += 12;
    }
}

pub fn decode_utf8_or_latin1(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

fn read_user_comment(data: &[u8], little_endian: bool) -> String {
    if data.len() <= 8 {
        return decode_utf8_or_latin1(data);
    }
    let prefix = &data[..8];
    let payload = &data[8..];

    if prefix.starts_with(b"UNICODE") {
        let (le, slice) = if payload.len() >= 2 && payload[0] == 0xFF && payload[1] == 0xFE {
            (true, &payload[2..])
        } else if payload.len() >= 2 && payload[0] == 0xFE && payload[1] == 0xFF {
            (false, &payload[2..])
        } else {
            // A1111/piexif 常写入无 BOM 的 UTF-16BE，即使 TIFF 头是小端也按高低字节零值分布推断字节序
            let mut even_zeros = 0usize;
            let mut odd_zeros = 0usize;
            for c in payload.as_chunks::<2>().0.iter().take(128) {
                if c[0] == 0 && c[1] != 0 {
                    even_zeros += 1;
                } else if c[1] == 0 && c[0] != 0 {
                    odd_zeros += 1;
                }
            }
            let inferred_le = if even_zeros > odd_zeros {
                false
            } else if odd_zeros > even_zeros {
                true
            } else {
                little_endian
            };
            (inferred_le, payload)
        };
        let units: Vec<u16> = slice
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes(*c)
                } else {
                    u16::from_be_bytes(*c)
                }
            })
            .collect();
        return String::from_utf16_lossy(&units).trim_matches('\0').to_string();
    }

    if prefix.starts_with(b"ASCII") {
        return decode_utf8_or_latin1(payload).trim_matches('\0').to_string();
    }

    decode_utf8_or_latin1(data).trim_matches('\0').to_string()
}

fn read_u16(data: &[u8], offset: usize, little_endian: bool) -> u16 {
    if little_endian {
        u16::from_le_bytes([data[offset], data[offset + 1]])
    } else {
        u16::from_be_bytes([data[offset], data[offset + 1]])
    }
}

fn read_u32(data: &[u8], offset: usize, little_endian: bool) -> u32 {
    if little_endian {
        u32::from_le_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]])
    } else {
        u32::from_be_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]])
    }
}

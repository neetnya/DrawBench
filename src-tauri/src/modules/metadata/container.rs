use super::exif::{decode_utf8_or_latin1, read_text_tags};
use flate2::read::ZlibDecoder;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const MAX_CHUNK_BYTES: usize = 64 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: usize = 16 * 1024 * 1024;

/// 从 PNG / WebP / JPEG 容器中提取全部文本元数据块。
pub fn read_text_chunks(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let raw_file = File::open(path).map_err(|e| format!("无法打开图片：{e}"))?;
    let file_len = raw_file
        .metadata()
        .map_err(|e| format!("无法获取文件大小：{e}"))?
        .len();
    let mut file = BufReader::new(raw_file);

    let mut head = [0u8; 12];
    let n = file.read(&mut head).map_err(|e| format!("读取文件头失败：{e}"))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("定位文件失败：{e}"))?;

    if n >= 8 && &head[0..4] == b"\x89PNG" {
        return Ok(read_png(&mut file, file_len));
    }
    if n >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Ok(read_webp(&mut file, file_len));
    }
    if n >= 2 && head[0] == 0xFF && head[1] == 0xD8 {
        return Ok(read_jpeg(&mut file, file_len));
    }

    Ok(BTreeMap::new())
}

fn insert_if_absent_ci(map: &mut BTreeMap<String, String>, key: String, val: String) {
    if !map.keys().any(|k| k.eq_ignore_ascii_case(&key)) {
        map.insert(key, val);
    }
}

fn read_png<R: Read + Seek>(file: &mut R, file_len: u64) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    if file_len < 8 || file.seek(SeekFrom::Start(8)).is_err() {
        return result;
    }

    let mut hdr = [0u8; 8];
    loop {
        let Ok(chunk_start) = file.stream_position() else { break };
        if chunk_start + 12 > file_len {
            break;
        }
        if file.read_exact(&mut hdr).is_err() {
            break;
        }
        let length = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        if length > MAX_CHUNK_BYTES {
            break;
        }
        let remaining = (file_len - chunk_start - 8) as usize;
        if length > remaining {
            break;
        }
        let chunk_type = &hdr[4..8];
        if chunk_type == b"tEXt" || chunk_type == b"zTXt" || chunk_type == b"iTXt" {
            let mut data = vec![0u8; length];
            if file.read_exact(&mut data).is_ok() {
                try_add_png_text(&mut result, chunk_type, &data);
            }
        } else if chunk_type == b"IEND" {
            break;
        }

        let next = chunk_start + 8 + length as u64 + 4;
        if next > file_len || file.seek(SeekFrom::Start(next)).is_err() {
            break;
        }
    }

    result
}

fn try_add_png_text(result: &mut BTreeMap<String, String>, chunk_type: &[u8], data: &[u8]) {
    let Some(zero) = data.iter().position(|&b| b == 0) else {
        return;
    };
    if zero == 0 {
        return;
    }
    let keyword: String = data[..zero].iter().map(|&b| b as char).collect();

    let text = match chunk_type {
        b"tEXt" => {
            let raw = &data[zero + 1..];
            decode_utf8_or_latin1(raw)
        }
        b"zTXt" => {
            if zero + 2 > data.len() {
                return;
            }
            match zlib_decompress(&data[zero + 2..]) {
                Ok(s) => s,
                Err(_) => return,
            }
        }
        b"iTXt" => {
            let mut p = zero + 1;
            if p + 2 > data.len() {
                return;
            }
            let compressed = data[p] != 0;
            p += 2;
            let Some(lang_rel) = data[p..].iter().position(|&b| b == 0) else {
                return;
            };
            p += lang_rel + 1;
            let Some(trans_rel) = data[p..].iter().position(|&b| b == 0) else {
                return;
            };
            p += trans_rel + 1;
            let payload = &data[p..];
            if compressed {
                match zlib_decompress(payload) {
                    Ok(s) => s,
                    Err(_) => return,
                }
            } else {
                String::from_utf8_lossy(payload).into_owned()
            }
        }
        _ => return,
    };

    if !text.trim().is_empty() {
        insert_if_absent_ci(result, keyword, text);
    }
}

fn zlib_decompress(data: &[u8]) -> Result<String, String> {
    let mut decoder = ZlibDecoder::new(data);
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        let n = decoder.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if out.len() + n > MAX_DECOMPRESSED_BYTES {
            return Err("压缩文本块超过最大允许体积".into());
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn read_webp<R: Read + Seek>(file: &mut R, file_len: u64) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    if file_len < 12 || file.seek(SeekFrom::Start(12)).is_err() {
        return result;
    }

    let mut hdr = [0u8; 8];
    loop {
        let Ok(pos) = file.stream_position() else { break };
        if pos + 8 > file_len || file.read_exact(&mut hdr).is_err() {
            break;
        }
        let fourcc = &hdr[0..4];
        let size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        if size > MAX_CHUNK_BYTES {
            break;
        }
        let data_start = pos + 8;
        if size as u64 > file_len - data_start {
            break;
        }

        if fourcc == b"EXIF" {
            let mut data = vec![0u8; size];
            if file.read_exact(&mut data).is_ok() {
                let slice = if has_exif_header(&data) {
                    &data[6..]
                } else {
                    &data[..]
                };
                add_exif_text(&mut result, slice);
            }
        } else if fourcc == b"XMP " {
            let mut data = vec![0u8; size];
            if file.read_exact(&mut data).is_ok() {
                let xmp = String::from_utf8_lossy(&data)
                    .trim_matches(|c| c == '\0' || c == ' ' || c == '\r' || c == '\n')
                    .to_string();
                if !xmp.is_empty() {
                    insert_if_absent_ci(&mut result, "XMP".into(), xmp);
                }
            }
        }

        let pad = (size as u64) & 1;
        let Some(next) = data_start.checked_add(size as u64).and_then(|v| v.checked_add(pad)) else {
            break;
        };
        if next < data_start || next > file_len || file.seek(SeekFrom::Start(next)).is_err() {
            break;
        }
    }

    result
}

fn read_jpeg<R: Read + Seek>(file: &mut R, file_len: u64) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    if file_len < 2 || file.seek(SeekFrom::Start(2)).is_err() {
        return result;
    }

    let mut b = [0u8; 1];
    while file.stream_position().unwrap_or(file_len) + 2 <= file_len {
        if file.read_exact(&mut b).is_err() {
            break;
        }
        if b[0] != 0xFF {
            continue;
        }
        let mut code = 0xFF;
        while code == 0xFF {
            if file.read_exact(&mut b).is_err() {
                return result;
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
        let length = u16::from_be_bytes(len_bytes) as usize;
        if length < 2 {
            break;
        }
        let payload_len = length - 2;
        let cur = file.stream_position().unwrap_or(file_len);
        if payload_len as u64 > file_len - cur {
            break;
        }

        if code != 0xE1 && code != 0xFE {
            if file.seek(SeekFrom::Current(payload_len as i64)).is_err() {
                break;
            }
            continue;
        }

        let mut data = vec![0u8; payload_len];
        if payload_len > 0 && file.read_exact(&mut data).is_err() {
            break;
        }

        if code == 0xE1 && has_exif_header(&data) {
            add_exif_text(&mut result, &data[6..]);
        } else if code == 0xE1
            && data.len() > 29
            && data[28] == 0
            && String::from_utf8_lossy(&data[..28]).contains("ns.adobe.com/xap/1.0")
        {
            let xmp = String::from_utf8_lossy(&data[29..])
                .trim_matches('\0')
                .to_string();
            if !xmp.is_empty() {
                insert_if_absent_ci(&mut result, "XMP".into(), xmp);
            }
        } else if code == 0xFE {
            let slice = if data.len() >= 3 && data[0] == 0xEF && data[1] == 0xBB && data[2] == 0xBF {
                &data[3..]
            } else {
                &data[..]
            };
            let comment = String::from_utf8_lossy(slice).into_owned();
            if !comment.trim().is_empty() {
                insert_if_absent_ci(&mut result, "Comment".into(), comment);
            }
        }
    }

    result
}

fn has_exif_header(data: &[u8]) -> bool {
    data.len() > 6 && &data[..6] == b"Exif\0\0"
}

fn add_exif_text(result: &mut BTreeMap<String, String>, tiff: &[u8]) {
    for (k, v) in read_text_tags(tiff) {
        let key = format!("EXIF:{k}");
        insert_if_absent_ci(result, key, v);
    }
}

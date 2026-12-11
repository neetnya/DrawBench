use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub const ALL_IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "webp", "bmp", "gif", "tif", "tiff",
];

pub const METADATA_EXTS: &[&str] = &["png", "jpg", "jpeg", "jfif", "webp"];

pub const TAGGABLE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"];

pub fn matches_ext(path: &Path, allowed: &[&str]) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    allowed.iter().any(|a| ext.eq_ignore_ascii_case(a))
}

/// 自然排序比较（让 "2.png" 排在 "10.png" 前面，与资源管理器一致）。
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();

    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut na = String::new();
                    while let Some(&c) = ia.peek() {
                        if c.is_ascii_digit() {
                            na.push(c);
                            ia.next();
                        } else {
                            break;
                        }
                    }
                    let mut nb = String::new();
                    while let Some(&c) = ib.peek() {
                        if c.is_ascii_digit() {
                            nb.push(c);
                            ib.next();
                        } else {
                            break;
                        }
                    }

                    let sa = na.trim_start_matches('0');
                    let sb = nb.trim_start_matches('0');
                    let num_ord = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb));
                    if num_ord != Ordering::Equal {
                        return num_ord;
                    }
                    let len_ord = na.len().cmp(&nb.len());
                    if len_ord != Ordering::Equal {
                        return len_ord;
                    }
                } else {
                    let la = ca.to_lowercase();
                    let lb = cb.to_lowercase();
                    let char_ord = la.cmp(lb);
                    if char_ord != Ordering::Equal {
                        return char_ord;
                    }
                    ia.next();
                    ib.next();
                }
            }
        }
    }
}

pub struct ScanOptions<'a> {
    pub recursive: bool,
    pub extensions: &'a [&'a str],
    pub skip_underscore_dirs: bool,
}

impl Default for ScanOptions<'_> {
    fn default() -> Self {
        Self {
            recursive: false,
            extensions: ALL_IMAGE_EXTS,
            skip_underscore_dirs: false,
        }
    }
}

pub fn scan_images(folder: &Path, options: &ScanOptions<'_>) -> Vec<PathBuf> {
    if !folder.is_dir() {
        return Vec::new();
    }

    let max_depth = if options.recursive { usize::MAX } else { 1 };
    let mut results = Vec::new();

    let walker = WalkDir::new(folder).max_depth(max_depth).into_iter();
    for entry in walker.filter_entry(|e| {
        if e.depth() == 0 {
            return true;
        }
        if options.skip_underscore_dirs && e.file_type().is_dir() {
            if let Some(name) = e.file_name().to_str() {
                if name.starts_with('.') || name.starts_with('_') {
                    return false;
                }
            }
        }
        true
    }) {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !options.extensions.is_empty() && !matches_ext(path, options.extensions) {
            continue;
        }
        results.push(path.to_path_buf());
    }

    results.sort_by(|a, b| {
        natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
    });
    results
}

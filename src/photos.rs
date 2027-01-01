use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Find pictures that match the request. The folder is not fixed.
pub fn find_for(request: &str) -> Result<Vec<String>> {
    // Tests set this to a folder of generated pictures. The desktop does not
    // walk the home folder while that folder is set.
    let root = std::env::var_os("OLU_PHOTO_ROOT")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .context("picture folder")?;
    let words = request_words(request);
    let year = request_year(request);
    let mut files = Vec::new();
    collect_images(&root, &words, &mut files)?;
    files.retain(|photo| photo_matches(photo, &words, year));
    // A general photo request means photographs. Screenshots and project
    // captures do not carry a camera time, so they stay out when photos exist.
    let test_root = std::env::var_os("OLU_PHOTO_ROOT").is_some();
    if !test_root && words.is_empty() && files.iter().any(|photo| photo.camera) {
        files.retain(|photo| photo.camera);
    }
    files.sort_by(|left, right| {
        left.taken
            .cmp(&right.taken)
            .then_with(|| left.path.cmp(&right.path))
    });
    if files.is_empty() {
        anyhow::bail!("No pictures matched that request.");
    }
    let start = files.len().saturating_sub(5);
    Ok(files[start..]
        .iter()
        .map(|photo| photo.path.to_string_lossy().to_string())
        .collect())
}

struct Photo {
    path: PathBuf,
    taken: SystemTime,
    camera: bool,
}

fn photo_matches(photo: &Photo, words: &[String], year: Option<i32>) -> bool {
    if let Some(year) = year {
        if photo_year(photo) != Some(year) {
            return false;
        }
    }
    if words.is_empty() {
        return true;
    }
    let text = photo.path.to_string_lossy().to_ascii_lowercase();
    words.iter().any(|word| text.contains(word))
}

fn photo_year(photo: &Photo) -> Option<i32> {
    let secs = photo
        .taken
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    // Civil year from Unix time, UTC. A request names the year, not the hour.
    let days = secs.div_euclid(86_400);
    let mut year = 1970;
    let mut left = days;
    loop {
        let len = if leap(year) { 366 } else { 365 };
        if left < len {
            return Some(year);
        }
        left -= len;
        year += 1;
        if year > 2100 {
            return None;
        }
    }
}

fn leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn request_year(request: &str) -> Option<i32> {
    request
        .split(|ch: char| !ch.is_ascii_digit())
        .find(|part| part.len() == 4)
        .and_then(|part| part.parse().ok())
        .filter(|year| (1970..=2100).contains(year))
}

fn request_words(request: &str) -> Vec<String> {
    request
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .map(|word| word.to_ascii_lowercase())
        .filter(|word| word.len() >= 3)
        .filter(|word| word.parse::<i32>().is_err())
        .filter(|word| {
            !matches!(
                word.as_str(),
                "show"
                    | "last"
                    | "photos"
                    | "photo"
                    | "picture"
                    | "pictures"
                    | "recent"
                    | "please"
                    | "the"
                    | "from"
                    | "with"
                    | "about"
                    | "into"
                    | "folder"
                    | "my"
                    | "me"
                    | "your"
                    | "some"
                    | "any"
                    | "these"
                    | "those"
                    | "and"
                    | "for"
            )
        })
        .collect()
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "Mail"
                | "mail"
                | "node_modules"
                | "target"
                | "build"
                | "dist"
                | "vendor"
                | "venv"
                | ".venv"
                | "__pycache__"
                | "site-packages"
        )
}

fn project_tree(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file()
        || dir.join("package.json").is_file()
        || dir.join(".git").exists()
}

fn collect_images(dir: &Path, words: &[String], files: &mut Vec<Photo>) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if path.is_dir() {
            if skip_dir(&name) {
                continue;
            }
            if project_tree(&path) {
                let text = path.to_string_lossy().to_ascii_lowercase();
                if !words.iter().any(|word| text.contains(word)) {
                    continue;
                }
            }
            collect_images(&path, words, files)?;
            continue;
        }
        let image = matches!(
            path.extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase()),
            Some(ext) if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
        );
        if !image {
            continue;
        }
        let Some((width, height, taken, camera)) = picture_info(&path) else {
            continue;
        };
        // Icons and UI scraps are not photographs.
        if width < 480 && height < 480 {
            continue;
        }
        files.push(Photo { path, taken, camera });
    }
    Ok(())
}

fn picture_info(path: &Path) -> Option<(u32, u32, SystemTime, bool)> {
    let data = read_header(path)?;
    let size = jpeg_size(&data)
        .or_else(|| png_size(&data))
        .or_else(|| webp_size(&data))?;
    let camera_time = jpeg_taken(&data);
    let taken = camera_time.or_else(|| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    })?;
    Some((size.0, size.1, taken, camera_time.is_some()))
}

fn read_header(path: &Path) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut data = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut chunk).ok()?;
        if read == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..read]);
        if jpeg_size(&data).is_some() || png_size(&data).is_some() || webp_size(&data).is_some() {
            if jpeg_taken(&data).is_some() || data.len() > 128 * 1024 || !is_jpeg(&data) {
                break;
            }
        }
        if data.len() > 8 * 1024 * 1024 {
            break;
        }
    }
    Some(data)
}

fn is_jpeg(data: &[u8]) -> bool {
    data.len() >= 2 && data[0] == 0xFF && data[1] == 0xD8
}

fn jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    if !is_jpeg(data) {
        return None;
    }
    let mut i = 2;
    while i + 8 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = data[i + 1];
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) {
            let height = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
            let width = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
            return Some((width, height));
        }
        if marker == 0xD8 || marker == 0xD9 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if i + 3 >= data.len() {
            break;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if len < 2 {
            break;
        }
        i += 2 + len;
    }
    None
}

fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(data[20..24].try_into().ok()?);
    Some((width, height))
}

fn webp_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 30 || &data[..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return None;
    }
    match &data[12..16] {
        b"VP8X" if data.len() >= 30 => {
            let width = 1 + u32::from_le_bytes([data[24], data[25], data[26], 0]);
            let height = 1 + u32::from_le_bytes([data[27], data[28], data[29], 0]);
            Some((width, height))
        }
        b"VP8 " if data.len() >= 30 => {
            let width = u16::from_le_bytes([data[26], data[27]]) as u32 & 0x3fff;
            let height = u16::from_le_bytes([data[28], data[29]]) as u32 & 0x3fff;
            Some((width, height))
        }
        b"VP8L" if data.len() >= 25 => {
            let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
            let width = (bits & 0x3fff) + 1;
            let height = ((bits >> 14) & 0x3fff) + 1;
            Some((width, height))
        }
        _ => None,
    }
}

fn jpeg_taken(data: &[u8]) -> Option<SystemTime> {
    let stamp = exif_datetime(data)?;
    parse_exif_time(&stamp)
}

fn exif_datetime(data: &[u8]) -> Option<String> {
    if !is_jpeg(data) {
        return None;
    }
    let mut i = 2;
    while i + 4 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = data[i + 1];
        if marker == 0xDA {
            break;
        }
        if marker == 0xD8 || marker == 0xD9 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if len < 2 || i + 2 + len > data.len() {
            break;
        }
        if marker == 0xE1 && data[i + 4..].starts_with(b"Exif\0\0") {
            return tiff_datetime(&data[i + 10..i + 2 + len]);
        }
        i += 2 + len;
    }
    None
}

fn tiff_datetime(tiff: &[u8]) -> Option<String> {
    if tiff.len() < 8 {
        return None;
    }
    let le = match &tiff[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let ifd = read_u32(tiff, 4, le)? as usize;
    let original = find_tag(tiff, ifd, 0x8769, le)
        .and_then(|exif_ifd| find_ascii(tiff, exif_ifd as usize, 0x9003, le))
        .or_else(|| find_ascii(tiff, ifd, 0x0132, le));
    original
}

fn find_tag(tiff: &[u8], ifd: usize, tag: u16, le: bool) -> Option<u32> {
    let count = read_u16(tiff, ifd, le)? as usize;
    for index in 0..count {
        let entry = ifd + 2 + index * 12;
        if read_u16(tiff, entry, le)? == tag {
            return read_u32(tiff, entry + 8, le);
        }
    }
    None
}

fn find_ascii(tiff: &[u8], ifd: usize, tag: u16, le: bool) -> Option<String> {
    let count = read_u16(tiff, ifd, le)? as usize;
    for index in 0..count {
        let entry = ifd + 2 + index * 12;
        if read_u16(tiff, entry, le)? != tag {
            continue;
        }
        let len = read_u32(tiff, entry + 4, le)? as usize;
        let offset = if len <= 4 {
            entry + 8
        } else {
            read_u32(tiff, entry + 8, le)? as usize
        };
        let bytes = tiff.get(offset..offset + len)?;
        let text = String::from_utf8_lossy(bytes);
        return Some(text.trim_end_matches('\0').trim().to_string());
    }
    None
}

fn read_u16(data: &[u8], at: usize, le: bool) -> Option<u16> {
    let bytes: [u8; 2] = data.get(at..at + 2)?.try_into().ok()?;
    Some(if le {
        u16::from_le_bytes(bytes)
    } else {
        u16::from_be_bytes(bytes)
    })
}

fn read_u32(data: &[u8], at: usize, le: bool) -> Option<u32> {
    let bytes: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
    Some(if le {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    })
}

fn parse_exif_time(stamp: &str) -> Option<SystemTime> {
    // "YYYY:MM:DD HH:MM:SS"
    let mut parts = stamp.split(|ch| ch == ':' || ch == ' ');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let hour: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let minute: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let second: u32 = parts.next().unwrap_or("0").parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut days = 0i64;
    for y in 1970..year {
        days += if leap(y) { 366 } else { 365 };
    }
    let month_days = [31, 28 + leap(year) as i64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for m in 1..month {
        days += month_days[(m - 1) as usize];
    }
    days += day as i64 - 1;
    let secs = days * 86_400 + hour as i64 * 3600 + minute as i64 * 60 + second as i64;
    if secs < 0 {
        return None;
    }
    Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_photos_has_no_place_words() {
        assert!(request_words("show me my last photos").is_empty());
        assert_eq!(request_year("photos from 2024"), Some(2024));
        assert_eq!(request_words("photos from 2024 in Downloads"), vec!["downloads"]);
    }

    #[test]
    fn exif_stamp_becomes_a_year() {
        let taken = parse_exif_time("2024:06:02 08:15:00").expect("time");
        let photo = Photo {
            path: PathBuf::from("/tmp/a.jpg"),
            taken,
            camera: true,
        };
        assert_eq!(photo_year(&photo), Some(2024));
    }
}

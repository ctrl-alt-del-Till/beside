//! Album cover cache: extracts cover art and stores downscaled JPEG thumbnails.
//!
//! Files are content-addressed (`<hash>_<size>.jpg`), so identical covers are stored once
//! and the frontend may cache them forever.

use image::codecs::jpeg::JpegEncoder;
use lofty::file::TaggedFileExt;
use lofty::picture::{Picture, PictureType};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Thumbnail sizes: longest edge in pixels and file suffix.
/// `l` for album header and grid, `s` for player bar, lists and search.
pub const SIZES: &[(u32, &str)] = &[(600, "l"), (160, "s")];
const JPEG_QUALITY: u8 = 85;

/// Image files in the album folder that count as cover, in order of preference (lowercase stems).
const FOLDER_IMAGE_STEMS: &[&str] = &["cover", "folder", "front", "album", "albumart", "albumartsmall"];
const FOLDER_IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// Finds cover art for a track: embedded front cover, any embedded picture, then a folder image.
pub fn find_source(track: &Path) -> Option<Vec<u8>> {
    if let Ok(file) = lofty::read_from_path(track) {
        let pictures: Vec<&Picture> = file.tags().iter().flat_map(|t| t.pictures()).collect();
        let best = pictures
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront)
            .or_else(|| pictures.first());
        if let Some(p) = best {
            return Some(p.data().to_vec());
        }
    }
    folder_image(track.parent()?).and_then(|p| fs::read(p).ok())
}

fn folder_image(dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<(usize, PathBuf)> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            let rank = FOLDER_IMAGE_STEMS.iter().position(|s| *s == stem)?;
            FOLDER_IMAGE_EXTENSIONS.contains(&ext.as_str()).then_some((rank, path))
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next().map(|(_, p)| p)
}

/// Stores thumbnails for the image and returns its cache key.
pub fn store(cache_dir: &Path, bytes: &[u8]) -> Result<String, String> {
    let key = format!("{:016x}", fnv1a64(bytes));
    if SIZES.iter().all(|(_, s)| file_path(cache_dir, &key, s).exists()) {
        return Ok(key);
    }
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    for &(edge, suffix) in SIZES {
        let thumb = if img.width().max(img.height()) > edge { img.thumbnail(edge, edge) } else { img.clone() };
        let path = file_path(cache_dir, &key, suffix);
        // Write to a temp file first so a crash never leaves a half-written thumbnail.
        let tmp = path.with_extension("tmp");
        let file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        thumb
            .to_rgb8()
            .write_with_encoder(JpegEncoder::new_with_quality(std::io::BufWriter::new(file), JPEG_QUALITY))
            .map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    }
    Ok(key)
}

pub fn file_path(cache_dir: &Path, key: &str, suffix: &str) -> PathBuf {
    cache_dir.join(format!("{key}_{suffix}.jpg"))
}

/// Accepts only names this module writes, e.g. `0123456789abcdef_l.jpg`.
pub fn is_valid_file_name(name: &str) -> bool {
    let Some((key, rest)) = name.split_once('_') else { return false };
    key.len() == 16
        && key.bytes().all(|b| b.is_ascii_hexdigit())
        && SIZES.iter().any(|(_, s)| rest == format!("{s}.jpg"))
}

/// Deletes all cached sizes of one key.
pub fn remove(cache_dir: &Path, key: &str) {
    for &(_, suffix) in SIZES {
        let _ = fs::remove_file(file_path(cache_dir, key, suffix));
    }
}

/// Deletes cached files whose key is not in `keep`.
pub fn cleanup(cache_dir: &Path, keep: &HashSet<String>) {
    let Ok(entries) = fs::read_dir(cache_dir) else { return };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let key = name.split('_').next().unwrap_or_default();
        if !keep.contains(key) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Main colour of a cached cover as `#rrggbb`, used to tint the album header and, optionally, the accent.
pub fn color(cache_dir: &Path, key: &str) -> Option<String> {
    if key.len() != 16 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let img = image::open(file_path(cache_dir, key, "s")).ok()?.to_rgb8();
    let (r, g, b) = dominant(img.pixels().map(|p| (p[0], p[1], p[2])))?;
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// The colour that stands out: the most weighted hue bucket (12 buckets, saturated pixels count more),
/// if it covers at least 3 % of the picture; otherwise the average grey. Near-black and near-white
/// pixels (borders, backgrounds) are ignored; a picture made only of them has no colour.
fn dominant(pixels: impl Iterator<Item = (u8, u8, u8)>) -> Option<(u8, u8, u8)> {
    const BUCKETS: usize = 12;
    let mut weight = [0f64; BUCKETS];
    let mut count = [0u32; BUCKETS];
    let mut sum = [[0f64; 3]; BUCKETS];
    let (mut grey, mut grey_n, mut considered) = ([0f64; 3], 0u32, 0u32);
    for (r, g, b) in pixels {
        let (rf, gf, bf) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
        let (max, min) = (rf.max(gf).max(bf), rf.min(gf).min(bf));
        let l = (max + min) / 2.0;
        if !(0.08..=0.94).contains(&l) {
            continue;
        }
        considered += 1;
        let s = if max == min { 0.0 } else { (max - min) / (1.0 - (2.0 * l - 1.0).abs()) };
        if s < 0.18 {
            grey = [grey[0] + rf, grey[1] + gf, grey[2] + bf];
            grey_n += 1;
            continue;
        }
        let d = max - min;
        let h = if max == rf {
            ((gf - bf) / d).rem_euclid(6.0)
        } else if max == gf {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        } / 6.0;
        let i = ((h * BUCKETS as f64) as usize).min(BUCKETS - 1);
        let w = s * (1.0 - (2.0 * l - 1.0).abs());
        weight[i] += w;
        count[i] += 1;
        sum[i] = [sum[i][0] + rf * w, sum[i][1] + gf * w, sum[i][2] + bf * w];
    }
    if considered == 0 {
        return None;
    }
    let to_u8 = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let best = (0..BUCKETS).max_by(|&a, &b| weight[a].total_cmp(&weight[b]))?;
    if count[best] as f64 >= considered as f64 * 0.03 && weight[best] > 0.0 {
        let w = weight[best];
        return Some((to_u8(sum[best][0] / w), to_u8(sum[best][1] / w), to_u8(sum[best][2] / w)));
    }
    (grey_n > 0).then(|| {
        let n = grey_n as f64;
        (to_u8(grey[0] / n), to_u8(grey[1] / n), to_u8(grey[2] / n))
    })
}

#[tauri::command]
pub async fn cover_color(key: String, lib: tauri::State<'_, super::Library>) -> Result<Option<String>, String> {
    let dir = lib.cover_dir.clone();
    tauri::async_runtime::spawn_blocking(move || color(&dir, &key)).await.map_err(|e| e.to_string())
}

/// Stable 64-bit FNV-1a hash (std's hasher is not guaranteed stable across releases).
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb([245, 165, 36]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn store_creates_downscaled_thumbnails_once() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = png(1200, 1000);
        let key = store(dir.path(), &bytes).unwrap();
        assert_eq!(key, store(dir.path(), &bytes).unwrap());

        let large = image::open(file_path(dir.path(), &key, "l")).unwrap();
        let small = image::open(file_path(dir.path(), &key, "s")).unwrap();
        assert_eq!((large.width(), large.height()), (600, 500));
        assert_eq!(small.width(), 160);
    }

    #[test]
    fn small_images_are_not_upscaled() {
        let dir = tempfile::tempdir().unwrap();
        let key = store(dir.path(), &png(100, 100)).unwrap();
        assert_eq!(image::open(file_path(dir.path(), &key, "l")).unwrap().width(), 100);
    }

    #[test]
    fn invalid_image_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(store(dir.path(), b"not an image").is_err());
    }

    #[test]
    fn folder_image_preference() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Folder.JPG"), png(10, 10)).unwrap();
        fs::write(dir.path().join("back.jpg"), png(10, 10)).unwrap();
        assert_eq!(folder_image(dir.path()).unwrap().file_name().unwrap(), "Folder.JPG");
        fs::write(dir.path().join("cover.png"), png(10, 10)).unwrap();
        assert_eq!(folder_image(dir.path()).unwrap().file_name().unwrap(), "cover.png");
    }

    #[test]
    fn dominant_colour_prefers_the_vivid_part() {
        // 80 % white background, 20 % red: the red wins, the white is ignored.
        let px = std::iter::repeat_n((255, 255, 255), 80).chain(std::iter::repeat_n((200, 30, 30), 20));
        let (r, g, b) = dominant(px).unwrap();
        assert!(r > 150 && g < 60 && b < 60, "{r} {g} {b}");
    }

    #[test]
    fn dominant_colour_of_grey_and_black_covers() {
        let grey = std::iter::repeat_n((120, 120, 120), 50);
        assert_eq!(dominant(grey), Some((120, 120, 120)));
        assert_eq!(dominant(std::iter::repeat_n((0, 0, 0), 50)), None);
        // A few coloured specks on grey do not count.
        let specks = std::iter::repeat_n((120, 120, 120), 99).chain(std::iter::once((0, 0, 255)));
        assert_eq!(dominant(specks), Some((120, 120, 120)));
    }

    #[test]
    fn file_name_validation() {
        assert!(is_valid_file_name("0123456789abcdef_l.jpg"));
        assert!(is_valid_file_name("0123456789abcdef_s.jpg"));
        assert!(!is_valid_file_name("../secret_l.jpg"));
        assert!(!is_valid_file_name("0123456789abcdef_x.jpg"));
        assert!(!is_valid_file_name("0123456789abcdeg_l.jpg"));
    }

    #[test]
    fn cleanup_keeps_only_referenced_keys() {
        let dir = tempfile::tempdir().unwrap();
        let keep = store(dir.path(), &png(10, 10)).unwrap();
        let drop = store(dir.path(), &png(20, 20)).unwrap();
        cleanup(dir.path(), &HashSet::from([keep.clone()]));
        assert!(file_path(dir.path(), &keep, "l").exists());
        assert!(!file_path(dir.path(), &drop, "l").exists());
    }
}

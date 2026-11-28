use image::ImageFormat;
use pelite::pe32::Pe as Pe32;
use pelite::pe64::Pe as Pe64;
use pelite::resources::group::GroupIcon;
use pelite::{FileMap, PeFile, Wrap};
use std::fs;
use std::path::{Path, PathBuf};

const PNG_MAGIC: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

const LOCAL_LOGO_CANDIDATES: &[&str] = &[
    "storelogo.png",
    "logo.png",
    "square150x150logo.png",
    "square44x44logo.png",
    "smalllogo.png",
    "icon.png",
    "appicon.png",
    "game.png",
    "cover.png",
    "icon.ico",
    "game.ico",
    "app.ico",
    "logo.ico",
    "folder.jpg",
    "cover.jpg",
    "logo.jpg",
];

pub fn icons_cache_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GameVault").join("icons")
}

/// Extract or locate a crisp PNG logo/icon for a game and cache it in `%LOCALAPPDATA%\GameVault\icons\`.
/// Priority:
/// 1. Cached PNG already on disk
/// 2. High-res embedded icon from the main `.exe` (via `pelite` PE resource table)
/// 3. Local logo image inside game folder or depth-1 subfolder (`Storelogo.png`, `Logo.png`, `*.ico`, etc.)
/// 4. Any resolution embedded icon from `.exe`
pub fn extract_game_icon(
    game_id: &str,
    game_dir: &Path,
    executable: Option<&Path>,
) -> Option<PathBuf> {
    let cache_dir = icons_cache_dir();
    let target_png = cache_dir.join(format!("{game_id}.png"));

    if target_png.is_file() && fs::metadata(&target_png).is_ok_and(|m| m.len() > 64) {
        return Some(target_png);
    }

    let _ = fs::create_dir_all(&cache_dir);

    // 1. Try high-res icon (>= 48px) from main executable
    if let Some(exe) = executable {
        if let Some((png_bytes, dim)) = extract_best_exe_icon_png(exe) {
            if dim >= 48 && fs::write(&target_png, &png_bytes).is_ok() {
                return Some(target_png);
            }
            // Keep lower-res fallback in case no local logo image is found
            if let Some(local_png) = extract_local_logo_png(game_dir) {
                if fs::write(&target_png, &local_png).is_ok() {
                    return Some(target_png);
                }
            }
            if fs::write(&target_png, &png_bytes).is_ok() {
                return Some(target_png);
            }
        }
    }

    // 2. Fallback: local logo image or .ico file inside game directory
    if let Some(local_png) = extract_local_logo_png(game_dir) {
        if fs::write(&target_png, &local_png).is_ok() {
            return Some(target_png);
        }
    }

    None
}

/// Returns `(png_bytes, pixel_dimension)` of the highest-quality decodable icon embedded in a Windows `.exe`.
fn extract_best_exe_icon_png(exe_path: &Path) -> Option<(Vec<u8>, u32)> {
    let map = FileMap::open(exe_path).ok()?;
    let pe = PeFile::from_bytes(&map).ok()?;
    let resources = match pe {
        Wrap::T64(p) => Pe64::resources(p).ok()?,
        Wrap::T32(p) => Pe32::resources(p).ok()?,
    };

    // Gather candidate icon frames across first few groups, sorted by quality descending
    let mut entries: Vec<(Vec<u8>, u32, u32, u8, u8, u8, u16, u16)> = Vec::new();
    for (_name, group) in resources.icons().filter_map(Result::ok).take(3) {
        collect_group_entries(&group, &mut entries);
        if entries.iter().any(|e| e.1 >= 64) {
            break;
        }
    }
    entries.sort_by(|a, b| b.2.cmp(&a.2));

    for (raw_bytes, dim, _score, width, height, color_count, planes, bit_count) in entries {
        // Modern Vista+ 256x256 icon frames are already raw PNG bytes — validate & save directly!
        if raw_bytes.starts_with(PNG_MAGIC) {
            if image::load_from_memory_with_format(&raw_bytes, ImageFormat::Png).is_ok() {
                return Some((raw_bytes, dim));
            }
        }

        // Classic BMP/DIB icon frame: wrap into a valid single-entry `.ico` container and decode via `image`
        let ico_bytes = wrap_single_ico(width, height, color_count, planes, bit_count, &raw_bytes);
        if let Ok(img) = image::load_from_memory_with_format(&ico_bytes, ImageFormat::Ico) {
            let mut out = Vec::new();
            let mut cursor = std::io::Cursor::new(&mut out);
            if img.write_to(&mut cursor, ImageFormat::Png).is_ok() {
                return Some((out, img.width().max(img.height())));
            }
        }
    }

    None
}

fn collect_group_entries(
    group: &GroupIcon<'_>,
    out: &mut Vec<(Vec<u8>, u32, u32, u8, u8, u8, u16, u16)>,
) {
    for entry in group.entries() {
        let Ok(bytes) = group.image(entry.nId) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let w = if entry.bWidth == 0 {
            256u32
        } else {
            entry.bWidth as u32
        };
        let h = if entry.bHeight == 0 {
            256u32
        } else {
            entry.bHeight as u32
        };
        let dim = w.max(h);
        let bpp = if entry.wBitCount == 0 {
            32u32
        } else {
            entry.wBitCount as u32
        };
        let png_bonus = if bytes.starts_with(PNG_MAGIC) { 500 } else { 0 };
        let score = dim * 100 + bpp * 5 + png_bonus;

        out.push((
            bytes.to_vec(),
            dim,
            score,
            entry.bWidth,
            entry.bHeight,
            entry.bColorCount,
            entry.wPlanes,
            entry.wBitCount,
        ));
    }
}

/// Build a standard 1-image Windows `.ico` binary from a `GRPICONDIRENTRY` + raw `RT_ICON` payload.
pub fn wrap_single_ico(
    width: u8,
    height: u8,
    color_count: u8,
    planes: u16,
    bit_count: u16,
    payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(22 + payload.len());
    // ICONDIR header (6 bytes): reserved=0, type=1 (icon), count=1
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY (16 bytes)
    out.push(width);
    out.push(height);
    out.push(color_count);
    out.push(0); // reserved
    out.extend_from_slice(&planes.to_le_bytes());
    out.extend_from_slice(&bit_count.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes()); // data offset
    out.extend_from_slice(payload);
    out
}

fn extract_local_logo_png(game_dir: &Path) -> Option<Vec<u8>> {
    let mut dirs_to_check = vec![game_dir.to_path_buf()];
    if let Ok(rd) = fs::read_dir(game_dir) {
        for entry in rd.flatten().take(8) {
            let p = entry.path();
            if p.is_dir() {
                dirs_to_check.push(p);
            }
        }
    }

    // Pass 1: well-known logo filenames (Storelogo.png, Logo.png, icon.ico, etc.)
    for dir in &dirs_to_check {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        let mut by_lc = std::collections::HashMap::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    by_lc.insert(name.to_ascii_lowercase(), p);
                }
            }
        }
        for wanted in LOCAL_LOGO_CANDIDATES {
            if let Some(path) = by_lc.get(*wanted) {
                if let Some(png) = convert_image_file_to_png(path) {
                    return Some(png);
                }
            }
        }
        // Pass 2: any `.ico` file in directory
        for (name, path) in &by_lc {
            if name.ends_with(".ico") && !name.contains("unins") {
                if let Some(png) = convert_image_file_to_png(path) {
                    return Some(png);
                }
            }
        }
    }

    None
}

fn convert_image_file_to_png(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    // Guard against reading huge multi-MB textures by accident
    if meta.len() == 0 || meta.len() > 8 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.starts_with(PNG_MAGIC) {
        if let Ok(img) = image::load_from_memory_with_format(&bytes, ImageFormat::Png) {
            // Downscale overly large splash images to crisp 128x128 thumbnail
            if img.width() <= 256 && img.height() <= 256 {
                return Some(bytes);
            }
            let resized = img.thumbnail(128, 128);
            let mut out = Vec::new();
            let mut cursor = std::io::Cursor::new(&mut out);
            resized.write_to(&mut cursor, ImageFormat::Png).ok()?;
            return Some(out);
        }
    }

    let img = image::load_from_memory(&bytes).ok()?;
    let img = if img.width() > 256 || img.height() > 256 {
        img.thumbnail(128, 128)
    } else {
        img
    };
    let mut out = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut out);
    img.write_to(&mut cursor, ImageFormat::Png).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_single_ico_header_correctly() {
        let payload = vec![1u8, 2, 3, 4];
        let ico = wrap_single_ico(48, 48, 0, 1, 32, &payload);
        assert_eq!(ico.len(), 26);
        // Header: 0, 0, 1, 0, 1, 0
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
        // Width, Height
        assert_eq!(ico[6], 48);
        assert_eq!(ico[7], 48);
        // Offset = 22
        assert_eq!(u32::from_le_bytes([ico[18], ico[19], ico[20], ico[21]]), 22);
        assert_eq!(&ico[22..], &payload[..]);
    }
}

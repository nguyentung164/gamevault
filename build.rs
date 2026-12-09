//! Build script for GameVault:
//! 1. Generates a crisp multi-size Windows icon (`assets/gamevault.ico`: 16, 32, 48, 64 px)
//!    with our signature Arc Warm terracotta gradient squircle + stylized vault/controller emblem.
//! 2. On Windows MSVC, compiles a Win32 `.res` file via Windows SDK `rc.exe` and embeds the icon
//!    natively inside `gamevault.exe` so Explorer, Taskbar, Alt+Tab, and System Tray all display it!

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/gamevault.ico");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let assets_dir = manifest_dir.join("assets");
    let _ = fs::create_dir_all(&assets_dir);
    let ico_path = assets_dir.join("gamevault.ico");

    // Preserve our curated multi-resolution Emerald Vault Cube icon (`assets/gamevault.ico`: 16..256px).
    // Only synthesize the procedural fallback if the checked-in icon file is missing.
    let has_curated_ico = fs::metadata(&ico_path)
        .map(|m| m.is_file() && m.len() >= 1024)
        .unwrap_or(false);
    if !has_curated_ico {
        if let Err(err) = generate_gamevault_ico(&ico_path) {
            println!("cargo:warning=Could not generate assets/gamevault.ico: {err}");
            return;
        }
    }

    #[cfg(target_os = "windows")]
    embed_windows_icon(&ico_path);
}

#[cfg(target_os = "windows")]
fn embed_windows_icon(ico_path: &Path) {
    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=Windows SDK rc.exe not found; skipping native .exe icon embed");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_file = out_dir.join("gamevault.rc");
    let res_file = out_dir.join("gamevault.res");
    let escaped_ico = ico_path.to_string_lossy().replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{escaped_ico}\"\r\n");

    if fs::write(&rc_file, rc_content).is_err() {
        return;
    }

    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    if let Ok(st) = status {
        if st.success() && res_file.is_file() {
            println!("cargo:rustc-link-arg-bin=gamevault={}", res_file.display());
        }
    }
}

#[cfg(target_os = "windows")]
fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(st) = Command::new("rc.exe").arg("/?").output() {
        if !st.stdout.is_empty() || !st.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = fs::read_dir(kits_bin)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    for ver_dir in versions.into_iter().rev() {
        let candidate = ver_dir.join("x64").join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn generate_gamevault_ico(path: &Path) -> std::io::Result<()> {
    let sizes: [u32; 4] = [16, 32, 48, 64];
    let mut images: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in &sizes {
        images.push((sz, render_dib_icon_frame(sz)));
    }

    let count = images.len() as u16;
    let header_size = 6 + (images.len() * 16);
    let mut out = Vec::with_capacity(header_size + 32_768);

    // ICONDIR header
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_size as u32;
    for &(sz, ref dib) in &images {
        let dim = if sz >= 256 { 0u8 } else { sz as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bit count
        out.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += dib.len() as u32;
    }

    for (_, dib) in images {
        out.extend_from_slice(&dib);
    }

    fs::write(path, out)
}

/// Renders an anti-aliased 32-bit BGRA Windows ICO DIB frame (BITMAPINFOHEADER + pixels + AND mask).
fn render_dib_icon_frame(size: u32) -> Vec<u8> {
    let w = size as i32;
    let h = size as i32;
    let xor_bytes = (size * size * 4) as usize;
    let and_row_stride = (size.div_ceil(32) * 4) as usize;
    let and_bytes = and_row_stride * (size as usize);

    let mut buf = Vec::with_capacity(40 + xor_bytes + and_bytes);
    // BITMAPINFOHEADER (40 bytes)
    buf.extend_from_slice(&40u32.to_le_bytes()); // biSize
    buf.extend_from_slice(&w.to_le_bytes()); // biWidth
    buf.extend_from_slice(&(h * 2).to_le_bytes()); // biHeight (XOR + AND)
    buf.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    buf.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    buf.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    buf.extend_from_slice(&((xor_bytes + and_bytes) as u32).to_le_bytes()); // biSizeImage
    buf.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    buf.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    buf.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    buf.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    let s = size as f32;
    let half = s * 0.5;
    let radius = s * 0.24;
    let half_box = s * 0.45 - radius;

    // DIB rows are bottom-up!
    for row in (0..size).rev() {
        for col in 0..size {
            let x = (col as f32 + 0.5) - half;
            let y = (row as f32 + 0.5) - half;

            // Signed distance to rounded squircle card
            let qx = x.abs() - half_box;
            let qy = y.abs() - half_box;
            let outside = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - radius;
            let card_alpha = (0.5 - outside).clamp(0.0, 1.0);

            if card_alpha <= 0.001 {
                buf.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }

            // Warm Arc Terracotta -> Amber-Coral diagonal gradient
            let t = ((col as f32 + row as f32) / (2.0 * s)).clamp(0.0, 1.0);
            let mut r = 238.0 * (1.0 - t) + 214.0 * t;
            let mut g = 114.0 * (1.0 - t) + 66.0 * t;
            let mut b = 54.0 * (1.0 - t) + 52.0 * t;

            // Subtle glossy top highlight
            let top_hl = ((0.35 - (row as f32 / s)).max(0.0) * 1.4).clamp(0.0, 0.28);
            r = (r + (255.0 - r) * top_hl).min(255.0);
            g = (g + (255.0 - g) * top_hl).min(255.0);
            b = (b + (255.0 - b) * top_hl).min(255.0);

            // Normalized coords in [-1, 1] for crisp 2x2 Bento Vault Tiles emblem inside icon
            let nx = x / (s * 0.45);
            let ny = y / (s * 0.45);
            let in_glyph = is_in_vault_emblem(nx, ny);
            if in_glyph > 0.0 {
                let k = in_glyph.clamp(0.0, 1.0);
                r = r * (1.0 - k) + 255.0 * k;
                g = g * (1.0 - k) + 250.0 * k;
                b = b * (1.0 - k) + 246.0 * k;
            }

            let a = (card_alpha * 255.0).round() as u8;
            buf.push(b.round() as u8);
            buf.push(g.round() as u8);
            buf.push(r.round() as u8);
            buf.push(a);
        }
    }

    // AND mask (all 0 since 32-bit alpha handles transparency cleanly)
    buf.resize(40 + xor_bytes + and_bytes, 0);
    buf
}

/// Crisp geometric 4-tile vault/library icon (matches GameVault's titlebar brand badge!)
fn is_in_vault_emblem(nx: f32, ny: f32) -> f32 {
    let tiles = [
        (-0.30f32, -0.30f32, 0.21f32, 0.21f32),
        (0.30f32, -0.30f32, 0.21f32, 0.21f32),
        (-0.30f32, 0.30f32, 0.21f32, 0.21f32),
        (0.30f32, 0.30f32, 0.21f32, 0.21f32),
    ];
    let mut best = 0.0f32;
    let r = 0.08f32;
    for (cx, cy, hw, hh) in tiles {
        let qx = (nx - cx).abs() - (hw - r);
        let qy = (ny - cy).abs() - (hh - r);
        let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
        let cov = ((0.03 - dist) / 0.06).clamp(0.0, 1.0);
        if cov > best {
            best = cov;
        }
    }
    best
}

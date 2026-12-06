//! 1-Click Unity Auto-Translator Installer & Config Manager (`BepInEx` + `XUnity.AutoTranslator`).
//!
//! Automatically selects the exact matching runtime & architecture:
//! - Unity Mono (x64 / x86) -> BepInEx 5.4.x + XUnity.AutoTranslator-BepInEx
//! - Unity IL2CPP (x64 / x86) -> BepInEx 6.x IL2CPP + XUnity.AutoTranslator-BepInEx-IL2CPP
//!
//! Caches downloaded archives in `%LOCALAPPDATA%\GameVault\viethoa_downloads\`,
//! writes Vietnamese-ready `AutoTranslatorConfig.ini` (supporting both standalone GoogleTranslateV2
//! and GameVault's Local AI/Sub Bridge via `CustomTranslate`), and tracks every installed file
//! through `PatchTransaction` for clean 1-click uninstall.

#![allow(dead_code)]

use crate::models::GameEntry;
use crate::viethoa_patch::{InstalledPatchRecord, PatchKind, PatchTransaction};
use crate::viethoa_tech::{BinaryArch, GameEngineKind, GameTechProfile};
use anyhow::{Context, Result, anyhow, bail};
use reqwest::Client;
use serde::Deserialize;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zip::ZipArchive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnityAutoEndpoint {
    /// Standalone GoogleTranslateV2 inside XUnity (no GameVault running required).
    GoogleTranslateV2,
    /// Routes through GameVault's Local AI Translation Bridge (`http://127.0.0.1:<port>/translate`),
    /// enabling Claude Sub, ChatGPT Sub, Gemini Sub, Ollama, and API Keys with custom Glossary & Tone!
    GameVaultAiBridge,
}

impl UnityAutoEndpoint {
    pub fn label(self) -> &'static str {
        match self {
            Self::GoogleTranslateV2 => "Google Translate (Độc lập)",
            Self::GameVaultAiBridge => "GameVault AI/Sub Bridge",
        }
    }
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

fn downloads_cache_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GameVault").join("viethoa_downloads")
}

/// 1-Click download (cached) & install BepInEx + XUnity.AutoTranslator into a Unity game folder.
pub async fn install_unity_autotranslator<F>(
    client: &Client,
    game: &GameEntry,
    profile: &GameTechProfile,
    endpoint: UnityAutoEndpoint,
    source_lang: &str,
    bridge_port: u16,
    mut on_progress: F,
) -> Result<InstalledPatchRecord>
where
    F: FnMut(String),
{
    if !profile.engine.is_unity() {
        bail!(
            "Game này dùng {}, không phải Unity Engine.",
            profile.engine.label()
        );
    }
    if !profile.can_install_unity_autotranslator {
        bail!("Không thể cài Auto-Translator cho game có Anti-Cheat cấp nhân.");
    }

    let is_il2cpp = profile.engine == GameEngineKind::UnityIl2Cpp;
    let is_x86 = profile.arch == BinaryArch::X86;

    on_progress(format!(
        "Đang tìm gói {} ({}) mới nhất trên GitHub...",
        if is_il2cpp {
            "BepInEx 6 IL2CPP"
        } else {
            "BepInEx 5 Mono"
        },
        if is_x86 { "x86" } else { "x64" }
    ));

    let (bepin_name, bepin_url) = resolve_bepinex_asset(client, is_il2cpp, is_x86).await;
    let (xunity_name, xunity_url) = resolve_xunity_asset(client, is_il2cpp).await;

    let cache_dir = downloads_cache_dir();
    fs::create_dir_all(&cache_dir)?;

    let bepin_zip = cache_dir.join(&bepin_name);
    if !bepin_zip.is_file() {
        on_progress(format!("Đang tải {bepin_name}..."));
        download_file(client, &bepin_url, &bepin_zip).await?;
    }

    let xunity_zip = cache_dir.join(&xunity_name);
    if !xunity_zip.is_file() {
        on_progress(format!("Đang tải {xunity_name}..."));
        download_file(client, &xunity_url, &xunity_zip).await?;
    }

    on_progress("Đang cài đặt & sao lưu an toàn vào thư mục game...".to_string());

    let ver = game.effective_version().map(|s| s.to_string());
    let label = format!(
        "Unity Auto-Translator ({}, {})",
        if is_il2cpp { "IL2CPP" } else { "Mono" },
        endpoint.label()
    );
    let mut tx = PatchTransaction::begin(
        &game.id,
        game.display_name(),
        &game.path,
        ver,
        label,
        PatchKind::UnityAutoTranslator,
    )?;

    extract_zip_into_tx(&bepin_zip, &mut tx)?;
    extract_zip_into_tx(&xunity_zip, &mut tx)?;

    let ini_content = build_xunity_config_ini(
        endpoint,
        source_lang,
        bridge_port,
        profile.has_textmeshpro,
    );
    tx.write_bytes(
        Path::new("BepInEx/config/AutoTranslatorConfig.ini"),
        ini_content.as_bytes(),
    )?;

    on_progress("Hoàn tất cài đặt Auto-Translator!".to_string());
    tx.commit()
}

/// Update an already-installed `AutoTranslatorConfig.ini` to switch endpoint (Google <-> GameVault AI Bridge)
/// or change source language without re-downloading BepInEx.
pub fn update_xunity_config(
    game_root: &Path,
    endpoint: UnityAutoEndpoint,
    source_lang: &str,
    bridge_port: u16,
    has_tmp: bool,
) -> Result<PathBuf> {
    let cfg_path = game_root
        .join("BepInEx")
        .join("config")
        .join("AutoTranslatorConfig.ini");
    if let Some(parent) = cfg_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let ini = build_xunity_config_ini(endpoint, source_lang, bridge_port, has_tmp);
    fs::write(&cfg_path, ini)
        .with_context(|| format!("Không thể ghi cấu hình {}", cfg_path.display()))?;
    Ok(cfg_path)
}

pub fn build_xunity_config_ini(
    endpoint: UnityAutoEndpoint,
    source_lang: &str,
    bridge_port: u16,
    has_tmp: bool,
) -> String {
    let from = if source_lang.trim().is_empty() {
        "en"
    } else {
        source_lang.trim()
    };
    let endpoint_name = match endpoint {
        UnityAutoEndpoint::GoogleTranslateV2 => "GoogleTranslateV2",
        UnityAutoEndpoint::GameVaultAiBridge => "CustomTranslate",
    };
    let fallback_ep = match endpoint {
        UnityAutoEndpoint::GoogleTranslateV2 => "",
        UnityAutoEndpoint::GameVaultAiBridge => "GoogleTranslateV2",
    };
    let port = if bridge_port < 1024 { 18765 } else { bridge_port };
    let tmp_note = if has_tmp {
        "; Game dung TextMeshPro: dat file AssetBundle font TMP tieng Viet vao thu muc game va dien ten vao FallbackFontTextMeshPro\n"
    } else {
        ""
    };

    format!(
        "[Service]\n\
         Endpoint={endpoint_name}\n\
         FallbackEndpoint={fallback_ep}\n\
         \n\
         [General]\n\
         Language=vi\n\
         FromLanguage={from}\n\
         \n\
         [Custom]\n\
         Url=http://127.0.0.1:{port}/translate\n\
         \n\
         [Files]\n\
         Directory=Translation\\{{Lang}}\\Text\n\
         OutputFile=Translation\\{{Lang}}\\Text\\_AutoGeneratedTranslations.txt\n\
         \n\
         [TextFrameworks]\n\
         EnableUGUI=True\n\
         EnableNGUI=True\n\
         EnableTextMeshPro=True\n\
         EnableTextMesh=False\n\
         EnableIMGUI=False\n\
         \n\
         [Behaviour]\n\
         MaxCharactersPerTranslation=250\n\
         IgnoreWhitespaceInDialogue=True\n\
         MinDialogueChars=4\n\
         ForceSplitTextAfterCharacters=0\n\
         CopyToClipboard=False\n\
         MaxClipboardCopyCharacters=2500\n\
         EnableUIResizing=True\n\
         EnableBatching=True\n\
         UseStaticTranslations=True\n\
         {tmp_note}\
         OverrideFont=Segoe UI\n\
         OverrideFontTextMeshPro=\n\
         FallbackFontTextMeshPro=\n\
         ResizeUILineSpacingScale=0.92\n\
         ForceUIResizing=True\n"
    )
}

async fn resolve_bepinex_asset(client: &Client, is_il2cpp: bool, is_x86: bool) -> (String, String) {
    let arch_tok = if is_x86 { "x86" } else { "x64" };
    if !is_il2cpp {
        if let Ok(rel) = fetch_github_latest(client, "BepInEx/BepInEx").await {
            for asset in rel.assets {
                let lc = asset.name.to_ascii_lowercase();
                if lc.ends_with(".zip")
                    && lc.contains(arch_tok)
                    && (lc.contains("win") || !lc.contains("unix") && !lc.contains("linux") && !lc.contains("macos"))
                    && !lc.contains("il2cpp")
                {
                    return (asset.name, asset.browser_download_url);
                }
            }
        }
        let name = format!("BepInEx_win_{arch_tok}_5.4.23.2.zip");
        let url = format!(
            "https://github.com/BepInEx/BepInEx/releases/download/v5.4.23.2/{name}"
        );
        return (name, url);
    }

    // IL2CPP: scan recent releases including pre-releases for BepInEx 6 IL2CPP
    if let Ok(rels) = fetch_github_releases_list(client, "BepInEx/BepInEx").await {
        for rel in rels {
            for asset in rel.assets {
                let lc = asset.name.to_ascii_lowercase();
                if lc.ends_with(".zip")
                    && lc.contains("il2cpp")
                    && lc.contains("win")
                    && lc.contains(arch_tok)
                {
                    return (asset.name, asset.browser_download_url);
                }
            }
        }
    }
    let name = format!("BepInEx-Unity.IL2CPP-win-{arch_tok}-6.0.0-pre.2.zip");
    let url = format!(
        "https://github.com/BepInEx/BepInEx/releases/download/v6.0.0-pre.2/{name}"
    );
    (name, url)
}

async fn resolve_xunity_asset(client: &Client, is_il2cpp: bool) -> (String, String) {
    if let Ok(rel) = fetch_github_latest(client, "bbepis/XUnity.AutoTranslator").await {
        for asset in rel.assets {
            let lc = asset.name.to_ascii_lowercase();
            if !lc.ends_with(".zip") || !lc.contains("bepinex") {
                continue;
            }
            if is_il2cpp && lc.contains("il2cpp") {
                return (asset.name, asset.browser_download_url);
            }
            if !is_il2cpp && !lc.contains("il2cpp") && !lc.contains("melon") {
                return (asset.name, asset.browser_download_url);
            }
        }
    }
    if is_il2cpp {
        (
            "XUnity.AutoTranslator-BepInEx-IL2CPP-5.4.5.zip".to_string(),
            "https://github.com/bbepis/XUnity.AutoTranslator/releases/download/v5.4.5/XUnity.AutoTranslator-BepInEx-IL2CPP-5.4.5.zip".to_string(),
        )
    } else {
        (
            "XUnity.AutoTranslator-BepInEx-5.4.5.zip".to_string(),
            "https://github.com/bbepis/XUnity.AutoTranslator/releases/download/v5.4.5/XUnity.AutoTranslator-BepInEx-5.4.5.zip".to_string(),
        )
    }
}

async fn fetch_github_latest(client: &Client, repo: &str) -> Result<GhRelease> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("GitHub API HTTP {}", resp.status());
    }
    Ok(resp.json::<GhRelease>().await?)
}

async fn fetch_github_releases_list(client: &Client, repo: &str) -> Result<Vec<GhRelease>> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=15");
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("GitHub API HTTP {}", resp.status());
    }
    Ok(resp.json::<Vec<GhRelease>>().await?)
}

async fn download_file(client: &Client, url: &str, dest: &Path) -> Result<()> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .with_context(|| format!("Không thể tải {url}"))?;
    if !resp.status().is_success() {
        bail!("Tải thất bại HTTP {} từ {url}", resp.status());
    }
    let bytes = resp.bytes().await?;
    if bytes.len() < 1024 {
        bail!("File tải về quá nhỏ hoặc không hợp lệ từ {url}");
    }
    let tmp = dest.with_extension("zip.part");
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, dest).or_else(|_| {
        fs::copy(&tmp, dest)?;
        let _ = fs::remove_file(&tmp);
        Ok::<_, io::Error>(())
    })?;
    Ok(())
}

fn extract_zip_into_tx(zip_path: &Path, tx: &mut PatchTransaction) -> Result<()> {
    let f = File::open(zip_path)
        .with_context(|| format!("Không mở được archive {}", zip_path.display()))?;
    let mut archive = ZipArchive::new(f)
        .map_err(|e| anyhow!("Archive {} bị lỗi: {e}", zip_path.display()))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let rel = entry.name().replace('\\', "/");
        if rel.is_empty() || rel.ends_with('/') {
            continue;
        }
        let dest = tx.prepare_target(Path::new(&rel))?;
        let mut out = File::create(&dest)?;
        io::copy(&mut entry, &mut out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_bridge_and_google_xunity_configs() {
        let ini_bridge =
            build_xunity_config_ini(UnityAutoEndpoint::GameVaultAiBridge, "ja", 19000, true);
        assert!(ini_bridge.contains("Endpoint=CustomTranslate"));
        assert!(ini_bridge.contains("Url=http://127.0.0.1:19000/translate"));
        assert!(ini_bridge.contains("Language=vi"));
        assert!(ini_bridge.contains("FromLanguage=ja"));
        assert!(ini_bridge.contains("OverrideFont=Segoe UI"));

        let ini_google =
            build_xunity_config_ini(UnityAutoEndpoint::GoogleTranslateV2, "en", 18765, false);
        assert!(ini_google.contains("Endpoint=GoogleTranslateV2"));
        assert!(ini_google.contains("Language=vi"));
    }
}

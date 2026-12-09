//! In-app self-updater for GameVault using GitHub Releases.
//!
//! Flow on Windows:
//! 1. Query `https://api.github.com/repos/nguyentung164/gamevault/releases/latest`.
//! 2. Compare `CARGO_PKG_VERSION` against the release tag using SemVer.
//! 3. Stream-download `GameVault.exe` (or `.zip` fallback) into `%LOCALAPPDATA%\GameVault\updates\`
//!    with live progress updates and SHA-256 checksum + PE header verification.
//! 4. Stage the new binary into the same directory as the running executable (`GameVault.exe.new`),
//!    atomically rename the running binary (`GameVault.exe` -> `GameVault.exe.old`) and move the new
//!    binary into place (`GameVault.exe.new` -> `GameVault.exe`) with automatic rollback on failure.
//! 5. Spawn the updated `GameVault.exe` detached; on next startup, `cleanup_stale_files()` removes
//!    any `.old` / `.new` leftovers.

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO_OWNER: &str = "nguyentung164";
pub const GITHUB_REPO_NAME: &str = "gamevault";
pub const RELEASES_PAGE_URL: &str = "https://github.com/nguyentung164/gamevault/releases";

const MIN_VALID_EXE_BYTES: u64 = 512 * 1024; // 512 KB sanity floor

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub name: String,
    pub notes: String,
    pub html_url: String,
    pub published_at: Option<DateTime<Utc>>,
    pub asset_name: String,
    pub download_url: String,
    pub asset_size: u64,
    pub sha256_url: Option<String>,
    pub is_zip: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppUpdateCheckOutcome {
    UpdateAvailable(AppReleaseInfo),
    UpToDate { latest_tag: Option<String> },
    NoReleasesYet,
}

#[derive(Debug, Clone)]
pub enum DownloadStage {
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
    Extracting,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                // Stable release > pre-release of the same x.y.z
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let a_parts: Vec<&str> = a.split('.').collect();
    let b_parts: Vec<&str> = b.split('.').collect();
    let len = a_parts.len().max(b_parts.len());
    for i in 0..len {
        match (a_parts.get(i), b_parts.get(i)) {
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ap), Some(bp)) => {
                let ord = match (ap.parse::<u64>(), bp.parse::<u64>()) {
                    (Ok(an), Ok(bn)) => an.cmp(&bn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => ap.to_ascii_lowercase().cmp(&bp.to_ascii_lowercase()),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (None, None) => break,
        }
    }
    Ordering::Equal
}

/// Parse a SemVer tag such as `"v0.2.0"`, `"0.2.1-rc.1"`, or `"1.4"`.
pub fn parse_semver(raw: &str) -> Option<SemVer> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    if s.is_empty() {
        return None;
    }
    // Strip build metadata (+...)
    let without_build = s.split('+').next().unwrap_or(s);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if !p.trim().is_empty() => (c, Some(p.trim().to_string())),
        _ => (without_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let major = parts[0].parse::<u64>().ok()?;
    let minor = parts.get(1).map(|p| p.parse::<u64>()).transpose().ok()?.unwrap_or(0);
    let patch = parts.get(2).map(|p| p.parse::<u64>()).transpose().ok()?.unwrap_or(0);
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn is_remote_newer(current: &str, remote: &str) -> bool {
    match (parse_semver(current), parse_semver(remote)) {
        (Some(c), Some(r)) => r > c,
        _ => false,
    }
}

pub fn normalized_version_str(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

/// Extract a 64-char hex SHA-256 digest from `.sha256` or `SHA256SUMS.txt` content.
pub fn parse_sha256_text(text: &str, target_asset: &str) -> Option<String> {
    let target_lower = target_asset.to_ascii_lowercase();
    let mut fallback: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(first) = tokens.next() else {
            continue;
        };
        if is_sha256_hex(first) {
            let hex = first.to_ascii_lowercase();
            let rest = tokens.collect::<Vec<_>>().join(" ").to_ascii_lowercase();
            if rest.is_empty() || rest.contains(&target_lower) {
                return Some(hex);
            }
            if fallback.is_none() {
                fallback = Some(hex);
            }
        }
    }

    fallback
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn user_agent() -> String {
    format!("GameVault/{CURRENT_VERSION} (+https://github.com/{GITHUB_REPO_OWNER}/{GITHUB_REPO_NAME})")
}

fn select_assets(assets: &[GhAsset]) -> Option<(&GhAsset, Option<&GhAsset>, bool)> {
    // 1. Prefer exact `GameVault.exe`
    let exe = assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("gamevault.exe"))
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        });

    if let Some(exe_asset) = exe {
        let sha_exact = format!("{}.sha256", exe_asset.name);
        let sha = assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(&sha_exact))
            .or_else(|| {
                assets.iter().find(|a| {
                    let lower = a.name.to_ascii_lowercase();
                    lower.ends_with(".sha256") || lower.contains("sha256sum")
                })
            });
        return Some((exe_asset, sha, false));
    }

    // 2. Fallback to portable Windows zip asset
    let zip_asset = assets
        .iter()
        .find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".zip") && (lower.contains("win") || lower.contains("gamevault"))
        })
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
        })?;

    Some((zip_asset, None, true))
}

/// Check GitHub Releases for a newer version of GameVault.
pub async fn check_latest_release(client: &Client) -> Result<AppUpdateCheckOutcome> {
    let url = format!(
        "https://api.github.com/repos/{GITHUB_REPO_OWNER}/{GITHUB_REPO_NAME}/releases/latest"
    );

    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", user_agent())
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .context("Không thể kết nối GitHub để kiểm tra bản cập nhật")?;

    match resp.status() {
        StatusCode::NOT_FOUND => return Ok(AppUpdateCheckOutcome::NoReleasesYet),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            bail!("GitHub API đang giới hạn lượt truy cập tạm thời. Vui lòng thử lại sau ít phút.");
        }
        status if !status.is_success() => {
            bail!("GitHub trả về mã lỗi HTTP {} khi kiểm tra cập nhật", status.as_u16());
        }
        _ => {}
    }

    let release: GhRelease = resp
        .json()
        .await
        .context("Không đọc được dữ liệu bản phát hành từ GitHub")?;

    if release.draft || release.prerelease {
        return Ok(AppUpdateCheckOutcome::UpToDate {
            latest_tag: Some(release.tag_name),
        });
    }

    if !is_remote_newer(CURRENT_VERSION, &release.tag_name) {
        return Ok(AppUpdateCheckOutcome::UpToDate {
            latest_tag: Some(release.tag_name),
        });
    }

    let Some((asset, sha_asset, is_zip)) = select_assets(&release.assets) else {
        bail!(
            "Phiên bản {} đã phát hành nhưng chưa đính kèm file GameVault.exe. Vui lòng kiểm tra trên GitHub.",
            release.tag_name
        );
    };

    let version = normalized_version_str(&release.tag_name);
    let name = release
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("GameVault {}", release.tag_name));
    let notes = release
        .body
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Bản cập nhật cải thiện hiệu năng và sửa lỗi cho GameVault.".to_string());
    let html_url = release
        .html_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{RELEASES_PAGE_URL}/tag/{}", release.tag_name));

    Ok(AppUpdateCheckOutcome::UpdateAvailable(AppReleaseInfo {
        version,
        tag_name: release.tag_name,
        name,
        notes,
        html_url,
        published_at: release.published_at,
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        sha256_url: sha_asset.map(|a| a.browser_download_url.clone()),
        is_zip,
    }))
}

pub fn updates_cache_dir() -> PathBuf {
    dirs::data_local_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("GameVault")
        .join("updates")
}

/// Download the release binary with streaming progress, verify SHA-256 (when available) & PE header,
/// and return the path to the verified `.exe` ready to swap.
pub async fn download_and_verify_update<F>(
    client: &Client,
    release: &AppReleaseInfo,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(DownloadStage),
{
    let cache_dir = updates_cache_dir();
    fs::create_dir_all(&cache_dir)
        .with_context(|| format!("Không tạo được thư mục tạm {}", cache_dir.display()))?;

    let safe_ver: String = release
        .version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    let part_path = cache_dir.join(format!("GameVault-{safe_ver}.download.part"));
    let final_exe_path = cache_dir.join(format!("GameVault-{safe_ver}.exe"));

    let _ = fs::remove_file(&part_path);
    let _ = fs::remove_file(&final_exe_path);

    let mut resp = client
        .get(&release.download_url)
        .header("User-Agent", user_agent())
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .context("Không thể tải file cập nhật từ GitHub")?;

    if !resp.status().is_success() {
        bail!(
            "Tải bản cập nhật thất bại (HTTP {})",
            resp.status().as_u16()
        );
    }

    let total_bytes = resp
        .content_length()
        .or_else(|| (release.asset_size > 0).then_some(release.asset_size));

    let mut file = File::create(&part_path)
        .with_context(|| format!("Không tạo được file tải về {}", part_path.display()))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();

    on_progress(DownloadStage::Downloading {
        downloaded: 0,
        total: total_bytes,
    });

    while let Some(chunk) = resp
        .chunk()
        .await
        .context("Kết nối bị gián đoạn khi đang tải bản cập nhật")?
    {
        file.write_all(&chunk)
            .context("Lỗi ghi file bản cập nhật xuống ổ đĩa")?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;

        if last_emit.elapsed() >= Duration::from_millis(60) {
            on_progress(DownloadStage::Downloading {
                downloaded,
                total: total_bytes,
            });
            last_emit = Instant::now();
        }
    }

    file.flush().context("Lỗi flush file bản cập nhật")?;
    drop(file);

    on_progress(DownloadStage::Downloading {
        downloaded,
        total: total_bytes,
    });

    // Verify SHA-256 checksum if the release published a `.sha256` asset
    on_progress(DownloadStage::Verifying);
    let computed_sha256 = hex_lower(&hasher.finalize());
    if let Some(sha_url) = &release.sha256_url {
        let sha_resp = client
            .get(sha_url)
            .header("User-Agent", user_agent())
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .context("Không tải được file kiểm tra mã SHA-256")?;

        if sha_resp.status().is_success() {
            let text = sha_resp.text().await.unwrap_or_default();
            if let Some(expected) = parse_sha256_text(&text, &release.asset_name) {
                if expected != computed_sha256 {
                    let _ = fs::remove_file(&part_path);
                    bail!(
                        "File tải về không khớp mã kiểm tra SHA-256 (file có thể bị hỏng). Vui lòng thử lại."
                    );
                }
            }
        }
    }

    if release.is_zip {
        on_progress(DownloadStage::Extracting);
        extract_exe_from_zip(&part_path, &final_exe_path)?;
        let _ = fs::remove_file(&part_path);
    } else {
        fs::rename(&part_path, &final_exe_path)
            .with_context(|| format!("Không hoàn tất được file {}", final_exe_path.display()))?;
    }

    verify_windows_pe_binary(&final_exe_path)?;

    Ok(final_exe_path)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn extract_exe_from_zip(zip_path: &Path, out_exe_path: &Path) -> Result<()> {
    let file = File::open(zip_path).context("Không mở được gói cập nhật .zip")?;
    let mut archive = zip::ZipArchive::new(file).context("File .zip cập nhật không hợp lệ")?;

    let mut chosen_idx: Option<usize> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let lower = entry.name().to_ascii_lowercase();
        if lower.ends_with("gamevault.exe") {
            chosen_idx = Some(i);
            break;
        }
        if chosen_idx.is_none() && lower.ends_with(".exe") {
            chosen_idx = Some(i);
        }
    }

    let idx = chosen_idx
        .ok_or_else(|| anyhow!("Không tìm thấy file GameVault.exe trong gói cập nhật .zip"))?;
    let mut entry = archive.by_index(idx)?;
    let mut out = File::create(out_exe_path)
        .with_context(|| format!("Không giải nén được {}", out_exe_path.display()))?;
    std::io::copy(&mut entry, &mut out).context("Lỗi giải nén GameVault.exe từ file .zip")?;
    out.flush()?;
    Ok(())
}

fn verify_windows_pe_binary(exe_path: &Path) -> Result<()> {
    let meta = fs::metadata(exe_path).context("Không đọc được thông tin file bản cập nhật")?;
    if meta.len() < MIN_VALID_EXE_BYTES {
        let _ = fs::remove_file(exe_path);
        bail!(
            "File cập nhật quá nhỏ ({} bytes), không phải file GameVault.exe hợp lệ.",
            meta.len()
        );
    }
    let mut f = File::open(exe_path).context("Không mở được file bản cập nhật để xác thực")?;
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic)
        .context("Không đọc được header file bản cập nhật")?;
    if &magic != b"MZ" {
        let _ = fs::remove_file(exe_path);
        bail!("File tải về không phải file thực thi Windows (.exe) hợp lệ.");
    }
    Ok(())
}

/// Stage `downloaded_exe` next to `target_exe` as `<exe_name>.new` so write permissions and
/// same-volume NTFS atomic rename are verified BEFORE closing the running app.
pub fn stage_update_next_to_exe(target_exe: &Path, downloaded_exe: &Path) -> Result<PathBuf> {
    let exe_dir = target_exe
        .parent()
        .ok_or_else(|| anyhow!("Không xác định được thư mục chứa GameVault.exe"))?;
    let exe_name = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Tên file thực thi không hợp lệ"))?;

    let staged_new = exe_dir.join(format!("{exe_name}.new"));
    let _ = fs::remove_file(&staged_new);
    fs::copy(downloaded_exe, &staged_new).map_err(|err| {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            anyhow!(
                "Không có quyền ghi vào thư mục '{}'. Hãy chuyển GameVault.exe ra ngoài Program Files hoặc tải thủ công từ GitHub.",
                exe_dir.display()
            )
        } else {
            anyhow!("Không sao chép được bản cập nhật vào thư mục ứng dụng: {err}")
        }
    })?;
    Ok(staged_new)
}

/// Perform same-volume atomic replacement of `target_exe` with `downloaded_exe`,
/// with automatic rollback if the final rename fails.
#[allow(dead_code)]
pub fn replace_executable_atomically(target_exe: &Path, downloaded_exe: &Path) -> Result<PathBuf> {
    let exe_dir = target_exe
        .parent()
        .ok_or_else(|| anyhow!("Không xác định được thư mục chứa GameVault.exe"))?;
    let exe_name = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Tên file thực thi không hợp lệ"))?;

    // Step 1: Copy into the SAME directory/volume as the running executable first.
    let staged_new = stage_update_next_to_exe(target_exe, downloaded_exe)?;

    // Step 2: Prepare backup path for the currently running binary.
    let mut backup_old = exe_dir.join(format!("{exe_name}.old"));
    if backup_old.exists() && fs::remove_file(&backup_old).is_err() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        backup_old = exe_dir.join(format!("{exe_name}.old.{stamp}"));
    }

    // Step 3: Rename running executable -> .old (permitted on Windows NTFS while running).
    if let Err(err) = fs::rename(target_exe, &backup_old) {
        let _ = fs::remove_file(&staged_new);
        return Err(anyhow!(
            "Không thể đổi tên file đang chạy để cập nhật ({err}). Hãy thử tải thủ công từ GitHub."
        ));
    }

    // Step 4: Atomically move staged new executable into place; rollback if this fails.
    if let Err(err) = fs::rename(&staged_new, target_exe) {
        let _ = fs::rename(&backup_old, target_exe);
        let _ = fs::remove_file(&staged_new);
        return Err(anyhow!(
            "Không thể thay thế GameVault.exe ({err}). Đã khôi phục nguyên bản cũ."
        ));
    }

    Ok(backup_old)
}

#[cfg(windows)]
const WINDOWS_UPDATER_SCRIPT: &str = r#"param(
    [int]$ParentPid = 0,
    [Parameter(Mandatory = $true)][string]$TargetExe,
    [Parameter(Mandatory = $true)][string]$StagedNew,
    [string]$DownloadCache = "",
    [switch]$NoRelaunch
)

$ErrorActionPreference = "Stop"

function Wait-ForProcessExit([int]$TargetPid, [int]$GraceMs, [int]$ForceAfterMs) {
    if ($TargetPid -le 0) { return }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $GraceMs) {
        try {
            $p = Get-Process -Id $TargetPid -ErrorAction Stop
            if ($p.HasExited) { return }
            if ($sw.ElapsedMilliseconds -ge $ForceAfterMs) {
                try { Stop-Process -Id $TargetPid -Force -ErrorAction SilentlyContinue } catch {}
            }
        } catch {
            return
        }
        Start-Sleep -Milliseconds 120
    }
}

# 1. Wait until the initiating GameVault process (and its taskbar/tray icons) fully exits.
Wait-ForProcessExit -TargetPid $ParentPid -GraceMs 7000 -ForceAfterMs 3000

# 2. Close any OTHER lingering GameVault instances locking the exact same TargetExe (e.g. hidden in System Tray).
$normTarget = [System.IO.Path]::GetFullPath($TargetExe).ToLowerInvariant()
$baseName = [System.IO.Path]::GetFileNameWithoutExtension($TargetExe)
try {
    $siblings = Get-Process -Name $baseName -ErrorAction SilentlyContinue
    foreach ($proc in $siblings) {
        if ($proc.Id -eq $PID) { continue }
        $procPath = $null
        try { $procPath = $proc.MainModule.FileName } catch {}
        if (-not $procPath) {
            try {
                $cim = Get-CimInstance Win32_Process -Filter "ProcessId = $($proc.Id)" -ErrorAction SilentlyContinue
                $procPath = $cim.ExecutablePath
            } catch {}
        }
        if ($procPath -and ([System.IO.Path]::GetFullPath($procPath).ToLowerInvariant() -eq $normTarget)) {
            try { $null = $proc.CloseMainWindow() } catch {}
            Wait-ForProcessExit -TargetPid $proc.Id -GraceMs 2500 -ForceAfterMs 1200
        }
    }
} catch {}

# Brief settle for Windows Explorer / Taskbar icon handles to release.
Start-Sleep -Milliseconds 250

# 3. Retry atomic swap (rides out transient Explorer / Taskbar / Defender locks cleanly).
$exeDir = [System.IO.Path]::GetDirectoryName($TargetExe)
$exeName = [System.IO.Path]::GetFileName($TargetExe)
$swapped = $false
$lastError = ""

for ($attempt = 0; $attempt -lt 45; $attempt++) {
    $backupOld = Join-Path $exeDir "$exeName.old"
    if (Test-Path -LiteralPath $backupOld) {
        try { Remove-Item -LiteralPath $backupOld -Force -ErrorAction Stop } catch {
            $backupOld = Join-Path $exeDir ("{0}.old.{1}" -f $exeName, [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())
        }
    }

    $movedOld = $false
    try {
        if (Test-Path -LiteralPath $TargetExe) {
            [System.IO.File]::Move($TargetExe, $backupOld)
            $movedOld = $true
        }
        [System.IO.File]::Move($StagedNew, $TargetExe)
        $swapped = $true
        # Clean up backup immediately now that zero processes hold TargetExe.
        if ($movedOld -and (Test-Path -LiteralPath $backupOld)) {
            try { Remove-Item -LiteralPath $backupOld -Force -ErrorAction SilentlyContinue } catch {}
        }
        break
    } catch {
        $lastError = $_.Exception.Message
        if ($movedOld -and (Test-Path -LiteralPath $backupOld) -and (-not (Test-Path -LiteralPath $TargetExe))) {
            try { [System.IO.File]::Move($backupOld, $TargetExe) } catch {}
        }
        Start-Sleep -Milliseconds 250
    }
}

if ($DownloadCache -and (Test-Path -LiteralPath $DownloadCache)) {
    try { Remove-Item -LiteralPath $DownloadCache -Force -ErrorAction SilentlyContinue } catch {}
}

if (-not $swapped) {
    try {
        $errLog = Join-Path (Split-Path -Parent $PSCommandPath) "update_error.log"
        Set-Content -LiteralPath $errLog -Value ("[{0}] Swap failed: {1}" -f (Get-Date -Format o), $lastError) -Encoding UTF8
    } catch {}
    try {
        if (Test-Path -LiteralPath $StagedNew) {
            Remove-Item -LiteralPath $StagedNew -Force -ErrorAction SilentlyContinue
        }
    } catch {}
    if (-not $NoRelaunch) {
        try {
            Add-Type -AssemblyName PresentationFramework -ErrorAction SilentlyContinue
            [System.Windows.MessageBox]::Show(
                "Không thể thay thế GameVault.exe vì file vẫn đang bị tiến trình khác giữ khóa.`n`nChi tiết: $lastError`n`nGameVault sẽ mở lại phiên bản hiện tại.",
                "GameVault — Lỗi cập nhật",
                [System.Windows.MessageBoxButton]::OK,
                [System.Windows.MessageBoxImage]::Warning
            ) | Out-Null
        } catch {}
        if (Test-Path -LiteralPath $TargetExe) {
            Start-Process -FilePath $TargetExe -WorkingDirectory $exeDir
        }
    }
    try { Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue } catch {}
    exit 1
}

# 4. Relaunch the updated GameVault binary cleanly!
if (-not $NoRelaunch -and (Test-Path -LiteralPath $TargetExe)) {
    try {
        Start-Process -FilePath $TargetExe -WorkingDirectory $exeDir
    } catch {}
}

# 5. Self-clean helper script.
try { Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue } catch {}
exit 0
"#;

#[cfg(windows)]
fn write_windows_updater_script(script_path: &Path) -> Result<()> {
    if let Some(parent) = script_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Không tạo được thư mục {}", parent.display()))?;
    }
    // Prepend UTF-8 BOM so Windows PowerShell 5.1 decodes Vietnamese strings & Unicode paths cleanly.
    let mut bytes = Vec::with_capacity(3 + WINDOWS_UPDATER_SCRIPT.len());
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(WINDOWS_UPDATER_SCRIPT.as_bytes());
    fs::write(script_path, bytes)
        .with_context(|| format!("Không ghi được script cập nhật {}", script_path.display()))?;
    Ok(())
}

/// Apply the verified downloaded executable to the currently running binary and relaunch cleanly.
///
/// On Windows, stages `<exe>.new` right next to `current_exe` (verifying write permissions up front),
/// then launches a detached hidden helper that waits for the current process (and any lingering
/// tray/taskbar sibling instance) to exit completely before performing a retry-backed atomic swap
/// and relaunching the updated binary.
pub fn apply_update_and_relaunch(downloaded_exe: &Path) -> Result<()> {
    let current_exe = std::env::current_exe()
        .context("Không xác định được đường dẫn GameVault.exe hiện tại")?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        let staged_new = stage_update_next_to_exe(&current_exe, downloaded_exe)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let script_path = updates_cache_dir().join(format!("apply_update_{stamp}.ps1"));
        write_windows_updater_script(&script_path)?;

        let pid = std::process::id().to_string();
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path)
        .arg("-ParentPid")
        .arg(&pid)
        .arg("-TargetExe")
        .arg(&current_exe)
        .arg("-StagedNew")
        .arg(&staged_new)
        .arg("-DownloadCache")
        .arg(downloaded_exe)
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);

        cmd.spawn().map_err(|err| {
            let _ = fs::remove_file(&staged_new);
            let _ = fs::remove_file(&script_path);
            anyhow!("Không thể khởi chạy tiến trình hoàn tất cập nhật: {err}")
        })?;

        Ok(())
    }

    #[cfg(not(windows))]
    {
        let exe_dir = current_exe
            .parent()
            .ok_or_else(|| anyhow!("Không xác định được thư mục ứng dụng"))?;
        replace_executable_atomically(&current_exe, downloaded_exe)?;
        let _ = fs::remove_file(downloaded_exe);
        Command::new(&current_exe)
            .current_dir(exe_dir)
            .spawn()
            .context("Đã thay thế bản mới nhưng không thể tự mở lại GameVault. Hãy mở lại GameVault thủ công.")?;
        Ok(())
    }
}

/// Remove `.old` / `.new` leftovers next to `GameVault.exe` and clean stale update downloads.
/// Safe to call unconditionally at startup.
pub fn cleanup_stale_files() {
    if let Ok(current_exe) = std::env::current_exe() {
        if let (Some(dir), Some(exe_name)) = (
            current_exe.parent(),
            current_exe.file_name().and_then(|n| n.to_str()),
        ) {
            let old_prefix = format!("{exe_name}.old").to_ascii_lowercase();
            let new_prefix = format!("{exe_name}.new").to_ascii_lowercase();
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.starts_with(&old_prefix) || name.starts_with(&new_prefix) {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
    }

    let cache_dir = updates_cache_dir();
    if let Ok(entries) = fs::read_dir(&cache_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_semver() {
        assert!(is_remote_newer("0.1.0", "v0.1.1"));
        assert!(is_remote_newer("0.1.0", "v0.2.0"));
        assert!(is_remote_newer("0.1.9", "v0.1.10"));
        assert!(is_remote_newer("0.2.0-rc.1", "v0.2.0"));
        assert!(is_remote_newer("0.2.0-beta.1", "v0.2.0-beta.2"));
        assert!(!is_remote_newer("0.2.0", "v0.2.0"));
        assert!(!is_remote_newer("0.2.0", "v0.1.9"));
        assert!(!is_remote_newer("0.2.0", "v0.2.0-rc.1"));
        assert!(!is_remote_newer("0.1.0", "not-a-version"));
    }

    #[test]
    fn parses_sha256_file_formats() {
        let digest = "a".repeat(64);
        let other = "b".repeat(64);

        assert_eq!(
            parse_sha256_text(&format!("{digest}  GameVault.exe\n"), "GameVault.exe"),
            Some(digest.clone())
        );
        assert_eq!(
            parse_sha256_text(&format!("{digest}\n"), "GameVault.exe"),
            Some(digest.clone())
        );
        let multi = format!("{other}  other.zip\n{digest}  GameVault.exe\n");
        assert_eq!(parse_sha256_text(&multi, "GameVault.exe"), Some(digest));
        assert_eq!(parse_sha256_text("invalid-hash  GameVault.exe", "GameVault.exe"), None);
    }

    #[test]
    fn selects_exe_and_sha256_assets_over_zip() {
        let assets = vec![
            GhAsset {
                name: "GameVault-windows-x64.zip".into(),
                browser_download_url: "https://example.com/app.zip".into(),
                size: 1000,
            },
            GhAsset {
                name: "GameVault.exe".into(),
                browser_download_url: "https://example.com/GameVault.exe".into(),
                size: 2000,
            },
            GhAsset {
                name: "GameVault.exe.sha256".into(),
                browser_download_url: "https://example.com/GameVault.exe.sha256".into(),
                size: 80,
            },
        ];

        let (asset, sha, is_zip) = select_assets(&assets).expect("asset must be selected");
        assert_eq!(asset.name, "GameVault.exe");
        assert_eq!(sha.unwrap().name, "GameVault.exe.sha256");
        assert!(!is_zip);
    }

    #[test]
    fn replaces_executable_atomically_in_temp_dir() {
        let base = std::env::temp_dir().join(format!(
            "gamevault_updater_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();

        let target = base.join("GameVault.exe");
        let downloaded = base.join("downloaded.exe");
        fs::write(&target, b"OLD_BINARY_DATA").unwrap();
        fs::write(&downloaded, b"NEW_BINARY_DATA").unwrap();

        let backup = replace_executable_atomically(&target, &downloaded).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"NEW_BINARY_DATA");
        assert_eq!(fs::read(&backup).unwrap(), b"OLD_BINARY_DATA");

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn deferred_helper_waits_for_exclusive_lock_release_and_swaps_atomically() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::process::CommandExt;

        let base = std::env::temp_dir().join(format!(
            "gamevault_deferred_updater_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();

        let target = base.join("GameVault.exe");
        let downloaded = base.join("downloaded.exe");
        let script = base.join("apply_update.ps1");
        fs::write(&target, b"OLD_VERSION_1_3_0").unwrap();
        fs::write(&downloaded, b"NEW_VERSION_1_4_1").unwrap();

        let staged_new = stage_update_next_to_exe(&target, &downloaded).unwrap();
        write_windows_updater_script(&script).unwrap();

        // Hold an exclusive lock (share_mode = 0) on target.exe for 800ms to simulate
        // Windows Explorer / Taskbar / Tray icon or Defender briefly holding the file open.
        let lock_file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&target)
            .unwrap();

        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script)
            .arg("-ParentPid")
            .arg("0")
            .arg("-TargetExe")
            .arg(&target)
            .arg("-StagedNew")
            .arg(&staged_new)
            .arg("-DownloadCache")
            .arg(&downloaded)
            .arg("-NoRelaunch")
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();

        std::thread::sleep(Duration::from_millis(800));
        drop(lock_file);

        let status = child.wait().unwrap();
        assert!(status.success(), "updater helper should succeed once lock clears");
        assert_eq!(fs::read(&target).unwrap(), b"NEW_VERSION_1_4_1");
        assert!(!staged_new.exists(), "staged .new file should be consumed");
        assert!(!downloaded.exists(), "download cache should be removed");
        assert!(
            !base.join("GameVault.exe.old").exists(),
            "old backup should be deleted after swap"
        );
        assert!(!script.exists(), "helper script should self-clean");

        let _ = fs::remove_dir_all(&base);
    }
}

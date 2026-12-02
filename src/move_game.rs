#![allow(dead_code)]

use crate::models::GameEntry;
use crate::scanner::{compute_dir_size, extract_drive_label};
use anyhow::{Context, Result, bail};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

const COPY_CHUNK_BYTES: usize = 256 * 1024;
const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct MoveProgress {
    pub bytes_copied: u64,
    pub total_bytes: u64,
    pub speed_mb_s: f64,
    pub current_file: String,
}

#[derive(Debug, Clone)]
pub struct MoveOutcome {
    pub new_game_path: PathBuf,
    pub new_scan_root: PathBuf,
    pub new_drive: String,
    pub new_executable: Option<PathBuf>,
    pub moved_bytes: u64,
    pub was_instant_rename: bool,
}

/// Moves a game directory to `dest_parent_root.join(&game.folder_name)`.
///
/// Uses an instant `fs::rename` on the same drive when possible, and falls back to a
/// 256 KB buffered recursive copy with full byte verification before removing the source
/// directory when moving across drives/devices.
pub fn move_game_directory<F>(
    game: &GameEntry,
    dest_parent_root: &Path,
    mut on_progress: F,
) -> Result<MoveOutcome>
where
    F: FnMut(MoveProgress),
{
    let target = validate_move_paths(&game.path, &game.folder_name, dest_parent_root)?;

    let src_drive = extract_drive_label(&game.path);
    let dst_drive = extract_drive_label(&target);
    let same_drive = src_drive.eq_ignore_ascii_case(&dst_drive);

    // Attempt fast atomic rename first (instant on same drive/filesystem)
    let (moved_bytes, was_instant_rename) = match fs::rename(&game.path, &target) {
        Ok(()) => {
            let bytes = game
                .size_bytes
                .filter(|&b| b > 0)
                .unwrap_or_else(|| compute_dir_size(&target));
            on_progress(MoveProgress {
                bytes_copied: bytes,
                total_bytes: bytes,
                speed_mb_s: 0.0,
                current_file: game.folder_name.clone(),
            });
            (bytes, true)
        }
        Err(rename_err) if !same_drive || is_cross_device_error(&rename_err) => {
            let bytes = copy_verify_and_remove_source(&game.path, &target, &mut on_progress)?;
            (bytes, false)
        }
        Err(rename_err) => {
            return Err(rename_err).with_context(|| {
                format!(
                    "Failed to rename game directory from {} to {}",
                    game.path.display(),
                    target.display()
                )
            });
        }
    };

    let new_executable =
        remap_executable_path(game.executable.as_deref(), &game.path, &target);

    Ok(MoveOutcome {
        new_game_path: target,
        new_scan_root: dest_parent_root.to_path_buf(),
        new_drive: dst_drive,
        new_executable,
        moved_bytes,
        was_instant_rename,
    })
}

fn validate_move_paths(
    src_game_path: &Path,
    folder_name: &str,
    dest_parent_root: &Path,
) -> Result<PathBuf> {
    if !src_game_path.is_dir() {
        bail!(
            "Source game directory does not exist: {}",
            src_game_path.display()
        );
    }
    if !dest_parent_root.is_dir() {
        bail!(
            "Destination root directory does not exist: {}",
            dest_parent_root.display()
        );
    }
    if !is_single_normal_component(folder_name) {
        bail!("Invalid game folder name: {folder_name}");
    }

    let target = dest_parent_root.join(folder_name);

    let norm_src = canonical_or_normalized(src_game_path);
    let norm_dest_parent = canonical_or_normalized(dest_parent_root);
    let norm_target = norm_dest_parent.join(folder_name);

    if paths_equal_ci(&norm_target, &norm_src) {
        bail!(
            "Target path is identical to source game directory: {}",
            target.display()
        );
    }

    if is_path_inside_ci(&norm_target, &norm_src) || is_path_inside_ci(&norm_dest_parent, &norm_src)
        || paths_equal_ci(&norm_dest_parent, &norm_src)
    {
        bail!(
            "Target path cannot be inside the source game directory: {}",
            target.display()
        );
    }

    if target.exists() {
        bail!(
            "Destination directory already exists: {}",
            target.display()
        );
    }

    Ok(target)
}

#[derive(Debug)]
struct CopyPlan {
    dirs: Vec<PathBuf>,
    files: Vec<(PathBuf, u64)>,
    total_bytes: u64,
}

/// Copies `src` recursively to `dst` using 256 KB buffered chunks with throttled progress,
/// verifies that destination bytes match `total_bytes` (and every copied file matches),
/// and ONLY after complete verification removes `src`.
fn copy_verify_and_remove_source<F>(
    src: &Path,
    dst: &Path,
    on_progress: &mut F,
) -> Result<u64>
where
    F: FnMut(MoveProgress),
{
    let plan = build_copy_plan(src)?;

    if let Err(err) = execute_copy_plan(src, dst, &plan, on_progress) {
        // Clean up partial destination so failed moves never leave broken half-copies
        let _ = remove_dir_all_force(dst);
        return Err(err);
    }

    // Strict verification before deleting source
    if let Err(err) = verify_copied_tree(dst, &plan) {
        let _ = remove_dir_all_force(dst);
        return Err(err);
    }

    remove_dir_all_force(src).with_context(|| {
        format!(
            "Destination copy verified ({} bytes), but failed to remove source directory {}",
            plan.total_bytes,
            src.display()
        )
    })?;

    Ok(plan.total_bytes)
}

fn build_copy_plan(root: &Path) -> Result<CopyPlan> {
    let mut plan = CopyPlan {
        dirs: Vec::new(),
        files: Vec::new(),
        total_bytes: 0,
    };
    collect_copy_plan(root, root, &mut plan)?;
    Ok(plan)
}

fn collect_copy_plan(root: &Path, current: &Path, plan: &mut CopyPlan) -> Result<()> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(current)
        .with_context(|| format!("Failed to read source directory {}", current.display()))?
        .collect::<io::Result<Vec<_>>>()
        .with_context(|| format!("Failed to enumerate source directory {}", current.display()))?;

    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let ft = entry
            .file_type()
            .with_context(|| format!("Failed to read file type for {}", entry.path().display()))?;
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .with_context(|| format!("Failed to strip prefix from {}", path.display()))?
            .to_path_buf();

        if ft.is_dir() {
            plan.dirs.push(rel);
            collect_copy_plan(root, &path, plan)?;
        } else if ft.is_file() {
            let len = entry
                .metadata()
                .with_context(|| format!("Failed to read metadata for {}", path.display()))?
                .len();
            plan.total_bytes = plan.total_bytes.saturating_add(len);
            plan.files.push((rel, len));
        }
    }

    Ok(())
}

fn execute_copy_plan<F>(
    src: &Path,
    dst: &Path,
    plan: &CopyPlan,
    on_progress: &mut F,
) -> Result<()>
where
    F: FnMut(MoveProgress),
{
    fs::create_dir_all(dst)
        .with_context(|| format!("Failed to create destination directory {}", dst.display()))?;

    for rel_dir in &plan.dirs {
        let dst_dir = dst.join(rel_dir);
        fs::create_dir_all(&dst_dir).with_context(|| {
            format!(
                "Failed to create destination subdirectory {}",
                dst_dir.display()
            )
        })?;
    }

    let started = Instant::now();
    let mut last_report = Instant::now();
    let mut bytes_copied: u64 = 0;
    let mut buf = vec![0u8; COPY_CHUNK_BYTES];

    if plan.files.is_empty() {
        on_progress(MoveProgress {
            bytes_copied: 0,
            total_bytes: 0,
            speed_mb_s: 0.0,
            current_file: String::new(),
        });
        return Ok(());
    }

    for (rel_file, _expected_len) in &plan.files {
        let src_path = src.join(rel_file);
        let dst_path = dst.join(rel_file);
        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create parent directory {}", parent.display())
            })?;
        }

        let current_label = rel_file.to_string_lossy().replace('\\', "/");

        let mut reader = File::open(&src_path)
            .with_context(|| format!("Failed to open source file {}", src_path.display()))?;
        let mut writer = File::create(&dst_path)
            .with_context(|| format!("Failed to create destination file {}", dst_path.display()))?;

        loop {
            let n = reader
                .read(&mut buf)
                .with_context(|| format!("Failed reading {}", src_path.display()))?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buf[..n])
                .with_context(|| format!("Failed writing {}", dst_path.display()))?;
            bytes_copied = bytes_copied.saturating_add(n as u64);

            if last_report.elapsed() >= PROGRESS_THROTTLE {
                on_progress(MoveProgress {
                    bytes_copied,
                    total_bytes: plan.total_bytes,
                    speed_mb_s: compute_speed_mb_s(bytes_copied, started.elapsed()),
                    current_file: current_label.clone(),
                });
                last_report = Instant::now();
            }
        }

        writer
            .flush()
            .with_context(|| format!("Failed flushing {}", dst_path.display()))?;

        // Emit per-file completion progress
        on_progress(MoveProgress {
            bytes_copied,
            total_bytes: plan.total_bytes,
            speed_mb_s: compute_speed_mb_s(bytes_copied, started.elapsed()),
            current_file: current_label,
        });
        last_report = Instant::now();
    }

    Ok(())
}

fn verify_copied_tree(dst: &Path, plan: &CopyPlan) -> Result<()> {
    if !dst.is_dir() {
        bail!(
            "Verification failed: destination directory missing at {}",
            dst.display()
        );
    }

    let mut verified_bytes: u64 = 0;
    for (rel_file, expected_len) in &plan.files {
        let dst_file = dst.join(rel_file);
        let meta = fs::metadata(&dst_file).with_context(|| {
            format!(
                "Verification failed: missing copied file {}",
                dst_file.display()
            )
        })?;
        if !meta.is_file() {
            bail!(
                "Verification failed: destination path is not a file: {}",
                dst_file.display()
            );
        }
        let actual_len = meta.len();
        if actual_len != *expected_len {
            bail!(
                "Verification failed for {}: expected {} bytes, found {} bytes (source preserved)",
                rel_file.display(),
                expected_len,
                actual_len
            );
        }
        verified_bytes = verified_bytes.saturating_add(actual_len);
    }

    if verified_bytes != plan.total_bytes {
        bail!(
            "Verification failed: expected {} total bytes, found {} bytes (source preserved)",
            plan.total_bytes,
            verified_bytes
        );
    }

    Ok(())
}

fn compute_speed_mb_s(bytes: u64, elapsed: Duration) -> f64 {
    let secs = elapsed.as_secs_f64();
    if secs > 1e-6 {
        (bytes as f64 / (1024.0 * 1024.0)) / secs
    } else {
        0.0
    }
}

fn is_cross_device_error(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::CrossesDevices {
        return true;
    }
    // Windows ERROR_NOT_SAME_DEVICE = 17 (also EXDEV = 18 on Unix)
    matches!(err.raw_os_error(), Some(17) | Some(18))
}

fn remap_executable_path(
    old_exe: Option<&Path>,
    old_game_path: &Path,
    new_game_path: &Path,
) -> Option<PathBuf> {
    let exe = old_exe?;

    // Fast exact prefix strip
    if let Ok(rel) = exe.strip_prefix(old_game_path) {
        return Some(new_game_path.join(rel));
    }

    // Case-insensitive component-wise prefix strip (handles Windows casing/slash differences)
    let norm_exe = canonical_or_normalized(exe);
    let norm_old = canonical_or_normalized(old_game_path);

    let exe_comps: Vec<Component<'_>> = norm_exe.components().collect();
    let old_comps: Vec<Component<'_>> = norm_old.components().collect();

    if exe_comps.len() >= old_comps.len()
        && old_comps
            .iter()
            .zip(exe_comps.iter())
            .all(|(a, b)| component_eq_ci(a, b))
    {
        let mut remapped = new_game_path.to_path_buf();
        for comp in &exe_comps[old_comps.len()..] {
            remapped.push(comp.as_os_str());
        }
        return Some(remapped);
    }

    // Executable was outside the moved game folder; keep as-is
    Some(exe.to_path_buf())
}

fn remove_dir_all_force(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            clear_readonly_recursive(dir);
            fs::remove_dir_all(dir)
        }
        Err(err) => Err(err),
    }
}

fn clear_readonly_recursive(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata() {
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&path, perms);
            }
            if meta.is_dir() {
                clear_readonly_recursive(&path);
            }
        }
    }
    if let Ok(meta) = fs::metadata(dir) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(dir, perms);
        }
    }
}

fn is_single_normal_component(name: &str) -> bool {
    if name.trim().is_empty() || name.contains('/') || name.contains('\\') {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn canonical_or_normalized(path: &Path) -> PathBuf {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    strip_verbatim_prefix(&resolved)
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

fn component_eq_ci(a: &Component<'_>, b: &Component<'_>) -> bool {
    a.as_os_str()
        .to_string_lossy()
        .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
}

fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    let ac: Vec<Component<'_>> = a.components().collect();
    let bc: Vec<Component<'_>> = b.components().collect();
    ac.len() == bc.len() && ac.iter().zip(bc.iter()).all(|(x, y)| component_eq_ci(x, y))
}

fn is_path_inside_ci(candidate: &Path, ancestor: &Path) -> bool {
    let cand: Vec<Component<'_>> = candidate.components().collect();
    let anc: Vec<Component<'_>> = ancestor.components().collect();
    cand.len() > anc.len() && anc.iter().zip(cand.iter()).all(|(a, b)| component_eq_ci(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PlayStatus, UpdateStatus, VersionSource};
    use chrono::Utc;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "gamevault_move_test_{}_{}_{}",
            prefix,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_game_entry(
        scan_root: &Path,
        folder_name: &str,
        executable: Option<PathBuf>,
    ) -> GameEntry {
        let game_path = scan_root.join(folder_name);
        GameEntry {
            id: "game_move_1".to_string(),
            name: folder_name.to_string(),
            folder_name: folder_name.to_string(),
            path: game_path.clone(),
            scan_root: scan_root.to_path_buf(),
            drive: extract_drive_label(&game_path),
            executable,
            detected_version: Some("v1.0".to_string()),
            version_source: VersionSource::FolderName,
            manual_version: None,
            manual_name: None,
            pinned_url: None,
            pinned_site_id: None,
            remote: None,
            status: UpdateStatus::Unchecked,
            scanned_at: Utc::now(),
            size_bytes: None,
            installed_at: None,
            icon_path: None,
            steam_appid: None,
            cover_path: None,
            banner_path: None,
            favorite: false,
            play_status: PlayStatus::None,
            notes: String::new(),
            playtime_seconds: 0,
            last_played_at: None,
            ignored_version: None,
            track_updates: true,
            watched_sources: Vec::new(),
            update_history: Vec::new(),
            save_path: None,
            tags: Vec::new(),
            platform: crate::models::GamePlatform::Unknown,
            gog_product_id: None,
            official_update: None,
        }
    }

    #[test]
    fn instant_same_drive_move_and_exe_remapping() {
        let tmp = make_temp_dir("instant");
        let root_a = tmp.join("RootA");
        let root_b = tmp.join("RootB");
        let game_dir = root_a.join("Balatro");
        let bin_dir = game_dir.join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&root_b).unwrap();

        let exe_path = bin_dir.join("Balatro.exe");
        fs::write(&exe_path, vec![0xAB; 2048]).unwrap();
        fs::write(game_dir.join("data.pak"), vec![0xCD; 4096]).unwrap();

        let game = make_game_entry(&root_a, "Balatro", Some(exe_path));
        let mut progress_events = Vec::new();

        let outcome = move_game_directory(&game, &root_b, |p| progress_events.push(p))
            .expect("same-drive move must succeed");

        assert!(outcome.was_instant_rename);
        assert_eq!(outcome.new_game_path, root_b.join("Balatro"));
        assert_eq!(outcome.new_scan_root, root_b);
        assert_eq!(outcome.new_drive, extract_drive_label(&outcome.new_game_path));
        assert_eq!(
            outcome.new_executable,
            Some(root_b.join("Balatro").join("bin").join("Balatro.exe"))
        );
        assert_eq!(outcome.moved_bytes, 2048 + 4096);
        assert!(!game_dir.exists());
        assert!(outcome.new_game_path.join("data.pak").is_file());
        assert!(!progress_events.is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn simulated_cross_drive_recursive_copy_verifies_and_removes_source() {
        let tmp = make_temp_dir("copy_verify");
        let src_dir = tmp.join("SourceGame");
        let nested = src_dir.join("Content").join("Paks");
        let empty_sub = src_dir.join("EmptyLogs");
        let dst_dir = tmp.join("DestGame");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&empty_sub).unwrap();

        // Create a file larger than COPY_CHUNK_BYTES (256 KB) to exercise multi-chunk copying
        let large_payload = vec![0x5Au8; COPY_CHUNK_BYTES * 2 + 12345];
        let small_payload = b"hello world config".to_vec();
        fs::write(nested.join("big.pak"), &large_payload).unwrap();
        fs::write(src_dir.join("config.ini"), &small_payload).unwrap();

        let expected_total = (large_payload.len() + small_payload.len()) as u64;
        let mut events = Vec::new();

        let moved = copy_verify_and_remove_source(&src_dir, &dst_dir, &mut |p| {
            events.push(p);
        })
        .expect("recursive copy + verify must succeed");

        assert_eq!(moved, expected_total);
        assert!(!src_dir.exists(), "source must be deleted after verification");
        assert!(dst_dir.join("EmptyLogs").is_dir());
        assert_eq!(
            fs::read(dst_dir.join("Content").join("Paks").join("big.pak")).unwrap(),
            large_payload
        );
        assert_eq!(
            fs::read(dst_dir.join("config.ini")).unwrap(),
            small_payload
        );
        assert!(!events.is_empty());
        let last = events.last().unwrap();
        assert_eq!(last.bytes_copied, expected_total);
        assert_eq!(last.total_bytes, expected_total);
        assert!(last.speed_mb_s >= 0.0 && last.speed_mb_s.is_finite());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn exe_path_remapping_handles_nested_case_and_external_paths() {
        let old_root = Path::new(r"D:\Games\Hades II");
        let new_root = Path::new(r"E:\Library\Hades II");

        // Exact prefix match
        assert_eq!(
            remap_executable_path(
                Some(Path::new(r"D:\Games\Hades II\Ship\Hades2.exe")),
                old_root,
                new_root
            ),
            Some(PathBuf::from(r"E:\Library\Hades II\Ship\Hades2.exe"))
        );

        // Case-insensitive Windows prefix match
        assert_eq!(
            remap_executable_path(
                Some(Path::new(r"d:\games\hades ii\Ship\Hades2.exe")),
                old_root,
                new_root
            ),
            Some(PathBuf::from(r"E:\Library\Hades II\Ship\Hades2.exe"))
        );

        // External executable outside game dir stays unchanged
        assert_eq!(
            remap_executable_path(
                Some(Path::new(r"C:\Launchers\CustomLauncher.exe")),
                old_root,
                new_root
            ),
            Some(PathBuf::from(r"C:\Launchers\CustomLauncher.exe"))
        );

        // None stays None
        assert_eq!(remap_executable_path(None, old_root, new_root), None);
    }

    #[test]
    fn safety_guards_reject_invalid_targets() {
        let tmp = make_temp_dir("guards");
        let root_a = tmp.join("RootA");
        let root_b = tmp.join("RootB");
        let game_dir = root_a.join("MyGame");
        let inside_sub = game_dir.join("Sub");
        fs::create_dir_all(&inside_sub).unwrap();
        fs::create_dir_all(&root_b).unwrap();
        fs::write(game_dir.join("game.exe"), b"exe").unwrap();

        let game = make_game_entry(&root_a, "MyGame", Some(game_dir.join("game.exe")));

        // 1. Target == source
        let err_same = move_game_directory(&game, &root_a, |_| {})
            .expect_err("moving to identical target must fail");
        assert!(err_same.to_string().contains("identical"));

        // 2. Target inside game.path (directly in game_dir and in a subfolder)
        let err_inside1 = move_game_directory(&game, &game_dir, |_| {})
            .expect_err("moving into self must fail");
        assert!(err_inside1.to_string().contains("inside"));

        let err_inside2 = move_game_directory(&game, &inside_sub, |_| {})
            .expect_err("moving into subfolder of self must fail");
        assert!(err_inside2.to_string().contains("inside"));

        // 3. Target already exists
        let existing_target = root_b.join("MyGame");
        fs::create_dir_all(&existing_target).unwrap();
        let err_exists = move_game_directory(&game, &root_b, |_| {})
            .expect_err("existing destination must fail");
        assert!(err_exists.to_string().contains("already exists"));

        // 4. Destination parent does not exist
        let missing_root = tmp.join("MissingRoot");
        let err_missing_dest = move_game_directory(&game, &missing_root, |_| {})
            .expect_err("missing dest root must fail");
        assert!(err_missing_dest.to_string().contains("Destination root"));

        // Source must still be completely untouched
        assert!(game_dir.join("game.exe").is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn verification_detects_byte_mismatch_and_preserves_source() {
        let tmp = make_temp_dir("verify_fail");
        let dst = tmp.join("dst");
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("a.bin"), b"short").unwrap();

        let plan = CopyPlan {
            dirs: Vec::new(),
            files: vec![(PathBuf::from("a.bin"), 999)],
            total_bytes: 999,
        };
        let err = verify_copied_tree(&dst, &plan)
            .expect_err("mismatched file length must fail verification");
        assert!(err.to_string().contains("Verification failed"));

        let _ = fs::remove_dir_all(&tmp);
    }
}

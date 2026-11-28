use std::collections::{BTreeSet, HashMap};

/// Real free and total disk capacity for a Windows drive volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriveDiskInfo {
    pub free_bytes: u64,
    pub total_bytes: u64,
}

impl DriveDiskInfo {
    pub fn used_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.free_bytes)
    }

    pub fn used_percent(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            ((self.used_bytes() as f64 / self.total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
        }
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDiskFreeSpaceExW(
        lp_directory_name: *const u16,
        lp_free_bytes_available_to_caller: *mut u64,
        lp_total_number_of_bytes: *mut u64,
        lp_total_number_of_free_bytes: *mut u64,
    ) -> i32;
}

/// Normalize a drive label (e.g. `"C:"`, `"D:\\Games"`) into a root path accepted by `GetDiskFreeSpaceExW`.
fn normalize_drive_root(drive_or_path: &str) -> Option<String> {
    let trimmed = drive_or_path.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Local") || trimmed.eq_ignore_ascii_case("LAN") {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let letter = (bytes[0] as char).to_ascii_uppercase();
        return Some(format!("{letter}:\\"));
    }
    if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
        let letter = (bytes[0] as char).to_ascii_uppercase();
        return Some(format!("{letter}:\\"));
    }
    if trimmed.starts_with("\\\\") {
        let mut s = trimmed.to_string();
        if !s.ends_with('\\') {
            s.push('\\');
        }
        return Some(s);
    }
    None
}

/// Query real free and total disk capacity for a drive (e.g. `"C:"`, `"C:\\"`, `"D:\\Games"`).
#[cfg(windows)]
pub fn query_drive_disk_info(drive_or_path: &str) -> Option<DriveDiskInfo> {
    let root = normalize_drive_root(drive_or_path)?;
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();

    let mut free_available: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;

    // SAFETY: `wide` is null-terminated UTF-16 and all output pointers are valid stack locals.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            &mut total_bytes,
            &mut total_free,
        )
    };
    if ok != 0 && total_bytes > 0 {
        Some(DriveDiskInfo {
            free_bytes: free_available,
            total_bytes,
        })
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn query_drive_disk_info(_drive_or_path: &str) -> Option<DriveDiskInfo> {
    None
}

/// Query disk space info for a unique set of drive labels (e.g. `["C:", "D:", "E:"]`).
pub fn collect_drive_stats(
    drives: impl IntoIterator<Item = String>,
) -> HashMap<String, DriveDiskInfo> {
    let unique: BTreeSet<String> = drives.into_iter().collect();
    let mut out = HashMap::new();
    for drive in unique {
        if let Some(info) = query_drive_disk_info(&drive) {
            out.insert(drive, info);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_used_percent_safely() {
        let info = DriveDiskInfo {
            free_bytes: 200,
            total_bytes: 1000,
        };
        assert_eq!(info.used_bytes(), 800);
        assert!((info.used_percent() - 80.0).abs() < 0.01);

        let zero = DriveDiskInfo {
            free_bytes: 0,
            total_bytes: 0,
        };
        assert_eq!(zero.used_percent(), 0.0);
    }

    #[cfg(windows)]
    #[test]
    fn queries_windows_c_drive_disk_space() {
        let info = query_drive_disk_info("C:\\").expect("C:\\ disk space should be readable");
        assert!(info.total_bytes > 0);
        assert!(info.free_bytes <= info.total_bytes);

        let info_short = query_drive_disk_info("C:").expect("C: label should work");
        assert_eq!(info_short.total_bytes, info.total_bytes);
    }
}

use crate::models::{AppData, UpdateStatus};
use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;

pub fn data_file_path() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GameVault").join("library.json")
}

pub fn load_app_data() -> AppData {
    let path = data_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppData::default();
    };
    let mut data: AppData = serde_json::from_str(&raw).unwrap_or_default();
    data.table_prefs.ensure_v2_date_columns();
    // Reset any transient "Checking" state left over from an abrupt exit.
    for game in &mut data.games {
        if matches!(game.status, UpdateStatus::Checking) {
            game.status = if game.remote.is_some() {
                UpdateStatus::NeedsReview
            } else {
                UpdateStatus::Unchecked
            };
        }
    }
    data
}

pub fn save_app_data(data: &AppData) -> Result<()> {
    let path = data_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create dir {}", parent.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(data).context("serialize app data")?;
    fs::write(&tmp, json).with_context(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, &path).or_else(|_| {
        // Fallback on Windows if rename over existing file fails in rare race conditions
        fs::copy(&tmp, &path)?;
        let _ = fs::remove_file(&tmp);
        Ok::<_, std::io::Error>(())
    })?;
    Ok(())
}

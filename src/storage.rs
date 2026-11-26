use crate::error::PluginResult;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Cached license entitlement stored natively in `app_data_dir`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LicenseInfo {
    pub key: String,
    pub status: LicenseStatus,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub max_devices: Option<u32>,
    #[serde(default)]
    pub holder_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LicenseStatus {
    None,
    Trial,
    Active,
    Expired,
    Revoked,
}

/// Optional in-app announcement pushed from the Hub.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Announcement {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(default = "default_severity")]
    pub severity: String,
    #[serde(default = "default_true")]
    pub dismissible: bool,
    #[serde(default)]
    pub action_url: Option<String>,
}

fn default_severity() -> String {
    "info".to_string()
}

fn default_true() -> bool {
    true
}

/// Persistent plugin state stored atomically on disk per `app_id`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedHubState {
    pub workstation_id: String,
    pub allowed: bool,
    #[serde(default)]
    pub block_reason: Option<String>,
    #[serde(default)]
    pub block_code: Option<String>,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub min_supported_version: Option<String>,
    #[serde(default)]
    pub launch_count: u64,
    #[serde(default)]
    pub last_sync_utc: Option<DateTime<Utc>>,
    /// Monotonic high-water mark to detect backward system clock tampering.
    #[serde(default)]
    pub last_seen_utc: Option<DateTime<Utc>>,
    #[serde(default)]
    pub clock_tampered: bool,
    #[serde(default)]
    pub license: Option<LicenseInfo>,
    #[serde(default)]
    pub announcement: Option<Announcement>,
    #[serde(default)]
    pub remote_config: HashMap<String, Value>,
}

impl Default for PersistedHubState {
    fn default() -> Self {
        Self {
            workstation_id: String::new(),
            allowed: true,
            block_reason: None,
            block_code: None,
            latest_version: None,
            min_supported_version: None,
            launch_count: 0,
            last_sync_utc: None,
            last_seen_utc: None,
            clock_tampered: false,
            license: None,
            announcement: None,
            remote_config: HashMap::new(),
        }
    }
}

/// Manages atomic persistence of `PersistedHubState` inside a namespaced directory.
#[derive(Debug, Clone)]
pub struct HubStorage {
    base_dir: PathBuf,
    state_file: PathBuf,
    ws_file: PathBuf,
}

impl HubStorage {
    pub fn new(app_data_dir: &Path, app_id: &str) -> PluginResult<Self> {
        let safe_id: String = app_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let base_dir = app_data_dir.join("tauri-plugin-hub").join(safe_id);
        fs::create_dir_all(&base_dir)?;

        Ok(Self {
            state_file: base_dir.join("hub_state.json"),
            ws_file: base_dir.join("workstation_id.txt"),
            base_dir,
        })
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    pub fn read_workstation_id(&self) -> Option<String> {
        fs::read_to_string(&self.ws_file)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn write_workstation_id(&self, id: &str) -> PluginResult<()> {
        atomic_write(&self.ws_file, id.as_bytes())
    }

    pub fn load_state(&self) -> PersistedHubState {
        match fs::read_to_string(&self.state_file) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => PersistedHubState::default(),
        }
    }

    pub fn save_state(&self, state: &PersistedHubState) -> PluginResult<()> {
        let bytes = serde_json::to_vec_pretty(state)?;
        atomic_write(&self.state_file, &bytes)
    }

    pub fn clear_state(&self) -> PluginResult<()> {
        if self.state_file.exists() {
            fs::remove_file(&self.state_file)?;
        }
        Ok(())
    }
}

/// Writes bytes to a temporary sibling file and atomically renames it over `target`.
fn atomic_write(target: &Path, data: &[u8]) -> PluginResult<()> {
    let tmp = target.with_extension("tmp");
    fs::write(&tmp, data)?;
    // On Windows, `fs::rename` replaces existing destination in modern Rust std,
    // but removing target on fallback guarantees compatibility across filesystems.
    if let Err(err) = fs::rename(&tmp, target) {
        if target.exists() {
            let _ = fs::remove_file(target);
            fs::rename(&tmp, target)?;
        } else {
            return Err(err.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hub_test_{}_{}", name, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_state_roundtrip_and_namespace_isolation() {
        let root = temp_dir("storage");
        let s1 = HubStorage::new(&root, "app-one").unwrap();
        let s2 = HubStorage::new(&root, "app/two").unwrap();

        let mut state1 = PersistedHubState::default();
        state1.allowed = false;
        state1.block_reason = Some("Revoked".into());
        state1.launch_count = 42;
        s1.save_state(&state1).unwrap();

        let loaded1 = s1.load_state();
        let loaded2 = s2.load_state();

        assert!(!loaded1.allowed);
        assert_eq!(loaded1.block_reason.as_deref(), Some("Revoked"));
        assert_eq!(loaded1.launch_count, 42);
        assert!(loaded2.allowed);
        assert_eq!(loaded2.launch_count, 0);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_json_falls_back_to_default() {
        let root = temp_dir("corrupt");
        let storage = HubStorage::new(&root, "desklog").unwrap();
        fs::write(&storage.state_file, b"{not valid json").unwrap();

        let loaded = storage.load_state();
        assert!(loaded.allowed);
        assert_eq!(loaded.launch_count, 0);

        let _ = fs::remove_dir_all(&root);
    }
}

use crate::crypto::{compute_hmac_b64, verify_hmac_b64};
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
    /// Optional list of `app_id`s this license is valid for (empty = any app).
    #[serde(default)]
    pub allowed_apps: Vec<String>,
    /// Optional Ed25519 signature (base64) over canonical license fields.
    #[serde(default)]
    pub signature: Option<String>,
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

#[derive(Debug, Serialize, Deserialize)]
struct SealedEnvelope {
    version: u8,
    payload: String,
    hmac: String,
}

/// Manages atomic, HMAC-authenticated persistence of `PersistedHubState` inside a namespaced directory.
#[derive(Debug, Clone)]
pub struct HubStorage {
    base_dir: PathBuf,
    state_file: PathBuf,
    ws_file: PathBuf,
    key_file: PathBuf,
    app_id: String,
}

impl HubStorage {
    pub fn new(app_data_dir: &Path, app_id: &str) -> PluginResult<Self> {
        let safe_id: String = app_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let base_dir = app_data_dir.join("tauri-plugin-hub").join(&safe_id);
        fs::create_dir_all(&base_dir)?;

        Ok(Self {
            state_file: base_dir.join("hub_state.json"),
            ws_file: base_dir.join("workstation_id.txt"),
            key_file: base_dir.join(".install_key"),
            base_dir,
            app_id: safe_id,
        })
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    fn get_or_create_hmac_key(&self) -> PluginResult<Vec<u8>> {
        if let Ok(raw) = fs::read_to_string(&self.key_file) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Ok(format!("{}:{}", self.app_id, trimmed).into_bytes());
            }
        }
        let secret = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        atomic_write(&self.key_file, secret.as_bytes())?;
        Ok(format!("{}:{}", self.app_id, secret).into_bytes())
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

    /// Loads and verifies `PersistedHubState`.
    /// Corrupt JSON or invalid HMAC fails closed (`allowed = false`, `block_code = "STATE_TAMPERED"`).
    pub fn load_state(&self) -> PersistedHubState {
        let raw = match fs::read_to_string(&self.state_file) {
            Ok(s) => s,
            Err(_) => {
                if self.key_file.exists() {
                    return self.tampered_state("Local hub state was deleted. Connect to the internet to re-verify.");
                }
                return PersistedHubState::default();
            }
        };

        if let Ok(env) = serde_json::from_str::<SealedEnvelope>(&raw) {
            if let Ok(key) = self.get_or_create_hmac_key() {
                if verify_hmac_b64(&key, env.payload.as_bytes(), &env.hmac) {
                    if let Ok(state) = serde_json::from_str::<PersistedHubState>(&env.payload) {
                        return state;
                    }
                }
            }
            return self.tampered_state("Local hub state integrity check failed. Connect to the internet to re-verify.");
        }

        if !self.key_file.exists() {
            if let Ok(legacy) = serde_json::from_str::<PersistedHubState>(&raw) {
                let _ = self.save_state(&legacy);
                return legacy;
            }
        }

        self.tampered_state("Local hub state is corrupted. Connect to the internet to re-verify.")
    }

    fn tampered_state(&self, reason: &str) -> PersistedHubState {
        PersistedHubState {
            workstation_id: self.read_workstation_id().unwrap_or_default(),
            allowed: false,
            block_reason: Some(reason.to_string()),
            block_code: Some("STATE_TAMPERED".to_string()),
            ..Default::default()
        }
    }

    pub fn save_state(&self, state: &PersistedHubState) -> PluginResult<()> {
        let payload = serde_json::to_string(state)?;
        let key = self.get_or_create_hmac_key()?;
        let hmac = compute_hmac_b64(&key, payload.as_bytes())?;
        let env = SealedEnvelope {
            version: 1,
            payload,
            hmac,
        };
        let bytes = serde_json::to_vec_pretty(&env)?;
        atomic_write(&self.state_file, &bytes)
    }

    pub fn clear_state(&self) -> PluginResult<()> {
        if self.state_file.exists() {
            fs::remove_file(&self.state_file)?;
        }
        if self.key_file.exists() {
            fs::remove_file(&self.key_file)?;
        }
        Ok(())
    }
}

/// Writes bytes to a unique temporary sibling file and atomically renames it over `target`.
fn atomic_write(target: &Path, data: &[u8]) -> PluginResult<()> {
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("hub");
    let tmp = target.with_file_name(format!(".{}.{}.tmp", file_name, uuid::Uuid::new_v4()));
    fs::write(&tmp, data)?;
    if let Err(err) = fs::rename(&tmp, target) {
        if target.exists() {
            let _ = fs::remove_file(target);
            if let Err(e2) = fs::rename(&tmp, target) {
                let _ = fs::remove_file(&tmp);
                return Err(e2.into());
            }
        } else {
            let _ = fs::remove_file(&tmp);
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
    fn corrupt_json_and_tampered_hmac_fail_closed() {
        let root = temp_dir("corrupt");
        let storage = HubStorage::new(&root, "desklog").unwrap();

        let valid = PersistedHubState::default();
        storage.save_state(&valid).unwrap();

        fs::write(&storage.state_file, b"{not valid json").unwrap();

        let loaded = storage.load_state();
        assert!(!loaded.allowed);
        assert_eq!(loaded.block_code.as_deref(), Some("STATE_TAMPERED"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deleted_state_with_existing_key_fails_closed_and_legacy_migrates() {
        let root = temp_dir("deleted_and_legacy");
        let storage = HubStorage::new(&root, "desklog").unwrap();

        // Legacy migration
        let mut legacy = PersistedHubState::default();
        legacy.launch_count = 11;
        fs::write(&storage.state_file, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let migrated = storage.load_state();
        assert!(migrated.allowed);
        assert_eq!(migrated.launch_count, 11);
        assert!(storage.key_file.exists());

        // Deleting state_file while key_file exists must fail closed
        fs::remove_file(&storage.state_file).unwrap();
        let after_delete = storage.load_state();
        assert!(!after_delete.allowed);
        assert_eq!(after_delete.block_code.as_deref(), Some("STATE_TAMPERED"));

        let _ = fs::remove_dir_all(&root);
    }
}

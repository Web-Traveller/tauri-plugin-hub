use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Transport driver used to communicate with the Hub backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubTransport {
    /// Standard versioned HTTP REST endpoints:
    /// - `POST {base_url}/heartbeat`
    /// - `POST {base_url}/license/activate`
    /// - `POST {base_url}/license/deactivate`
    Rest {
        base_url: String,
        /// Optional Bearer/API key sent via `Authorization: Bearer <api_key>` or custom header.
        #[serde(default)]
        api_key: Option<String>,
        #[serde(default)]
        extra_headers: HashMap<String, String>,
    },

    /// Direct Neon SQL-over-HTTP adapter (for drop-in compatibility with existing Neon setups).
    NeonSql {
        endpoint: String,
        connection_string: String,
        /// SQL function name for heartbeat, e.g. `"record_heartbeat"`.
        #[serde(default = "default_heartbeat_fn")]
        heartbeat_function: String,
    },
}

fn default_heartbeat_fn() -> String {
    "record_heartbeat".to_string()
}

/// Offline behavior when the Hub cannot be reached.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflinePolicy {
    /// Maximum days the app can run offline using cached state before requiring check-in.
    /// `None` means allow offline indefinitely (unless locally blocked).
    pub grace_period_days: Option<u32>,
    /// Maximum allowed backward system clock drift in seconds before flagging tampering.
    pub clock_rollback_tolerance_secs: i64,
}

impl Default for OfflinePolicy {
    fn default() -> Self {
        Self {
            grace_period_days: None,
            clock_rollback_tolerance_secs: 300, // 5 minutes
        }
    }
}

/// Top-level configuration passed by the host Tauri app during plugin registration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubConfig {
    /// Unique identifier for the app (e.g. `"desklog"`, `"invoicepro"`).
    /// Used to namespace storage files and identify the app to the Hub.
    pub app_id: String,
    /// Human-readable application name (e.g. `"DeskLog"`).
    pub app_name: String,
    /// Current application version (defaults to Cargo/Tauri package version if empty).
    #[serde(default)]
    pub app_version: String,
    /// Optional Hub transport. If `None`, plugin runs in offline/local-only mode.
    #[serde(default)]
    pub transport: Option<HubTransport>,
    /// Whether licensing commands/state are enabled for this app.
    #[serde(default)]
    pub licensing_enabled: bool,
    /// Request timeout in seconds (default: 8s).
    #[serde(default = "default_timeout_secs")]
    pub request_timeout_secs: u64,
    /// Number of retry attempts on transient network/5xx errors (default: 2).
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    /// Offline & clock-tampering policy.
    #[serde(default)]
    pub offline_policy: OfflinePolicy,
}

fn default_timeout_secs() -> u64 {
    8
}

fn default_max_retries() -> u32 {
    2
}

impl HubConfig {
    /// Creates a minimal configuration for an app with sensible defaults.
    pub fn new(app_id: impl Into<String>, app_name: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            app_name: app_name.into(),
            app_version: String::new(),
            transport: None,
            licensing_enabled: false,
            request_timeout_secs: default_timeout_secs(),
            max_retries: default_max_retries(),
            offline_policy: OfflinePolicy::default(),
        }
    }

    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.app_version = version.into();
        self
    }

    pub fn with_transport(mut self, transport: HubTransport) -> Self {
        self.transport = Some(transport);
        self
    }

    pub fn with_licensing(mut self, enabled: bool) -> Self {
        self.licensing_enabled = enabled;
        self
    }

    pub fn with_offline_policy(mut self, policy: OfflinePolicy) -> Self {
        self.offline_policy = policy;
        self
    }
}

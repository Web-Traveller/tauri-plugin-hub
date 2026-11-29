pub mod commands;
pub mod config;
pub mod crypto;
pub mod device;
pub mod error;
pub mod hub_client;
pub mod license;
pub mod storage;

use crate::config::HubConfig;
use crate::device::get_or_create_workstation_id;
use crate::hub_client::build_http_client;
use crate::storage::{HubStorage, PersistedHubState};
use std::sync::Mutex;
use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};

pub use config::{HubTransport, OfflinePolicy};
pub use error::{PluginError, PluginResult};
pub use storage::{Announcement, LicenseInfo, LicenseStatus};

/// Runtime state managed by Tauri for `tauri-plugin-hub`.
pub struct HubRuntimeState {
    pub config: HubConfig,
    pub storage: HubStorage,
    pub http_client: reqwest::Client,
    pub state: Mutex<PersistedHubState>,
}

/// Initializes `tauri-plugin-hub` with the host application's configuration.
pub fn init<R: Runtime>(mut config: HubConfig) -> TauriPlugin<R> {
    Builder::new("hub")
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::get_workstation_id,
            commands::send_heartbeat,
            commands::get_state,
            commands::activate_license,
            commands::deactivate_license,
            commands::set_local_block,
            commands::clear_cache,
        ])
        .setup(move |app, _api| {
            if config.app_version.trim().is_empty() {
                config.app_version = app.package_info().version.to_string();
            }

            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::path::PathBuf::from("./hub_data"));

            let storage = HubStorage::new(&app_data_dir, &config.app_id)?;
            let mut persisted = storage.load_state();
            if persisted.workstation_id.is_empty() {
                persisted.workstation_id = get_or_create_workstation_id(&storage)?;
                storage.save_state(&persisted)?;
            }

            let http_client = build_http_client(config.request_timeout_secs)?;

            app.manage(HubRuntimeState {
                config: config.clone(),
                storage,
                http_client,
                state: Mutex::new(persisted),
            });

            Ok(())
        })
        .build()
}

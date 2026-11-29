use crate::device::{compact_os_info, get_or_create_workstation_id};
use crate::error::{PluginError, PluginResult};
use crate::hub_client::{self, HeartbeatRequest, LicenseActionRequest};
use crate::license::{evaluate_local_policy, is_license_expired, validate_license_for_app};
use crate::storage::{Announcement, LicenseInfo, PersistedHubState};
use crate::HubRuntimeState;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use tauri::{AppHandle, Emitter, Runtime, State};

pub const EVENT_STATE_CHANGED: &str = "hub://state-changed";

/// Snapshot returned to the frontend on `bootstrap`, `send_heartbeat`, and `get_state`.
#[derive(Debug, Clone, Serialize)]
pub struct HubSnapshot {
    pub app_id: String,
    pub app_name: String,
    pub app_version: String,
    pub channel: String,
    pub workstation_id: String,
    pub allowed: bool,
    pub block_reason: Option<String>,
    pub block_code: Option<String>,
    pub latest_version: Option<String>,
    pub min_supported_version: Option<String>,
    pub launch_count: u64,
    pub clock_tampered: bool,
    pub licensing_enabled: bool,
    pub license_expired: bool,
    pub license: Option<LicenseInfo>,
    pub announcement: Option<Announcement>,
    pub remote_config: HashMap<String, Value>,
    pub last_sync_utc: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HeartbeatOptions {
    #[serde(default)]
    pub os_info: Option<String>,
    #[serde(default)]
    pub metadata: HashMap<String, Value>,
}

fn build_snapshot(runtime: &HubRuntimeState, persisted: &PersistedHubState) -> HubSnapshot {
    let now = Utc::now();
    let license_expired = persisted
        .license
        .as_ref()
        .is_some_and(|l| is_license_expired(l, now));

    HubSnapshot {
        app_id: runtime.config.app_id.clone(),
        app_name: runtime.config.app_name.clone(),
        app_version: runtime.config.app_version.clone(),
        channel: runtime.config.channel.clone(),
        workstation_id: persisted.workstation_id.clone(),
        allowed: persisted.allowed,
        block_reason: persisted.block_reason.clone(),
        block_code: persisted.block_code.clone(),
        latest_version: persisted.latest_version.clone(),
        min_supported_version: persisted.min_supported_version.clone(),
        launch_count: persisted.launch_count,
        clock_tampered: persisted.clock_tampered,
        licensing_enabled: runtime.config.licensing_enabled,
        license_expired,
        license: persisted.license.clone(),
        announcement: persisted.announcement.clone(),
        remote_config: persisted.remote_config.clone(),
        last_sync_utc: persisted.last_sync_utc.map(|t| t.to_rfc3339()),
    }
}

fn emit_snapshot<R: Runtime>(app: &AppHandle<R>, snapshot: &HubSnapshot) {
    let _ = app.emit(EVENT_STATE_CHANGED, snapshot);
}

fn apply_policy(runtime: &HubRuntimeState, guard: &mut PersistedHubState) {
    let eval = evaluate_local_policy(
        guard,
        &runtime.config.offline_policy,
        Utc::now(),
        &runtime.config.app_version,
        runtime.config.licensing_enabled && runtime.config.require_active_license,
    );
    if !eval.allowed {
        guard.allowed = false;
        guard.block_reason = eval.block_reason;
        guard.block_code = eval.block_code;
    }
}

#[tauri::command]
pub async fn bootstrap<R: Runtime>(
    app: AppHandle<R>,
    runtime: State<'_, HubRuntimeState>,
) -> PluginResult<HubSnapshot> {
    let snapshot = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        if guard.workstation_id.is_empty() {
            guard.workstation_id = get_or_create_workstation_id(&runtime.storage)?;
        }
        if let Some(ref lic) = guard.license {
            if validate_license_for_app(
                &runtime.config.app_id,
                &guard.workstation_id,
                lic,
                runtime.config.signing_public_key.as_deref(),
            )
            .is_err()
            {
                guard.license = None;
            }
        }
        apply_policy(&runtime, &mut guard);
        runtime.storage.save_state(&guard)?;
        build_snapshot(&runtime, &guard)
    };
    emit_snapshot(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn get_workstation_id(runtime: State<'_, HubRuntimeState>) -> PluginResult<String> {
    let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
    if guard.workstation_id.is_empty() {
        guard.workstation_id = get_or_create_workstation_id(&runtime.storage)?;
        runtime.storage.save_state(&guard)?;
    }
    Ok(guard.workstation_id.clone())
}

#[tauri::command]
pub async fn get_state(runtime: State<'_, HubRuntimeState>) -> PluginResult<HubSnapshot> {
    let guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
    Ok(build_snapshot(&runtime, &guard))
}

#[tauri::command]
pub async fn send_heartbeat<R: Runtime>(
    app: AppHandle<R>,
    options: Option<HeartbeatOptions>,
    runtime: State<'_, HubRuntimeState>,
) -> PluginResult<HubSnapshot> {
    let opts = options.unwrap_or_default();
    let (workstation_id, license_key) = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        if guard.workstation_id.is_empty() {
            guard.workstation_id = get_or_create_workstation_id(&runtime.storage)?;
        }
        (
            guard.workstation_id.clone(),
            guard.license.as_ref().map(|l| l.key.clone()),
        )
    };

    let req = HeartbeatRequest {
        app_id: runtime.config.app_id.clone(),
        app_name: runtime.config.app_name.clone(),
        app_version: runtime.config.app_version.clone(),
        channel: runtime.config.channel.clone(),
        workstation_id: workstation_id.clone(),
        os_info: compact_os_info(opts.os_info.as_deref()),
        license_key,
        metadata: opts.metadata,
    };

    let remote_res = hub_client::send_heartbeat(&runtime.http_client, &runtime.config, &req).await;

    let snapshot = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        let now = Utc::now();

        match remote_res {
            Ok(Some(remote)) => {
                guard.allowed = remote.allowed;
                guard.block_reason = remote.block_reason;
                guard.block_code = remote.block_code;
                guard.latest_version = remote.latest_version.or_else(|| guard.latest_version.clone());
                guard.min_supported_version = remote
                    .min_supported_version
                    .or_else(|| guard.min_supported_version.clone());
                if let Some(count) = remote.launch_count {
                    guard.launch_count = count;
                }
                if let Some(lic) = remote.license {
                    if validate_license_for_app(
                        &runtime.config.app_id,
                        &workstation_id,
                        &lic,
                        runtime.config.signing_public_key.as_deref(),
                    )
                    .is_ok()
                    {
                        guard.license = Some(lic);
                    }
                }
                guard.announcement = remote.announcement;
                if !remote.remote_config.is_empty() {
                    guard.remote_config = remote.remote_config;
                }
                guard.last_sync_utc = Some(now);
                guard.last_seen_utc = Some(now);
                guard.clock_tampered = false;
                apply_policy(&runtime, &mut guard);
            }
            Ok(None) | Err(_) => {
                // Offline or transport unconfigured: evaluate local policy without failing app launch
                apply_policy(&runtime, &mut guard);
            }
        }

        runtime.storage.save_state(&guard)?;
        build_snapshot(&runtime, &guard)
    };

    emit_snapshot(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn activate_license<R: Runtime>(
    app: AppHandle<R>,
    license_key: String,
    os_info: Option<String>,
    runtime: State<'_, HubRuntimeState>,
) -> PluginResult<HubSnapshot> {
    if !runtime.config.licensing_enabled {
        return Err(PluginError::LicensingDisabled);
    }
    let clean_key = license_key.trim().to_string();
    if clean_key.is_empty() {
        return Err(PluginError::License("License key cannot be empty".into()));
    }

    let workstation_id = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        if guard.workstation_id.is_empty() {
            guard.workstation_id = get_or_create_workstation_id(&runtime.storage)?;
        }
        guard.workstation_id.clone()
    };

    let req = LicenseActionRequest {
        app_id: runtime.config.app_id.clone(),
        workstation_id: workstation_id.clone(),
        license_key: clean_key,
        os_info: compact_os_info(os_info.as_deref()),
    };

    let resp =
        hub_client::send_license_action(&runtime.http_client, &runtime.config, "activate", &req)
            .await?;
    if !resp.valid {
        return Err(PluginError::License(
            resp.message.unwrap_or_else(|| "Invalid license key".into()),
        ));
    }

    if let Some(ref lic) = resp.license {
        validate_license_for_app(
            &runtime.config.app_id,
            &workstation_id,
            lic,
            runtime.config.signing_public_key.as_deref(),
        )?;
    }

    let snapshot = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        guard.license = resp.license;
        guard.last_sync_utc = Some(Utc::now());
        if guard.block_code.as_deref() == Some("LICENSE_EXPIRED")
            || guard.block_code.as_deref() == Some("LICENSE_REQUIRED")
        {
            guard.allowed = true;
            guard.block_reason = None;
            guard.block_code = None;
        }
        apply_policy(&runtime, &mut guard);
        runtime.storage.save_state(&guard)?;
        build_snapshot(&runtime, &guard)
    };

    emit_snapshot(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn deactivate_license<R: Runtime>(
    app: AppHandle<R>,
    os_info: Option<String>,
    force_local: Option<bool>,
    runtime: State<'_, HubRuntimeState>,
) -> PluginResult<HubSnapshot> {
    if !runtime.config.licensing_enabled {
        return Err(PluginError::LicensingDisabled);
    }

    let (workstation_id, license_key) = {
        let guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        let key = guard
            .license
            .as_ref()
            .map(|l| l.key.clone())
            .ok_or_else(|| PluginError::License("No active license to deactivate".into()))?;
        (guard.workstation_id.clone(), key)
    };

    let req = LicenseActionRequest {
        app_id: runtime.config.app_id.clone(),
        workstation_id,
        license_key,
        os_info: compact_os_info(os_info.as_deref()),
    };

    let server_res =
        hub_client::send_license_action(&runtime.http_client, &runtime.config, "deactivate", &req)
            .await;

    if let Err(err) = server_res {
        if !force_local.unwrap_or(false) {
            return Err(err);
        }
    }

    let snapshot = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        guard.license = None;
        apply_policy(&runtime, &mut guard);
        runtime.storage.save_state(&guard)?;
        build_snapshot(&runtime, &guard)
    };

    emit_snapshot(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn set_local_block<R: Runtime>(
    app: AppHandle<R>,
    blocked: bool,
    reason: Option<String>,
    runtime: State<'_, HubRuntimeState>,
) -> PluginResult<HubSnapshot> {
    let snapshot = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        guard.allowed = !blocked;
        guard.block_reason = if blocked { reason } else { None };
        guard.block_code = if blocked { Some("LOCAL_BLOCK".into()) } else { None };
        runtime.storage.save_state(&guard)?;
        build_snapshot(&runtime, &guard)
    };
    emit_snapshot(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn clear_cache<R: Runtime>(
    app: AppHandle<R>,
    runtime: State<'_, HubRuntimeState>,
) -> PluginResult<HubSnapshot> {
    let snapshot = {
        let mut guard = runtime.state.lock().map_err(|_| PluginError::LockPoisoned)?;
        let ws_id = guard.workstation_id.clone();
        runtime.storage.clear_state()?;
        *guard = PersistedHubState {
            workstation_id: ws_id,
            ..Default::default()
        };
        runtime.storage.save_state(&guard)?;
        build_snapshot(&runtime, &guard)
    };
    emit_snapshot(&app, &snapshot);
    Ok(snapshot)
}

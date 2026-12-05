# `tauri-plugin-hub` Architecture & Centralization Guide

## Why This Plugin Exists

All desktop applications in this organization (such as `fxjournal`, `desklog`, `hammer-pro-journal`, and `ecn-trainer`) share the same operational requirements:

1. **Centralized Device Tracking:** Every installation generates a persistent `workstation_id` stored atomically in `app_data_dir` (namespaced per `app_id`).
2. **Remote Kill-Switch & Blocking:** Administrators can block a specific workstation (`public_workstations.is_blocked = true`) or disable an entire app (`public_apps.is_active = false`) from a single centralized Neon PostgreSQL project (`tauri-apps-hub`).
3. **Optional Licensing & Entitlements:** Apps that require paid/key-gated access can enable `licensing_enabled = true`; apps that only need usage tracking and emergency remote blocking can leave `licensing_enabled = false`.
4. **Unified Update Management:** A single state machine (`HubUpdaterManager`) handles both silent background updates on close and manual Settings UI update checks.
5. **Zero UI Lock-In:** Both Rust and `@tauri-plugin/hub` are completely headless—each app renders its own theme, blocked screen, and settings UI.

Instead of duplicating device-ID generation, heartbeat retries, offline grace policies, and clock-rollback detection in every Tauri app, every app imports `tauri-plugin-hub`.

---

## Centralized Neon Hub (`tauri-apps-hub`)

When using `HubTransport::NeonSql`, the plugin calls Neon's SQL-over-HTTP endpoint directly from Rust (`reqwest`) with no intermediate backend server:

```sql
SELECT record_heartbeat($1, $2, $3, $4, $5) AS result
```

Parameters:
1. `p_app_id` (`varchar`) — e.g. `"ecn-trainer"`, `"desklog"`, `"fxjournal"`, `"hammer-pro-journal"`
2. `p_license_key` (`varchar`) — active license key or `""`
3. `p_workstation_id` (`varchar`) — persistent device UUID
4. `p_app_version` (`varchar`) — semver from `Cargo.toml` / `tauri.conf.json`
5. `p_os_info` (`varchar`) — compact OS/arch string

Expected JSON return shape (`HeartbeatResponse`):
```json
{
  "allowed": true,
  "latest_version": "2.0.0",
  "launch_count": 1
}
```

### Important Rules for Multi-App Compatibility
- **Do not break `record_heartbeat`:** Multiple production apps depend on the exact 5-parameter signature and JSON return fields (`allowed`, `latest_version`, `launch_count`, and optional `block_reason`, `block_code`, `min_supported_version`, `license`, `announcement`).
- **Pin Git tags in production apps:** When referencing `tauri-plugin-hub` in `Cargo.toml`, pin a release tag (e.g., `tag = "v0.1.0"`) so unrelated changes do not unexpectedly alter other apps on rebuild.
- **Public repo safety:** Never commit live Neon connection strings into public application repositories. Use compile-time `option_env!` + CI/CD secrets (`GITHUB_TOKEN` / GitHub Actions secrets) or `HubTransport::Rest`.

---

## Adding `tauri-plugin-hub` to a New Tauri v2 App

1. **Register the app** in Neon `public_apps` (`app_id`, `app_name`, `latest_version`, `is_active = true`).
2. **Rust (`src-tauri/Cargo.toml`):** Add `tauri-plugin-hub = { git = "https://github.com/Web-Traveller/tauri-plugin-hub.git" }`.
3. **Rust (`src-tauri/src/lib.rs`):** Build `HubConfig::new(app_id, app_name)` with `HubTransport::NeonSql` (or `Rest`) and `.plugin(tauri_plugin_hub::init(hub_config))`.
4. **Capabilities (`src-tauri/capabilities/default.json`):** Add `"hub:default"`.
5. **Frontend (`package.json` & `App.tsx`):** Install `@tauri-apps/api` and `@tauri-plugin/hub`, wrap the root with `<HubProvider>`, and render a blocked screen when `allowed === false`.

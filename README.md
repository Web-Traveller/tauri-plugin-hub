# `tauri-plugin-hub`

A modular, headless **Tauri v2 Plugin + TypeScript/React SDK** for all your desktop apps.
Write your app's UI, theme, and business logic once per app—import `tauri-plugin-hub` for:

- **Device Identity**: Persistent `workstation_id` stored atomically in `app_data_dir` (namespaced per `app_id`).
- **Hub Connection & Heartbeat**: Native Rust `reqwest` client with exponential backoff retries, zero-latency boot from local cache, and transport adapters (`Rest` or `NeonSql`).
- **Device Blocking & Kill-Switch**: Remote `allowed` / `block_reason` / `block_code` + monotonic clock-rollback detection & offline grace period.
- **Licensing & Entitlements**: Optional `activate_license` / `deactivate_license`, feature flags (`hasFeature("sync")`), and expiry tracking.
- **Unified Update Manager**: Single state machine combining background silent-download-on-close (with a 5s safety timeout so closing never hangs) and manual Settings UI progress/install.
- **Headless React SDK**: `HubProvider`, `useHub()`, `useUpdater()`, `useLicense()` with zero CSS or UI components.

---

## Integration Guide (For Any Tauri v2 App)

### 1. Add the Rust Plugin (`src-tauri/Cargo.toml`)

Using a local copy or Git repo:
```toml
[dependencies]
tauri-plugin-hub = { git = "https://github.com/YOUR_ORG/tauri-plugin-hub.git", tag = "v0.1.0" }
# Or local path:
# tauri-plugin-hub = { path = "../../tauri-plugin-hub" }
```

### 2. Register & Configure in `src-tauri/src/lib.rs`

```rust
use tauri_plugin_hub::config::{HubConfig, HubTransport, OfflinePolicy};

pub fn run() {
    let hub_config = HubConfig::new("my-app", "My App")
        .with_licensing(true)
        .with_offline_policy(OfflinePolicy {
            grace_period_days: Some(14),
            clock_rollback_tolerance_secs: 300,
        })
        .with_transport(HubTransport::Rest {
            base_url: "https://hub.example.com/v1".into(),
            api_key: None,
            extra_headers: Default::default(),
        });

    tauri::Builder::default()
        .plugin(tauri_plugin_hub::init(hub_config))
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

### 3. Grant Tauri v2 Capabilities (`src-tauri/capabilities/default.json`)

```json
{
  "permissions": [
    "core:default",
    "hub:default"
  ]
}
```

### 4. Install & Wire the Frontend SDK

In your app's `package.json`:
```json
{
  "dependencies": {
    "@tauri-plugin/hub": "file:../tauri-plugin-hub/guest-js"
  }
}
```

Wrap your root `App.tsx` with `<HubProvider>` and render **your own** UI on top:

```tsx
import { HubProvider, useHub, useUpdater, useLicense } from '@tauri-plugin/hub/react';

function AppShell() {
  const { allowed, block_reason, updateRequired, workstation_id, announcement } = useHub();
  const { status, downloadProgress, checkForUpdates, installUpdate } = useUpdater();
  const { isActive, hasFeature, activate } = useLicense();

  if (!allowed) {
    return <YourCustomBlockedScreen reason={block_reason} deviceId={workstation_id} />;
  }

  if (updateRequired) {
    return <YourCustomForceUpdateScreen onInstall={installUpdate} />;
  }

  return <YourAppMainUI />;
}

export function App() {
  return (
    <HubProvider
      config={{
        appId: 'my-app',
        appName: 'My App',
        appVersion: '1.0.0',
        licensingEnabled: true,
        onEvent: (ev) => console.log('[HUB]', ev),
      }}
    >
      <AppShell />
    </HubProvider>
  );
}
```

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { HubClientOptions, HubEvent, HubSnapshot } from './types.js';

const PLUGIN_PREFIX = 'plugin:hub|';
const EVENT_STATE_CHANGED = 'hub://state-changed';

export function isTauriEnv(): boolean {
  return (
    typeof window !== 'undefined' &&
    Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__)
  );
}

/**
 * Compares two semver-like strings (`"1.2.3"` vs `"1.10.0"`).
 * Returns `-1` if `a < b`, `0` if equal, `1` if `a > b`.
 */
export function compareVersions(a: string, b: string): number {
  const pa = a.replace(/^v/i, '').split('.').map((n) => parseInt(n, 10) || 0);
  const pb = b.replace(/^v/i, '').split('.').map((n) => parseInt(n, 10) || 0);
  const len = Math.max(pa.length, pb.length);
  for (let i = 0; i < len; i++) {
    const va = pa[i] ?? 0;
    const vb = pb[i] ?? 0;
    if (va < vb) return -1;
    if (va > vb) return 1;
  }
  return 0;
}

function getBrowserOsInfo(): string {
  try {
    if (typeof navigator === 'undefined') return 'Desktop';
    const platform = navigator.platform || 'Desktop';
    const ua = navigator.userAgent || '';
    return `${platform} (${ua})`.replace(/\s+/g, ' ').trim().slice(0, 80);
  } catch {
    return 'Desktop';
  }
}

export class HubClient {
  private readonly options: HubClientOptions;
  private snapshot: HubSnapshot;
  private readonly listeners = new Set<(snapshot: HubSnapshot) => void>();
  private unlistenTauri: UnlistenFn | null = null;
  private initialTimer: ReturnType<typeof setTimeout> | null = null;
  private intervalTimer: ReturnType<typeof setInterval> | null = null;
  private started = false;

  constructor(options: HubClientOptions = {}) {
    this.options = options;
    this.snapshot = {
      app_id: options.appId ?? 'app',
      app_name: options.appName ?? 'Tauri App',
      app_version: options.appVersion ?? '0.1.0',
      channel: 'stable',
      workstation_id: 'ws-browser-dev',
      allowed: true,
      block_reason: null,
      block_code: null,
      latest_version: options.appVersion ?? '0.1.0',
      min_supported_version: null,
      launch_count: 1,
      clock_tampered: false,
      licensing_enabled: options.licensingEnabled ?? false,
      license_expired: false,
      license: null,
      announcement: null,
      remote_config: {},
      last_sync_utc: null,
      ...options.browserMock,
    };
  }

  getSnapshot(): HubSnapshot {
    return this.snapshot;
  }

  subscribe(listener: (snapshot: HubSnapshot) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private updateSnapshot(next: HubSnapshot): void {
    const wasAllowed = this.snapshot.allowed;
    this.snapshot = next;
    for (const listener of this.listeners) {
      listener(next);
    }
    if (wasAllowed && !next.allowed) {
      this.emitEvent({
        type: 'device_blocked',
        message: next.block_reason ?? 'Device access blocked',
        data: { block_code: next.block_code },
      });
    }
  }

  private emitEvent(event: HubEvent): void {
    try {
      this.options.onEvent?.(event);
    } catch {
      // Never let user telemetry callbacks break core hub flow
    }
  }

  /**
   * Starts the hub lifecycle:
   * 1. Reads cached native state instantly (`bootstrap`).
   * 2. Subscribes to Rust `hub://state-changed` events.
   * 3. Schedules deferred initial heartbeat + periodic check-ins.
   * Idempotent across React StrictMode double-mounts.
   */
  async start(): Promise<HubSnapshot> {
    if (this.started) {
      return this.snapshot;
    }
    this.started = true;

    const snap = await this.bootstrap();

    if (isTauriEnv() && !this.unlistenTauri) {
      try {
        this.unlistenTauri = await listen<HubSnapshot>(EVENT_STATE_CHANGED, (event) => {
          if (event.payload) {
            this.updateSnapshot(event.payload);
          }
        });
      } catch (err) {
        this.emitEvent({
          type: 'error',
          message: `Failed to subscribe to ${EVENT_STATE_CHANGED}: ${String(err)}`,
        });
      }
    }

    const initialDelay = this.options.initialCheckDelayMs ?? 1500;
    const intervalMs = this.options.heartbeatIntervalMs ?? 12 * 60 * 60 * 1000;

    this.initialTimer = setTimeout(() => {
      void this.sendHeartbeat();
    }, initialDelay);

    if (intervalMs > 0) {
      this.intervalTimer = setInterval(() => {
        void this.sendHeartbeat();
      }, intervalMs);
    }

    return snap;
  }

  stop(): void {
    this.started = false;
    if (this.initialTimer) {
      clearTimeout(this.initialTimer);
      this.initialTimer = null;
    }
    if (this.intervalTimer) {
      clearInterval(this.intervalTimer);
      this.intervalTimer = null;
    }
    if (this.unlistenTauri) {
      this.unlistenTauri();
      this.unlistenTauri = null;
    }
  }

  async bootstrap(): Promise<HubSnapshot> {
    if (!isTauriEnv()) {
      this.emitEvent({ type: 'bootstrapped', message: 'Browser dev mode bootstrap' });
      return this.snapshot;
    }
    const snap = await invoke<HubSnapshot>(`${PLUGIN_PREFIX}bootstrap`);
    this.updateSnapshot(snap);
    this.emitEvent({ type: 'bootstrapped', message: 'Native hub bootstrapped' });
    return snap;
  }

  async sendHeartbeat(extraMetadata?: Record<string, unknown>): Promise<HubSnapshot> {
    if (!isTauriEnv()) {
      const next: HubSnapshot = {
        ...this.snapshot,
        last_sync_utc: new Date().toISOString(),
      };
      this.updateSnapshot(next);
      return next;
    }

    try {
      const snap = await invoke<HubSnapshot>(`${PLUGIN_PREFIX}send_heartbeat`, {
        options: {
          os_info: getBrowserOsInfo(),
          metadata: { ...this.options.metadata, ...extraMetadata },
        },
      });
      this.updateSnapshot(snap);
      this.emitEvent({
        type: 'heartbeat_synced',
        message: 'Hub heartbeat completed',
        data: { allowed: snap.allowed, latest_version: snap.latest_version },
      });
      return snap;
    } catch (err) {
      this.emitEvent({
        type: 'error',
        message: `Heartbeat failed: ${String(err)}`,
      });
      return this.snapshot;
    }
  }

  async activateLicense(licenseKey: string): Promise<HubSnapshot> {
    if (!isTauriEnv()) {
      const next: HubSnapshot = {
        ...this.snapshot,
        license: {
          key: licenseKey,
          status: 'active',
          plan: 'pro',
          features: ['*'],
        },
      };
      this.updateSnapshot(next);
      this.emitEvent({ type: 'license_updated', message: 'License activated (browser mock)' });
      return next;
    }

    const snap = await invoke<HubSnapshot>(`${PLUGIN_PREFIX}activate_license`, {
      licenseKey,
      osInfo: getBrowserOsInfo(),
    });
    this.updateSnapshot(snap);
    this.emitEvent({ type: 'license_updated', message: 'License activated' });
    return snap;
  }

  async deactivateLicense(forceLocal = false): Promise<HubSnapshot> {
    if (!isTauriEnv()) {
      const next: HubSnapshot = { ...this.snapshot, license: null };
      this.updateSnapshot(next);
      this.emitEvent({ type: 'license_updated', message: 'License deactivated (browser mock)' });
      return next;
    }

    const snap = await invoke<HubSnapshot>(`${PLUGIN_PREFIX}deactivate_license`, {
      osInfo: getBrowserOsInfo(),
      forceLocal,
    });
    this.updateSnapshot(snap);
    this.emitEvent({ type: 'license_updated', message: 'License deactivated' });
    return snap;
  }

  hasFeature(feature: string): boolean {
    const lic = this.snapshot.license;
    if (!lic || (lic.status !== 'active' && lic.status !== 'trial')) {
      return false;
    }
    return lic.features.includes('*') || lic.features.includes(feature);
  }

  async setLocalBlock(blocked: boolean, reason?: string): Promise<HubSnapshot> {
    if (!isTauriEnv()) {
      const next: HubSnapshot = {
        ...this.snapshot,
        allowed: !blocked,
        block_reason: blocked ? (reason ?? 'Locally blocked') : null,
        block_code: blocked ? 'LOCAL_BLOCK' : null,
      };
      this.updateSnapshot(next);
      return next;
    }
    const snap = await invoke<HubSnapshot>(`${PLUGIN_PREFIX}set_local_block`, {
      blocked,
      reason: reason ?? null,
    });
    this.updateSnapshot(snap);
    return snap;
  }

  async clearCache(): Promise<HubSnapshot> {
    if (!isTauriEnv()) {
      return this.snapshot;
    }
    const snap = await invoke<HubSnapshot>(`${PLUGIN_PREFIX}clear_cache`);
    this.updateSnapshot(snap);
    return snap;
  }
}

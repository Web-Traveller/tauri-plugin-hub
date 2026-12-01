export type LicenseStatus = 'none' | 'trial' | 'active' | 'expired' | 'revoked';

export interface LicenseInfo {
  key: string;
  status: LicenseStatus;
  plan?: string | null;
  features: string[];
  expires_at?: string | null;
  max_devices?: number | null;
  holder_name?: string | null;
}

export interface Announcement {
  id: string;
  title: string;
  body: string;
  severity: 'info' | 'warning' | 'critical' | string;
  dismissible: boolean;
  action_url?: string | null;
}

export interface HubSnapshot {
  app_id: string;
  app_name: string;
  app_version: string;
  channel?: string;
  workstation_id: string;
  allowed: boolean;
  block_reason: string | null;
  block_code: string | null;
  latest_version: string | null;
  min_supported_version: string | null;
  launch_count: number;
  clock_tampered: boolean;
  licensing_enabled: boolean;
  license_expired?: boolean;
  license: LicenseInfo | null;
  announcement: Announcement | null;
  remote_config: Record<string, unknown>;
  last_sync_utc: string | null;
}

export interface HubEvent {
  type:
    | 'bootstrapped'
    | 'heartbeat_synced'
    | 'device_blocked'
    | 'license_updated'
    | 'update_available'
    | 'update_downloaded'
    | 'update_installing'
    | 'error';
  message: string;
  data?: Record<string, unknown>;
}

export interface HubClientOptions {
  /** Used in browser (non-Tauri) dev mode to build a realistic mock snapshot. */
  appId?: string;
  appName?: string;
  appVersion?: string;
  licensingEnabled?: boolean;
  /** Delay before initial background heartbeat after bootstrap (default: 1500ms). */
  initialCheckDelayMs?: number;
  /** Periodic heartbeat interval (default: 12 hours). */
  heartbeatIntervalMs?: number;
  /** Optional metadata sent with every heartbeat. */
  metadata?: Record<string, unknown>;
  /** Optional lifecycle hook (e.g., forward to Sentry or your own logger). */
  onEvent?: (event: HubEvent) => void;
  /** Optional mock overrides when running in browser dev mode (`npm run dev`). */
  browserMock?: Partial<HubSnapshot>;
}

export type UpdaterStatus =
  | 'idle'
  | 'checking'
  | 'available'
  | 'downloading'
  | 'ready_to_install'
  | 'installing'
  | 'up_to_date'
  | 'error';

export interface UpdaterState {
  status: UpdaterStatus;
  isChecking: boolean;
  isDownloading: boolean;
  downloadProgress: number;
  availableVersion: string | null;
  releaseNotes: string | null;
  error: string | null;
  statusMessage: string;
  /** True when the silent updater already downloaded an update and armed the close hook. */
  readyOnClose: boolean;
}

export interface UpdaterOptions {
  appVersion: string;
  /** Enable background silent check + download + install-on-close (default: true). */
  silentOnClose?: boolean;
  /** Delay before first silent check (default: 3500ms). */
  initialDelayMs?: number;
  /** Periodic background check interval (default: 30 minutes). */
  periodicIntervalMs?: number;
  /** Safety timeout around silent installer on close so window always destroys (default: 5000ms). */
  closeInstallTimeoutMs?: number;
  /** Whether licensing is enabled; 30-day update grace lock only applies when true (default: false). */
  licensingEnabled?: boolean;
  /** Grace period in days before mandatory update lock when licensingEnabled is true (default: 30). */
  gracePeriodDays?: number;
  /** Optional lifecycle hook. */
  onEvent?: (event: HubEvent) => void;
}

export interface VersionGateResult {
  isOutdated: boolean;
  forceUpdate: boolean;
  reason?: 'min_version_breached' | 'grace_period_expired' | 'update_available';
  daysRemaining?: number | null;
  currentVersion: string;
  latestVersion: string;
  message?: string;
}

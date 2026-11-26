import { check, type Update, type DownloadEvent } from '@tauri-apps/plugin-updater';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isTauriEnv } from './client.js';
import type { HubEvent, UpdaterOptions, UpdaterState } from './types.js';

export interface UpdaterAdapter {
  isTauri: () => boolean;
  checkForUpdate: () => Promise<Update | null>;
  onCloseRequested: (
    handler: (event: { preventDefault: () => void }) => Promise<void> | void,
  ) => Promise<() => void>;
  destroyWindow: () => Promise<void>;
}

const defaultAdapter: UpdaterAdapter = {
  isTauri: isTauriEnv,
  checkForUpdate: () => check(),
  onCloseRequested: async (handler) => {
    const win = getCurrentWindow();
    return win.onCloseRequested(handler);
  },
  destroyWindow: async () => {
    const win = getCurrentWindow();
    await win.destroy();
  },
};

/**
 * Unified update manager combining:
 * 1. Silent background check + download + install-on-close (with 5s safety timeout)
 * 2. Manual UI check + download progress + immediate install & restart
 *
 * Both flows share one state machine so manual UI always reflects already-downloaded updates.
 */
export class HubUpdaterManager {
  private readonly options: Required<
    Pick<UpdaterOptions, 'appVersion' | 'silentOnClose' | 'initialDelayMs' | 'periodicIntervalMs' | 'closeInstallTimeoutMs'>
  > & { onEvent?: (event: HubEvent) => void };
  private readonly adapter: UpdaterAdapter;

  private state: UpdaterState;
  private readonly listeners = new Set<(state: UpdaterState) => void>();
  private availableUpdate: Update | null = null;
  private downloadedUpdate: Update | null = null;
  private isHookAttached = false;
  private initialTimer: ReturnType<typeof setTimeout> | null = null;
  private periodicTimer: ReturnType<typeof setInterval> | null = null;
  private unlistenClose: (() => void) | null = null;

  constructor(options: UpdaterOptions, adapter: UpdaterAdapter = defaultAdapter) {
    this.options = {
      appVersion: options.appVersion,
      silentOnClose: options.silentOnClose ?? true,
      initialDelayMs: options.initialDelayMs ?? 3500,
      periodicIntervalMs: options.periodicIntervalMs ?? 30 * 60 * 1000,
      closeInstallTimeoutMs: options.closeInstallTimeoutMs ?? 5000,
      onEvent: options.onEvent,
    };
    this.adapter = adapter;

    this.state = {
      status: 'idle',
      isChecking: false,
      isDownloading: false,
      downloadProgress: 0,
      availableVersion: null,
      releaseNotes: null,
      error: null,
      statusMessage: '',
      readyOnClose: false,
    };
  }

  getState(): UpdaterState {
    return this.state;
  }

  subscribe(listener: (state: UpdaterState) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private setState(patch: Partial<UpdaterState>): void {
    this.state = { ...this.state, ...patch };
    for (const listener of this.listeners) {
      listener(this.state);
    }
  }

  private emitEvent(event: HubEvent): void {
    try {
      this.options.onEvent?.(event);
    } catch {
      // Ignore callback errors
    }
  }

  /**
   * Starts background silent update polling (if `silentOnClose` is true).
   * Safe to call multiple times (e.g. React StrictMode).
   */
  startBackground(): void {
    if (!this.options.silentOnClose || !this.adapter.isTauri()) {
      return;
    }
    if (this.initialTimer || this.periodicTimer) {
      return;
    }

    this.initialTimer = setTimeout(() => {
      void this.runSilentCheckAndDownload();
    }, this.options.initialDelayMs);

    if (this.options.periodicIntervalMs > 0) {
      this.periodicTimer = setInterval(() => {
        void this.runSilentCheckAndDownload();
      }, this.options.periodicIntervalMs);
    }
  }

  stopBackground(): void {
    if (this.initialTimer) {
      clearTimeout(this.initialTimer);
      this.initialTimer = null;
    }
    if (this.periodicTimer) {
      clearInterval(this.periodicTimer);
      this.periodicTimer = null;
    }
    if (this.unlistenClose) {
      this.unlistenClose();
      this.unlistenClose = null;
    }
  }

  async runSilentCheckAndDownload(): Promise<void> {
    if (!this.adapter.isTauri() || this.isHookAttached || this.state.isDownloading) {
      return;
    }

    try {
      const update = await this.adapter.checkForUpdate();
      if (!update) return;

      this.availableUpdate = update;
      this.setState({
        status: 'downloading',
        isDownloading: true,
        availableVersion: update.version,
        releaseNotes: update.body ?? null,
        statusMessage: `Downloading v${update.version} in background...`,
      });

      await update.download();
      this.downloadedUpdate = update;

      await this.armCloseHook();

      this.setState({
        status: 'ready_to_install',
        isDownloading: false,
        downloadProgress: 100,
        readyOnClose: true,
        statusMessage: `Version ${update.version} downloaded and ready to install.`,
      });

      this.emitEvent({
        type: 'update_downloaded',
        message: `Update v${update.version} downloaded silently`,
        data: { version: update.version },
      });
    } catch (err) {
      this.setState({ isDownloading: false });
      // Silent updater must never interrupt the user offline
      this.emitEvent({
        type: 'error',
        message: `Silent update check failed: ${String(err)}`,
      });
    }
  }

  private async armCloseHook(): Promise<void> {
    if (this.isHookAttached || !this.downloadedUpdate) return;
    this.isHookAttached = true;

    try {
      this.unlistenClose = await this.adapter.onCloseRequested(async (event) => {
        event.preventDefault();
        try {
          this.emitEvent({
            type: 'update_installing',
            message: `Installing v${this.downloadedUpdate?.version ?? 'unknown'} on close`,
          });

          const installPromise = this.downloadedUpdate!.install({
            restartAfterInstall: false,
          } as Parameters<Update['install']>[0]);
          const safetyTimeout = new Promise<void>((resolve) =>
            setTimeout(resolve, this.options.closeInstallTimeoutMs),
          );
          await Promise.race([installPromise, safetyTimeout]);
        } catch (err) {
          this.emitEvent({
            type: 'error',
            message: `Silent install error: ${String(err)}`,
          });
        } finally {
          await this.adapter.destroyWindow();
        }
      });
    } catch (err) {
      this.isHookAttached = false;
      throw err;
    }
  }

  /**
   * Manual check triggered by user action in Settings UI.
   */
  async checkForUpdates(manual = true): Promise<boolean> {
    if (!this.adapter.isTauri()) {
      if (manual) {
        this.setState({
          status: 'idle',
          statusMessage: 'Updates are only available in the installed desktop app.',
        });
      }
      return false;
    }

    if (this.downloadedUpdate) {
      this.setState({
        status: 'ready_to_install',
        availableVersion: this.downloadedUpdate.version,
        readyOnClose: true,
        downloadProgress: 100,
        statusMessage: `Version ${this.downloadedUpdate.version} is downloaded and ready to install.`,
      });
      return true;
    }

    this.setState({
      status: 'checking',
      isChecking: true,
      error: null,
      statusMessage: 'Checking for updates...',
    });

    try {
      const update = await this.adapter.checkForUpdate();
      if (update) {
        this.availableUpdate = update;
        this.setState({
          status: 'available',
          isChecking: false,
          availableVersion: update.version,
          releaseNotes: update.body ?? null,
          statusMessage: `Version ${update.version} is available!`,
        });
        this.emitEvent({
          type: 'update_available',
          message: `Version ${update.version} available`,
          data: { version: update.version },
        });
        return true;
      }

      this.availableUpdate = null;
      this.setState({
        status: 'up_to_date',
        isChecking: false,
        availableVersion: null,
        statusMessage: `You are on the latest version (v${this.options.appVersion}).`,
      });
      return false;
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      this.setState({
        status: 'error',
        isChecking: false,
        error: msg,
        statusMessage: manual ? `Unable to reach update server: ${msg}` : '',
      });
      return false;
    }
  }

  /**
   * Downloads (if needed) and immediately installs the available update.
   */
  async installUpdate(): Promise<void> {
    const target = this.downloadedUpdate ?? this.availableUpdate;
    if (!target) return;

    this.setState({
      status: this.downloadedUpdate ? 'installing' : 'downloading',
      isDownloading: !this.downloadedUpdate,
      downloadProgress: this.downloadedUpdate ? 100 : 0,
      error: null,
      statusMessage: this.downloadedUpdate ? 'Installing update...' : 'Downloading update...',
    });

    try {
      if (!this.downloadedUpdate) {
        let totalBytes = 0;
        let downloadedBytes = 0;

        await target.download((event: DownloadEvent) => {
          if (event.event === 'Started') {
            totalBytes = event.data.contentLength ?? 0;
          } else if (event.event === 'Progress') {
            downloadedBytes += event.data.chunkLength;
            if (totalBytes > 0) {
              const percent = Math.min(100, Math.round((downloadedBytes / totalBytes) * 100));
              this.setState({
                downloadProgress: percent,
                statusMessage: `Downloading update: ${percent}%`,
              });
            }
          } else if (event.event === 'Finished') {
            this.setState({
              status: 'installing',
              isDownloading: false,
              downloadProgress: 100,
              statusMessage: 'Installing update...',
            });
          }
        });
        this.downloadedUpdate = target;
      }

      this.emitEvent({
        type: 'update_installing',
        message: `Installing v${target.version}`,
        data: { version: target.version },
      });

      await target.install();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      this.setState({
        status: 'error',
        isDownloading: false,
        error: msg,
        statusMessage: `Update failed: ${msg}`,
      });
    }
  }
}

export function createUpdaterManager(
  options: UpdaterOptions,
  adapter?: UpdaterAdapter,
): HubUpdaterManager {
  return new HubUpdaterManager(options, adapter);
}

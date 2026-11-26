import { describe, it, expect, vi } from 'vitest';
import { createUpdaterManager, type UpdaterAdapter } from '../updater.js';

function createMockUpdate(version: string) {
  return {
    version,
    body: `Release notes for ${version}`,
    download: vi.fn(async (onEvent?: (ev: any) => void) => {
      onEvent?.({ event: 'Started', data: { contentLength: 100 } });
      onEvent?.({ event: 'Progress', data: { chunkLength: 50 } });
      onEvent?.({ event: 'Progress', data: { chunkLength: 50 } });
      onEvent?.({ event: 'Finished', data: {} });
    }),
    install: vi.fn(async () => {}),
  } as any;
}

describe('HubUpdaterManager', () => {
  it('downloads silently and arms close hook with guaranteed destroy', async () => {
    let closeHandler: ((ev: { preventDefault: () => void }) => Promise<void> | void) | null = null;
    const mockUpdate = createMockUpdate('1.5.0');
    const destroyWindow = vi.fn(async () => {});

    const adapter: UpdaterAdapter = {
      isTauri: () => true,
      checkForUpdate: vi.fn(async () => mockUpdate),
      onCloseRequested: vi.fn(async (handler) => {
        closeHandler = handler;
        return () => {};
      }),
      destroyWindow,
    };

    const manager = createUpdaterManager({ appVersion: '1.0.0' }, adapter);
    await manager.runSilentCheckAndDownload();

    expect(manager.getState().status).toBe('ready_to_install');
    expect(manager.getState().readyOnClose).toBe(true);
    expect(mockUpdate.download).toHaveBeenCalledTimes(1);
    expect(closeHandler).not.toBeNull();

    // Calling manual check after silent download should reflect ready_to_install without re-checking
    const found = await manager.checkForUpdates(true);
    expect(found).toBe(true);
    expect(adapter.checkForUpdate).toHaveBeenCalledTimes(1);

    // Simulate window close
    const preventDefault = vi.fn();
    await closeHandler!({ preventDefault });
    expect(preventDefault).toHaveBeenCalledTimes(1);
    expect(mockUpdate.install).toHaveBeenCalledTimes(1);
    expect(destroyWindow).toHaveBeenCalledTimes(1);
  });

  it('destroys window even if installer hangs past closeInstallTimeoutMs', async () => {
    let closeHandler: ((ev: { preventDefault: () => void }) => Promise<void> | void) | null = null;
    const hangingUpdate = createMockUpdate('1.5.0');
    hangingUpdate.install = vi.fn(() => new Promise<void>(() => {})); // never resolves
    const destroyWindow = vi.fn(async () => {});

    const adapter: UpdaterAdapter = {
      isTauri: () => true,
      checkForUpdate: vi.fn(async () => hangingUpdate),
      onCloseRequested: vi.fn(async (handler) => {
        closeHandler = handler;
        return () => {};
      }),
      destroyWindow,
    };

    const manager = createUpdaterManager(
      { appVersion: '1.0.0', closeInstallTimeoutMs: 30 },
      adapter,
    );
    await manager.runSilentCheckAndDownload();
    await closeHandler!({ preventDefault: vi.fn() });

    expect(destroyWindow).toHaveBeenCalledTimes(1);
  });

  it('handles manual check and install with progress', async () => {
    const mockUpdate = createMockUpdate('2.0.0');
    const adapter: UpdaterAdapter = {
      isTauri: () => true,
      checkForUpdate: vi.fn(async () => mockUpdate),
      onCloseRequested: vi.fn(async () => () => {}),
      destroyWindow: vi.fn(async () => {}),
    };

    const manager = createUpdaterManager(
      { appVersion: '1.0.0', silentOnClose: false },
      adapter,
    );

    const hasUpdate = await manager.checkForUpdates(true);
    expect(hasUpdate).toBe(true);
    expect(manager.getState().status).toBe('available');
    expect(manager.getState().availableVersion).toBe('2.0.0');

    await manager.installUpdate();
    expect(mockUpdate.download).toHaveBeenCalledTimes(1);
    expect(mockUpdate.install).toHaveBeenCalledTimes(1);
    expect(manager.getState().downloadProgress).toBe(100);
  });
});

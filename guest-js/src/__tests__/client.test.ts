import { describe, it, expect, vi } from 'vitest';
import { HubClient, compareVersions } from '../client.js';

describe('compareVersions', () => {
  it('compares semver strings accurately', () => {
    expect(compareVersions('1.0.0', '1.0.1')).toBe(-1);
    expect(compareVersions('1.2.0', '1.10.0')).toBe(-1);
    expect(compareVersions('v2.0.0', '2.0.0')).toBe(0);
    expect(compareVersions('2.1.0', '2.0.9')).toBe(1);
  });
});

describe('HubClient (browser dev mode)', () => {
  it('bootstraps with provided config and mock overrides', async () => {
    const events: string[] = [];
    const client = new HubClient({
      appId: 'invoicepro',
      appName: 'InvoicePro',
      appVersion: '1.0.0',
      licensingEnabled: true,
      onEvent: (e) => events.push(e.type),
    });

    const snap = await client.bootstrap();
    expect(snap.app_id).toBe('invoicepro');
    expect(snap.app_name).toBe('InvoicePro');
    expect(snap.allowed).toBe(true);
    expect(snap.licensing_enabled).toBe(true);
    expect(events).toContain('bootstrapped');
  });

  it('supports local block toggling and license activation in browser mock', async () => {
    const events: string[] = [];
    const client = new HubClient({
      appId: 'testapp',
      licensingEnabled: true,
      onEvent: (e) => events.push(e.type),
    });

    const listener = vi.fn();
    client.subscribe(listener);

    await client.setLocalBlock(true, 'Suspended');
    expect(client.getSnapshot().allowed).toBe(false);
    expect(client.getSnapshot().block_reason).toBe('Suspended');
    expect(events).toContain('device_blocked');

    await client.activateLicense('PRO-1234');
    expect(client.getSnapshot().license?.key).toBe('PRO-1234');
    expect(client.getSnapshot().license?.status).toBe('active');
    expect(events).toContain('license_updated');
    expect(listener).toHaveBeenCalledTimes(2);
  });
});

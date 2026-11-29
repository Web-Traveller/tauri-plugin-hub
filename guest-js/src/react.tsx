import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { HubClient, compareVersions } from './client.js';
import { HubUpdaterManager } from './updater.js';
import type {
  HubClientOptions,
  HubSnapshot,
  LicenseInfo,
  UpdaterOptions,
  UpdaterState,
} from './types.js';

interface HubContextValue {
  client: HubClient;
  snapshot: HubSnapshot;
  updater: HubUpdaterManager;
  updaterState: UpdaterState;
  isBootstrapped: boolean;
  updateRequired: boolean;
  recheck: () => Promise<HubSnapshot>;
}

const HubContext = createContext<HubContextValue | null>(null);

export interface HubProviderProps {
  config: HubClientOptions;
  updaterConfig?: Partial<UpdaterOptions>;
  children: React.ReactNode;
}

/**
 * Headless provider that wires `HubClient` and `HubUpdaterManager` into React.
 * Renders zero UI — each app supplies its own theme, blocked screen, and updater UI.
 */
export const HubProvider: React.FC<HubProviderProps> = ({
  config,
  updaterConfig,
  children,
}) => {
  const onEventRef = React.useRef(config.onEvent);
  const updaterOnEventRef = React.useRef(updaterConfig?.onEvent ?? config.onEvent);
  onEventRef.current = config.onEvent;
  updaterOnEventRef.current = updaterConfig?.onEvent ?? config.onEvent;

  const client = useMemo(
    () =>
      new HubClient({
        ...config,
        onEvent: (ev) => onEventRef.current?.(ev),
      }),
    [],
  );
  const updater = useMemo(
    () =>
      new HubUpdaterManager({
        appVersion: updaterConfig?.appVersion ?? config.appVersion ?? '0.1.0',
        silentOnClose: updaterConfig?.silentOnClose ?? true,
        initialDelayMs: updaterConfig?.initialDelayMs,
        periodicIntervalMs: updaterConfig?.periodicIntervalMs,
        closeInstallTimeoutMs: updaterConfig?.closeInstallTimeoutMs,
        onEvent: (ev) => updaterOnEventRef.current?.(ev),
      }),
    [],
  );

  const [snapshot, setSnapshot] = useState<HubSnapshot>(() => client.getSnapshot());
  const [updaterState, setUpdaterState] = useState<UpdaterState>(() => updater.getState());
  const [isBootstrapped, setIsBootstrapped] = useState(false);

  useEffect(() => {
    const unsubHub = client.subscribe(setSnapshot);
    const unsubUpdater = updater.subscribe(setUpdaterState);

    void client.start().finally(() => {
      setIsBootstrapped(true);
    });
    updater.startBackground();

    return () => {
      unsubHub();
      unsubUpdater();
      client.stop();
      updater.stopBackground();
    };
  }, [client, updater]);

  const recheck = useCallback(() => client.sendHeartbeat(), [client]);

  const updateRequired = useMemo(() => {
    if (!snapshot.min_supported_version) return false;
    return compareVersions(snapshot.app_version, snapshot.min_supported_version) < 0;
  }, [snapshot.app_version, snapshot.min_supported_version]);

  const value = useMemo<HubContextValue>(
    () => ({
      client,
      snapshot,
      updater,
      updaterState,
      isBootstrapped,
      updateRequired,
      recheck,
    }),
    [client, snapshot, updater, updaterState, isBootstrapped, updateRequired, recheck],
  );

  return <HubContext.Provider value={value}>{children}</HubContext.Provider>;
};

function useHubContext(): HubContextValue {
  const ctx = useContext(HubContext);
  if (!ctx) {
    throw new Error('useHub / useUpdater / useLicense must be used inside <HubProvider>.');
  }
  return ctx;
}

export function useHub() {
  const { snapshot, isBootstrapped, updateRequired, recheck, client } = useHubContext();
  return {
    ...snapshot,
    isBootstrapped,
    updateRequired,
    recheck,
    setLocalBlock: (blocked: boolean, reason?: string) => client.setLocalBlock(blocked, reason),
    clearCache: () => client.clearCache(),
  };
}

export function useUpdater() {
  const { updater, updaterState } = useHubContext();
  return {
    ...updaterState,
    checkForUpdates: (manual = true) => updater.checkForUpdates(manual),
    installUpdate: () => updater.installUpdate(),
  };
}

export function useLicense() {
  const { snapshot, client } = useHubContext();
  const license: LicenseInfo | null = snapshot.license;
  const hasFeature = useCallback(
    (feature: string) => {
      if (!license || (license.status !== 'active' && license.status !== 'trial')) {
        return false;
      }
      return license.features.includes('*') || license.features.includes(feature);
    },
    [license],
  );

  return {
    enabled: snapshot.licensing_enabled,
    license,
    isActive: license?.status === 'active' || license?.status === 'trial',
    hasFeature,
    activate: (key: string) => client.activateLicense(key),
    deactivate: () => client.deactivateLicense(),
  };
}

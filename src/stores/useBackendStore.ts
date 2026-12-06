import { create } from "zustand";
import {
  type BackendBridgeSnapshot,
  type BackendLogEntry,
  type HardwareMetricsSnapshot,
  type ServiceDescriptor,
  type SystemInfoPayload,
  type TelemetryPacket,
  buildSanitizedDiagnosticsReport,
  createDisconnectedSnapshot,
  invokeBackendFetchServices,
  invokeBackendFetchSystemInfo,
  invokeBackendLogs,
  invokeBackendRestart,
  invokeBackendStart,
  invokeBackendStatus,
  invokeBackendStop,
  isTauriRuntime,
  parseTelemetryPacket,
  subscribeBackendEvents,
} from "@/shared/backendBridge";

export interface TelemetrySamplePoint {
  ts: number;
  cpuPercent: number;
  ramPercent: number;
}

const MAX_HISTORY_POINTS = 30;
const STALE_AFTER_MS = 7000;

interface BackendTelemetryStoreState {
  snapshot: BackendBridgeSnapshot;
  telemetry: TelemetryPacket | null;
  history: TelemetrySamplePoint[];
  systemInfo: SystemInfoPayload | null;
  services: ServiceDescriptor[];
  logs: BackendLogEntry[];
  actionBusy: boolean;
  lastPacketReceivedAt: number | null;
  nowTick: number;
  metadataLoaded: boolean;

  appendTelemetryPacket: (packet: TelemetryPacket) => void;
  refreshMetadata: () => Promise<void>;
  refreshLogs: () => Promise<void>;
  startBackend: () => Promise<void>;
  stopBackend: () => Promise<void>;
  restartBackend: () => Promise<void>;
  buildReportJson: () => string;
  computeIsTelemetryStale: () => boolean;
  computeMetrics: () => HardwareMetricsSnapshot | null;
}

let subscriberCount = 0;
let activeUnsub: (() => void) | null = null;
let activeTimer: number | null = null;
let initGeneration = 0;

export const useBackendStore = create<BackendTelemetryStoreState>((set, get) => ({
  snapshot: createDisconnectedSnapshot(),
  telemetry: null,
  history: [],
  systemInfo: null,
  services: [],
  logs: [],
  actionBusy: false,
  lastPacketReceivedAt: null,
  nowTick: Date.now(),
  metadataLoaded: false,

  appendTelemetryPacket: (packet) => {
    const now = Date.now();
    set((state) => {
      const nextHistory = packet.metrics
        ? [
            ...state.history.slice(-(MAX_HISTORY_POINTS - 1)),
            {
              ts: now,
              cpuPercent: packet.metrics.cpu_percent,
              ramPercent: packet.metrics.ram_percent,
            },
          ]
        : state.history;

      return {
        telemetry: packet,
        lastPacketReceivedAt: now,
        history: nextHistory,
      };
    });
  },

  refreshMetadata: async () => {
    if (!isTauriRuntime()) return;
    const [info, svcs, recentLogs] = await Promise.all([
      invokeBackendFetchSystemInfo().catch(() => null),
      invokeBackendFetchServices().catch(() => []),
      invokeBackendLogs(150).catch(() => []),
    ]);
    set((state) => ({
      systemInfo: info ?? state.systemInfo,
      services: svcs.length > 0 ? svcs : state.services,
      logs: recentLogs,
      metadataLoaded: true,
    }));
  },

  refreshLogs: async () => {
    if (!isTauriRuntime()) return;
    const recent = await invokeBackendLogs(200).catch(() => []);
    set({ logs: recent });
  },

  startBackend: async () => {
    if (!isTauriRuntime() || get().actionBusy) return;
    set({ actionBusy: true });
    try {
      const next = await invokeBackendStart();
      set({ snapshot: next });
      await get().refreshMetadata();
    } catch {
      const status = await invokeBackendStatus().catch(() => createDisconnectedSnapshot());
      set({ snapshot: status });
      await get().refreshLogs();
    } finally {
      set({ actionBusy: false });
    }
  },

  stopBackend: async () => {
    if (!isTauriRuntime() || get().actionBusy) return;
    set({ actionBusy: true });
    try {
      const next = await invokeBackendStop();
      set({ snapshot: next, metadataLoaded: false });
      await get().refreshLogs();
    } finally {
      set({ actionBusy: false });
    }
  },

  restartBackend: async () => {
    if (!isTauriRuntime() || get().actionBusy) return;
    set({ actionBusy: true, metadataLoaded: false });
    try {
      const next = await invokeBackendRestart();
      set({ snapshot: next });
      await get().refreshMetadata();
    } catch {
      const status = await invokeBackendStatus().catch(() => createDisconnectedSnapshot());
      set({ snapshot: status });
      await get().refreshLogs();
    } finally {
      set({ actionBusy: false });
    }
  },

  buildReportJson: () => {
    const { snapshot, systemInfo, services, logs } = get();
    return buildSanitizedDiagnosticsReport({
      snapshot,
      systemInfo,
      services,
      logs,
    });
  },

  computeIsTelemetryStale: () => {
    const { snapshot, telemetry, lastPacketReceivedAt, nowTick } = get();
    if (snapshot.state !== "CONNECTED") return true;
    if (!telemetry?.metrics) return true;
    if (telemetry.metrics.stale || telemetry.health.stale) return true;
    if (!lastPacketReceivedAt) return true;
    return nowTick - lastPacketReceivedAt > STALE_AFTER_MS;
  },

  computeMetrics: () => {
    const { snapshot, telemetry } = get();
    if (snapshot.state !== "CONNECTED") return null;
    return telemetry?.metrics ?? null;
  },
}));

export function acquireBackendTelemetrySubscription(): () => void {
  subscriberCount += 1;

  if (subscriberCount === 1) {
    const currentGen = ++initGeneration;

    if (activeTimer === null) {
      activeTimer = window.setInterval(() => {
        useBackendStore.setState({ nowTick: Date.now() });
      }, 2000);
    }

    if (isTauriRuntime()) {
      void (async () => {
        try {
          const current = await invokeBackendStatus();
          if (currentGen !== initGeneration || subscriberCount === 0) return;

          useBackendStore.setState({ snapshot: current });
          const initialPacket = parseTelemetryPacket(current.lastTelemetry);
          if (initialPacket) {
            useBackendStore.getState().appendTelemetryPacket(initialPacket);
          }

          if (current.state === "CONNECTED") {
            await useBackendStore.getState().refreshMetadata();
          } else {
            const initialLogs = await invokeBackendLogs(150).catch(() => []);
            if (currentGen === initGeneration && subscriberCount > 0) {
              useBackendStore.setState({ logs: initialLogs });
            }
          }
        } catch {
          // Fallback seguro
        }

        const unsub = await subscribeBackendEvents({
          onState: (nextSnap) => {
            if (currentGen !== initGeneration || subscriberCount === 0) return;
            const prevMetaLoaded = useBackendStore.getState().metadataLoaded;
            useBackendStore.setState({ snapshot: nextSnap });
            if (nextSnap.state === "CONNECTED" && !prevMetaLoaded) {
              void useBackendStore.getState().refreshMetadata();
            }
            if (nextSnap.state === "DISCONNECTED") {
              useBackendStore.setState({ metadataLoaded: false });
            }
          },
          onTelemetry: (packet) => {
            if (currentGen !== initGeneration || subscriberCount === 0) return;
            useBackendStore.getState().appendTelemetryPacket(packet);
          },
          onLog: (entry) => {
            if (currentGen !== initGeneration || subscriberCount === 0) return;
            useBackendStore.setState((state) => ({
              logs: [...state.logs.slice(-249), entry],
            }));
          },
        });

        if (currentGen !== initGeneration || subscriberCount === 0) {
          unsub();
          return;
        }
        activeUnsub = unsub;
      })();
    }
  }

  return () => {
    subscriberCount = Math.max(0, subscriberCount - 1);
    if (subscriberCount === 0) {
      initGeneration += 1;
      if (activeTimer !== null) {
        window.clearInterval(activeTimer);
        activeTimer = null;
      }
      if (activeUnsub !== null) {
        activeUnsub();
        activeUnsub = null;
      }
    }
  };
}

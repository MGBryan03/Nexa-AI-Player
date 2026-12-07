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
import { hardwareService } from "@/services/hardwareService";
import type {
  HardwareCapabilitiesResponse,
  HardwareInfoResponse,
  HardwareMetricsResponse,
} from "@/services/hardwareTypes";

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
  hardwareInfo: HardwareInfoResponse | null;
  hardwareMetrics: HardwareMetricsResponse | null;
  hardwareCapabilities: HardwareCapabilitiesResponse | null;
  hardwareLoading: boolean;
  hardwareRefreshing: boolean;
  hardwareError: string | null;
  appendTelemetryPacket: (packet: TelemetryPacket) => void;
  refreshMetadata: () => Promise<void>;
  refreshHardwareTelemetry: (includeStatic?: boolean) => Promise<void>;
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
let hardwareSyncInFlight = false;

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
  hardwareInfo: null,
  hardwareMetrics: null,
  hardwareCapabilities: null,
  hardwareLoading: false,
  hardwareRefreshing: false,
  hardwareError: null,

  appendTelemetryPacket: (packet) => {
    const now = Date.now();
    set((state) => {
      const nextHistory = packet.metrics
        ? [...state.history.slice(-(MAX_HISTORY_POINTS - 1)), { ts: now, cpuPercent: packet.metrics.cpu_percent, ramPercent: packet.metrics.ram_percent }]
        : state.history;
      return { telemetry: packet, lastPacketReceivedAt: now, history: nextHistory };
    });
    if (get().snapshot.state === "CONNECTED" && isTauriRuntime()) {
      void get().refreshHardwareTelemetry(!get().hardwareInfo);
    }
  },

  refreshHardwareTelemetry: async (includeStatic = true) => {
    if (!isTauriRuntime() || get().snapshot.state !== "CONNECTED") return;
    if (hardwareSyncInFlight && !includeStatic) return;
    hardwareSyncInFlight = true;
    set((state) => ({
      hardwareLoading: !state.hardwareInfo && !state.hardwareMetrics,
      hardwareRefreshing: includeStatic ? true : state.hardwareRefreshing,
    }));
    try {
      if (includeStatic) {
        const [infoData, capsData, metricsData] = await Promise.all([
          hardwareService.getInfo(),
          hardwareService.getCapabilities(),
          hardwareService.getMetrics(),
        ]);
        set({ hardwareInfo: infoData, hardwareCapabilities: capsData, hardwareMetrics: metricsData, hardwareError: null });
      } else {
        const metricsData = await hardwareService.getMetrics();
        set({ hardwareMetrics: metricsData, hardwareError: null });
      }
    } catch (err) {
      set({ hardwareError: err instanceof Error ? err.message : "Falha ao sincronizar telemetria avancada de hardware." });
    } finally {
      hardwareSyncInFlight = false;
      set({ hardwareLoading: false, hardwareRefreshing: false });
    }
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
    await get().refreshHardwareTelemetry(true);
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
      set({ snapshot: next, metadataLoaded: false, hardwareMetrics: null });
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
    return buildSanitizedDiagnosticsReport({ snapshot, systemInfo, services, logs });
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
    initGeneration += 1;
    const currentGen = initGeneration;
    activeTimer = window.setInterval(() => {
      useBackendStore.setState({ nowTick: Date.now() });
    }, 1000);
    if (isTauriRuntime()) {
      (async () => {
        try {
          const current = await invokeBackendStatus();
          if (currentGen !== initGeneration || subscriberCount === 0) return;
          const parsedLast = current.lastTelemetry ? parseTelemetryPacket(current.lastTelemetry) : null;
          useBackendStore.setState((state) => ({
            snapshot: current,
            telemetry: parsedLast ?? state.telemetry,
            lastPacketReceivedAt: parsedLast ? Date.now() : state.lastPacketReceivedAt,
          }));
          if (current.state === "CONNECTED") {
            await useBackendStore.getState().refreshMetadata();
          } else {
            const initialLogs = await invokeBackendLogs(150).catch(() => []);
            if (currentGen === initGeneration && subscriberCount > 0) {
              useBackendStore.setState({ logs: initialLogs });
            }
          }
        } catch {}
        const unsub = await subscribeBackendEvents({
          onState: (nextSnap) => {
            if (currentGen !== initGeneration || subscriberCount === 0) return;
            const prevMetaLoaded = useBackendStore.getState().metadataLoaded;
            useBackendStore.setState({ snapshot: nextSnap });
            if (nextSnap.state === "CONNECTED" && !prevMetaLoaded) {
              void useBackendStore.getState().refreshMetadata();
            }
            if (nextSnap.state === "DISCONNECTED") {
              useBackendStore.setState({ metadataLoaded: false, hardwareMetrics: null });
            }
          },
          onTelemetry: (packet) => {
            if (currentGen !== initGeneration || subscriberCount === 0) return;
            useBackendStore.getState().appendTelemetryPacket(packet);
          },
          onLog: (entry) => {
            if (currentGen !== initGeneration || subscriberCount === 0) return;
            useBackendStore.setState((state) => ({ logs: [...state.logs.slice(-249), entry] }));
          },
        });
        if (currentGen !== initGeneration || subscriberCount === 0) { unsub(); return; }
        activeUnsub = unsub;
      })();
    }
  }
  return () => {
    subscriberCount = Math.max(0, subscriberCount - 1);
    if (subscriberCount === 0) {
      initGeneration += 1;
      if (activeTimer !== null) { window.clearInterval(activeTimer); activeTimer = null; }
      if (activeUnsub !== null) { activeUnsub(); activeUnsub = null; }
    }
  };
}

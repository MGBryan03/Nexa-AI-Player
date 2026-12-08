import { create } from "zustand";
import {
  type BackendBridgeSnapshot,
  type BackendLogEntry,
  type HardwareMetricsSnapshot,
  type ResourceStreamSummary,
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
import { resourcesApi } from "@/services/resourcesApi";
import type {
  HardwareCapabilitiesResponse,
  HardwareInfoResponse,
  HardwareMetricsResponse,
} from "@/services/hardwareTypes";
import type {
  ResourceBudgetResponse,
  ResourceDecisionsResponse,
  ResourcePolicyConfig,
  ResourceProfilesResponse,
  ResourceStatusResponse,
  ResourceWorkloadsResponse,
} from "@/types/resources";

export interface TelemetrySamplePoint {
  ts: number;
  cpuPercent: number;
  ramPercent: number;
}

const MAX_HISTORY_POINTS = 30;
const STALE_AFTER_MS = 15000;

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
  // Fase 06.2 — estado de recursos na store (fonte única de verdade).
  // A ResourcesPage consome estes campos; nenhum polling paralelo existe.
  resourceTelemetry: ResourceStreamSummary | null;
  resourceSessionId: string | null;
  lastResourceTelemetryAt: number | null;
  resourcesStatus: ResourceStatusResponse | null;
  resourcesBudget: ResourceBudgetResponse | null;
  resourcesProfiles: ResourceProfilesResponse | null;
  resourcesDecisions: ResourceDecisionsResponse | null;
  resourcesWorkloads: ResourceWorkloadsResponse | null;
  resourcesPolicies: ResourcePolicyConfig | null;
  resourcesLoading: boolean;
  resourcesError: string | null;
  appendTelemetryPacket: (packet: TelemetryPacket) => void;
  applyResourceTelemetry: (summary: ResourceStreamSummary) => void;
  refreshResources: () => Promise<void>;
  isResourcesStale: () => boolean;
  refreshMetadata: () => Promise<void>;
  refreshHardwareStatic: () => Promise<void>;
  refreshHardwareTelemetry: (includeStatic?: boolean) => Promise<void>;
  reloadHardwareInventory: () => Promise<void>;
  refreshLogs: () => Promise<void>;
  startBackend: () => Promise<void>;
  stopBackend: () => Promise<void>;
  restartBackend: () => Promise<void>;
  buildReportJson: () => string;
  computeIsTelemetryStale: () => boolean;
  computeMetrics: () => HardwareMetricsSnapshot | null;
}

let subscriberCount: number = 0;
let activeUnsub: (() => void) | null = null;
let activeTimer: number | null = null;
let initGeneration = 0;
let hardwareSessionGen = 0;
let staticSyncInFlight = false;
let hardwareReloadInFlight = false;

export function bumpHardwareSessionGeneration(clearStatic = false): number {
  hardwareSessionGen += 1;
  staticSyncInFlight = false;
  hardwareReloadInFlight = false;
  useBackendStore.setState((state) => ({
    hardwareMetrics: null,
    hardwareError: null,
    // Nova sessão de backend: a telemetria de recursos anterior pertence à
    // sessão antiga e deve ser descartada (respostas de sessão anterior são
    // ignoradas). Os objetos carregados via HTTP permanecem até o próximo
    // refreshResources, que recarrega tudo da nova sessão.
    resourceTelemetry: null,
    resourceSessionId: null,
    lastResourceTelemetryAt: null,
    resourcesLoading: false,
    hardwareLoading: false,
    hardwareRefreshing: false,
    hardwareInfo: clearStatic ? null : state.hardwareInfo,
    hardwareCapabilities: clearStatic ? null : state.hardwareCapabilities,
  }));
  return hardwareSessionGen;
}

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
  resourceTelemetry: null,
  resourceSessionId: null,
  lastResourceTelemetryAt: null,
  resourcesStatus: null,
  resourcesBudget: null,
  resourcesProfiles: null,
  resourcesDecisions: null,
  resourcesWorkloads: null,
  resourcesPolicies: null,
  resourcesLoading: false,
  resourcesError: null,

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
        hardwareMetrics: packet.hardware ?? state.hardwareMetrics,
        hardwareError: packet.hardware ? null : state.hardwareError,
        hardwareLoading: packet.hardware ? false : state.hardwareLoading,
      };
    });
    if (packet.resources) {
      get().applyResourceTelemetry(packet.resources);
    }
    if (
      get().snapshot.state === "CONNECTED" &&
      isTauriRuntime() &&
      !get().hardwareInfo &&
      !staticSyncInFlight
    ) {
      void get().refreshHardwareStatic();
    }
  },

  applyResourceTelemetry: (summary) => {
    const now = Date.now();
    const state = get();
    // Resposta de sessão anterior: descartada. A primeira amostra válida
    // fixa a sessão; amostras de outra sessão são ignoradas.
    if (summary.session_id) {
      if (state.resourceSessionId && state.resourceSessionId !== summary.session_id) {
        return;
      }
    }
    set((prev) => {
      const nextStatus = prev.resourcesStatus
        ? {
            ...prev.resourcesStatus,
            operational_state: summary.operational_state,
            selection_mode: summary.selection_mode,
            hardware_tier: summary.hardware_tier,
            requested_profile: summary.requested_profile,
            effective_profile: summary.effective_profile,
            target_fps: summary.target_fps,
            processing_resolution: summary.processing_resolution,
            allowed_workers: summary.allowed_workers,
            optional_workloads_paused: summary.optional_workloads_paused,
            restriction_reasons: summary.restriction_reasons,
            cpu_pressure: summary.cpu_pressure,
            ram_pressure: summary.ram_pressure,
            vram_pressure: summary.vram_pressure,
            thermal: {
              ...prev.resourcesStatus.thermal,
              state: summary.thermal_state,
              highest_celsius: summary.highest_temp_celsius,
              is_stale: summary.is_stale,
            },
            power: { ...prev.resourcesStatus.power, mode: summary.power_mode },
            scheduler: summary.scheduler ?? prev.resourcesStatus.scheduler,
            evaluation_count: summary.evaluation_sequence || prev.resourcesStatus.evaluation_count,
          }
        : prev.resourcesStatus;
      return {
        resourceTelemetry: summary,
        resourceSessionId: summary.session_id || prev.resourceSessionId,
        lastResourceTelemetryAt: now,
        resourcesStatus: nextStatus,
        // O orçamento só é substituído quando o resumo traz o objeto
        // completo — nunca mesclado parcialmente (evita exibir valores
        // antigos com a conexão ativa). Sem budget no resumo, mantém o
        // último carregado via HTTP.
        resourcesBudget: summary.budget ?? prev.resourcesBudget,
        resourcesWorkloads:
          prev.resourcesWorkloads && summary.scheduler
            ? { ...prev.resourcesWorkloads, scheduler: summary.scheduler }
            : prev.resourcesWorkloads,
      };
    });
  },

  refreshResources: async () => {
    if (get().resourcesLoading) return;
    const capturedGen = hardwareSessionGen;
    set({ resourcesLoading: true, resourcesError: null });
    try {
      const [status, budget, profiles, decisions, workloads, policies] = await Promise.all([
        resourcesApi.getStatus(),
        resourcesApi.getBudget(),
        resourcesApi.getProfiles(),
        resourcesApi.getDecisions(100),
        resourcesApi.getWorkloads(),
        resourcesApi.getPolicies(),
      ]);
      if (capturedGen !== hardwareSessionGen) return;
      set((prev) => {
        const wsSummary = prev.resourceTelemetry;
        const wsIsNewer =
          Boolean(wsSummary) &&
          (wsSummary?.evaluation_sequence ?? 0) > (status.evaluation_count ?? 0);

        return {
          resourcesStatus: wsIsNewer && prev.resourcesStatus ? prev.resourcesStatus : status,
          resourcesBudget: wsIsNewer && prev.resourcesBudget ? prev.resourcesBudget : budget,
          resourcesProfiles: profiles,
          resourcesDecisions: decisions,
          resourcesWorkloads: workloads,
          resourcesPolicies: policies,
          resourcesLoading: false,
          lastResourceTelemetryAt: Date.now(),
        };
      });
    } catch (err) {
      if (capturedGen !== hardwareSessionGen) return;
      set({
        resourcesLoading: false,
        resourcesError:
          err instanceof Error && err.message
            ? err.message
            : "Falha ao consultar gerenciamento de recursos.",
      });
    }
  },

  isResourcesStale: () => {
    const { snapshot, resourceTelemetry, resourcesStatus, lastResourceTelemetryAt, nowTick } =
      get();
    if (snapshot.state !== "CONNECTED") return true;
    if (resourceTelemetry) {
      if (resourceTelemetry.is_stale) return true;
      if (!lastResourceTelemetryAt) return true;
      return nowTick - lastResourceTelemetryAt > STALE_AFTER_MS;
    }
    if (resourcesStatus) {
      if (resourcesStatus.thermal?.is_stale) return true;
      // Sem carimbo de tempo não há evidência de frescor: o status pode
      // ser de uma sessão anterior ao último reinício do backend (v0.8.2).
      // Nunca inventar `Date.now()` aqui — ver `refreshResources` (o
      // sucesso carimba) e `applyResourceTelemetry` (cada pacote carimba).
      if (!lastResourceTelemetryAt) return true;
      return nowTick - lastResourceTelemetryAt > STALE_AFTER_MS;
    }
    return true;
  },

  refreshHardwareStatic: async () => {
    if (!isTauriRuntime() || get().snapshot.state !== "CONNECTED") return;
    if (staticSyncInFlight) return;
    staticSyncInFlight = true;
    const capturedGen = hardwareSessionGen;
    set((state) => ({
      hardwareLoading: !state.hardwareInfo && !state.hardwareMetrics,
    }));
    try {
      const needsInitialMetrics = !get().hardwareMetrics;
      if (needsInitialMetrics) {
        const [infoData, capsData, metricsData] = await Promise.all([
          hardwareService.getInfo(),
          hardwareService.getCapabilities(),
          hardwareService.getMetrics(),
        ]);
        if (capturedGen !== hardwareSessionGen || get().snapshot.state !== "CONNECTED") return;
        set((state) => ({
          hardwareInfo: infoData,
          hardwareCapabilities: capsData,
          hardwareMetrics: state.hardwareMetrics ?? metricsData,
          hardwareError: null,
        }));
      } else {
        const [infoData, capsData] = await Promise.all([
          hardwareService.getInfo(),
          hardwareService.getCapabilities(),
        ]);
        if (capturedGen !== hardwareSessionGen || get().snapshot.state !== "CONNECTED") return;
        set({
          hardwareInfo: infoData,
          hardwareCapabilities: capsData,
          hardwareError: null,
        });
      }
    } catch (err) {
      if (capturedGen !== hardwareSessionGen || get().snapshot.state !== "CONNECTED") return;
      set({
        hardwareError:
          err instanceof Error ? err.message : "Falha ao carregar inventario estatico de hardware.",
      });
    } finally {
      if (capturedGen === hardwareSessionGen) {
        staticSyncInFlight = false;
        set({ hardwareLoading: false });
      }
    }
  },
  refreshHardwareTelemetry: async (includeStatic = true) => {
    if (includeStatic) {
      await get().refreshHardwareStatic();
      return;
    }
    if (!isTauriRuntime() || get().snapshot.state !== "CONNECTED") return;
    const capturedGen = hardwareSessionGen;
    try {
      const metricsData = await hardwareService.getMetrics();
      if (capturedGen !== hardwareSessionGen || get().snapshot.state !== "CONNECTED") return;
      set({ hardwareMetrics: metricsData, hardwareError: null });
    } catch (err) {
      if (capturedGen !== hardwareSessionGen || get().snapshot.state !== "CONNECTED") return;
      set({
        hardwareError:
          err instanceof Error ? err.message : "Falha ao sincronizar metricas de hardware.",
      });
    }
  },

  reloadHardwareInventory: async () => {
    if (!isTauriRuntime() || get().snapshot.state !== "CONNECTED") return;
    if (hardwareReloadInFlight) return;
    hardwareReloadInFlight = true;
    const capturedGen = hardwareSessionGen;
    set({ hardwareRefreshing: true });
    try {
      const refreshedInfo = await hardwareService.refreshInventory();
      const [capsData, metricsData] = await Promise.all([
        hardwareService.getCapabilities(),
        hardwareService.getMetrics(),
      ]);
      if (capturedGen !== hardwareSessionGen || get().snapshot.state !== "CONNECTED") return;
      set({
        hardwareInfo: refreshedInfo,
        hardwareCapabilities: capsData,
        hardwareMetrics: metricsData,
        hardwareError: null,
      });
    } catch (err) {
      if (capturedGen !== hardwareSessionGen || get().snapshot.state !== "CONNECTED") return;
      set({
        hardwareError:
          err instanceof Error ? err.message : "Falha ao atualizar inventario de hardware local.",
      });
    } finally {
      if (capturedGen === hardwareSessionGen) {
        hardwareReloadInFlight = false;
        set({ hardwareRefreshing: false, hardwareLoading: false });
      }
    }
  },

  refreshMetadata: async () => {
    if (!isTauriRuntime()) return;
    const capturedGen = hardwareSessionGen;
    const [info, svcs, recentLogs] = await Promise.all([
      invokeBackendFetchSystemInfo().catch(() => null),
      invokeBackendFetchServices().catch(() => []),
      invokeBackendLogs(150).catch(() => []),
    ]);
    if (capturedGen !== hardwareSessionGen) return;
    set((state) => ({
      systemInfo: info ?? state.systemInfo,
      services: svcs.length > 0 ? svcs : state.services,
      logs: recentLogs,
      metadataLoaded: true,
    }));
    await get().refreshHardwareStatic();
  },

  refreshLogs: async () => {
    if (!isTauriRuntime()) return;
    const recent = await invokeBackendLogs(200).catch(() => []);
    set({ logs: recent });
  },

  startBackend: async () => {
    if (!isTauriRuntime() || get().actionBusy) return;
    bumpHardwareSessionGeneration(true);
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
    bumpHardwareSessionGeneration(true);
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
    bumpHardwareSessionGeneration(true);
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
          if (currentGen !== initGeneration || subscriberCount <= 0) return;
          const parsedLast = current.lastTelemetry
            ? parseTelemetryPacket(current.lastTelemetry)
            : null;
          useBackendStore.setState((state) => ({
            snapshot: current,
            telemetry: parsedLast ?? state.telemetry,
            lastPacketReceivedAt: parsedLast ? Date.now() : state.lastPacketReceivedAt,
            hardwareMetrics: parsedLast?.hardware ?? state.hardwareMetrics,
          }));
          if (current.state === "CONNECTED") {
            await useBackendStore.getState().refreshMetadata();
          } else {
            const initialLogs = await invokeBackendLogs(150).catch(() => []);
            if (currentGen === initGeneration && subscriberCount > 0) {
              useBackendStore.setState({ logs: initialLogs });
            }
          }
        } catch {
          // Falha best-effort ao buscar o status inicial: a assinatura
          // de eventos continua e o próximo snapshot corrige o estado.
        }
        const unsub = await subscribeBackendEvents({
          onState: (nextSnap) => {
            if (currentGen !== initGeneration || subscriberCount === 0) return;
            const prevSnap = useBackendStore.getState().snapshot;
            const sessionChanged =
              prevSnap.instanceId !== nextSnap.instanceId ||
              prevSnap.managedPid !== nextSnap.managedPid;
            if (sessionChanged || nextSnap.state === "DISCONNECTED") {
              bumpHardwareSessionGeneration(true);
            }
            const prevMetaLoaded = useBackendStore.getState().metadataLoaded;
            useBackendStore.setState({ snapshot: nextSnap });
            if (nextSnap.state === "CONNECTED" && (!prevMetaLoaded || sessionChanged)) {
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
            useBackendStore.setState((state) => ({ logs: [...state.logs.slice(-249), entry] }));
          },
        });
        if (currentGen !== initGeneration || subscriberCount <= 0) {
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

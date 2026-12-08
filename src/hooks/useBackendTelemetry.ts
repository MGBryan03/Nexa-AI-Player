import { useEffect } from "react";
import { isTauriRuntime } from "@/shared/backendBridge";
import {
  acquireBackendTelemetrySubscription,
  useBackendStore,
  type TelemetrySamplePoint,
} from "@/stores/useBackendStore";

export type { TelemetrySamplePoint };

export function useBackendTelemetry() {
  const snapshot = useBackendStore((s) => s.snapshot);
  const telemetry = useBackendStore((s) => s.telemetry);
  const history = useBackendStore((s) => s.history);
  const systemInfo = useBackendStore((s) => s.systemInfo);
  const services = useBackendStore((s) => s.services);
  const logs = useBackendStore((s) => s.logs);
  const actionBusy = useBackendStore((s) => s.actionBusy);
  const nowTick = useBackendStore((s) => s.nowTick);
  const lastPacketReceivedAt = useBackendStore((s) => s.lastPacketReceivedAt);
  // Fase 08.3 (item 7) — diagnóstico da cadeia de telemetria.
  const telemetryChain = useBackendStore((s) => s.telemetryChain);

  const startBackend = useBackendStore((s) => s.startBackend);
  const stopBackend = useBackendStore((s) => s.stopBackend);
  const restartBackend = useBackendStore((s) => s.restartBackend);
  const refreshMetadata = useBackendStore((s) => s.refreshMetadata);
  const refreshLogs = useBackendStore((s) => s.refreshLogs);
  const buildReportJson = useBackendStore((s) => s.buildReportJson);
  const recoverResourceTelemetry = useBackendStore((s) => s.recoverResourceTelemetry);

  useEffect(() => {
    return acquireBackendTelemetrySubscription();
  }, []);

  void nowTick;
  void lastPacketReceivedAt;

  const isTelemetryStale = useBackendStore.getState().computeIsTelemetryStale();
  const metrics = useBackendStore.getState().computeMetrics();

  return {
    snapshot,
    telemetry,
    metrics,
    history,
    systemInfo,
    services,
    logs,
    isTelemetryStale,
    actionBusy,
    isDesktopRuntime: isTauriRuntime(),
    telemetryChain,
    startBackend,
    stopBackend,
    restartBackend,
    refreshMetadata,
    refreshLogs,
    buildReportJson,
    recoverResourceTelemetry,
  };
}

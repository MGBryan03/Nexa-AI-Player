import { useCallback, useEffect, useMemo, useRef, useState } from "react";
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
  parseTelemetryPacket,
  subscribeBackendEvents,
} from "../shared/backendBridge";
import { isTauriRuntime } from "@/shared/backendBridge";

export interface TelemetrySamplePoint {
  ts: number;
  cpuPercent: number;
  ramPercent: number;
}

const MAX_HISTORY_POINTS = 30;
const STALE_AFTER_MS = 7000;

export function useBackendTelemetry() {
  const [snapshot, setSnapshot] = useState<BackendBridgeSnapshot>(() => createDisconnectedSnapshot());
  const [telemetry, setTelemetry] = useState<TelemetryPacket | null>(null);
  const [history, setHistory] = useState<TelemetrySamplePoint[]>([]);
  const [systemInfo, setSystemInfo] = useState<SystemInfoPayload | null>(null);
  const [services, setServices] = useState<ServiceDescriptor[]>([]);
  const [logs, setLogs] = useState<BackendLogEntry[]>([]);
  const [actionBusy, setActionBusy] = useState(false);
  const [lastPacketReceivedAt, setLastPacketReceivedAt] = useState<number | null>(null);
  const [nowTick, setNowTick] = useState<number>(() => Date.now());
  const metadataLoadedRef = useRef(false);

  const appendTelemetryPacket = useCallback((packet: TelemetryPacket) => {
    setTelemetry(packet);
    setLastPacketReceivedAt(Date.now());
    if (packet.metrics) {
      const { cpu_percent, ram_percent } = packet.metrics;
      setHistory((prev) => [
        ...prev.slice(-(MAX_HISTORY_POINTS - 1)),
        { ts: Date.now(), cpuPercent: cpu_percent, ramPercent: ram_percent },
      ]);
    }
  }, []);

  const refreshMetadata = useCallback(async () => {
    if (!isTauriRuntime()) return;
    const [info, svcs, recentLogs] = await Promise.all([
      invokeBackendFetchSystemInfo().catch(() => null),
      invokeBackendFetchServices().catch(() => []),
      invokeBackendLogs(150).catch(() => []),
    ]);
    if (info) setSystemInfo(info);
    if (svcs.length > 0) setServices(svcs);
    setLogs(recentLogs);
    metadataLoadedRef.current = true;
  }, []);

  const refreshLogs = useCallback(async () => {
    if (!isTauriRuntime()) return;
    const recent = await invokeBackendLogs(200).catch(() => []);
    setLogs(recent);
  }, []);

  useEffect(() => {
    const timer = window.setInterval(() => setNowTick(Date.now()), 2000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unsub: (() => void) | null = null;

    (async () => {
      try {
        const current = await invokeBackendStatus();
        if (!active) return;
        setSnapshot(current);
        const initialPacket = parseTelemetryPacket(current.lastTelemetry);
        if (initialPacket) appendTelemetryPacket(initialPacket);
        if (current.state === "CONNECTED") {
          await refreshMetadata();
        } else {
          const initialLogs = await invokeBackendLogs(150).catch(() => []);
          if (active) setLogs(initialLogs);
        }
      } catch {
        // Fallback seguro
      }

      unsub = await subscribeBackendEvents({
        onState: (nextSnap) => {
          if (!active) return;
          setSnapshot(nextSnap);
          if (nextSnap.state === "CONNECTED" && !metadataLoadedRef.current) {
            void refreshMetadata();
          }
          if (nextSnap.state === "DISCONNECTED") {
            metadataLoadedRef.current = false;
          }
        },
        onTelemetry: (packet) => {
          if (!active) return;
          appendTelemetryPacket(packet);
        },
        onLog: (entry) => {
          if (!active) return;
          setLogs((prev) => [...prev.slice(-249), entry]);
        },
      });
    })();

    return () => {
      active = false;
      if (unsub) unsub();
    };
  }, [appendTelemetryPacket, refreshMetadata]);

  const startBackend = useCallback(async () => {
    if (!isTauriRuntime() || actionBusy) return;
    setActionBusy(true);
    try {
      const next = await invokeBackendStart();
      setSnapshot(next);
      await refreshMetadata();
    } catch {
      const status = await invokeBackendStatus().catch(() => createDisconnectedSnapshot());
      setSnapshot(status);
      await refreshLogs();
    } finally {
      setActionBusy(false);
    }
  }, [actionBusy, refreshLogs, refreshMetadata]);

  const stopBackend = useCallback(async () => {
    if (!isTauriRuntime() || actionBusy) return;
    setActionBusy(true);
    try {
      const next = await invokeBackendStop();
      setSnapshot(next);
      metadataLoadedRef.current = false;
      await refreshLogs();
    } finally {
      setActionBusy(false);
    }
  }, [actionBusy, refreshLogs]);

  const restartBackend = useCallback(async () => {
    if (!isTauriRuntime() || actionBusy) return;
    setActionBusy(true);
    metadataLoadedRef.current = false;
    try {
      const next = await invokeBackendRestart();
      setSnapshot(next);
      await refreshMetadata();
    } catch {
      const status = await invokeBackendStatus().catch(() => createDisconnectedSnapshot());
      setSnapshot(status);
      await refreshLogs();
    } finally {
      setActionBusy(false);
    }
  }, [actionBusy, refreshLogs, refreshMetadata]);

  const isTelemetryStale = useMemo(() => {
    if (snapshot.state !== "CONNECTED") return true;
    if (!telemetry?.metrics) return true;
    if (telemetry.metrics.stale || telemetry.health.stale) return true;
    if (!lastPacketReceivedAt) return true;
    return nowTick - lastPacketReceivedAt > STALE_AFTER_MS;
  }, [lastPacketReceivedAt, nowTick, snapshot.state, telemetry]);

  const metrics: HardwareMetricsSnapshot | null = useMemo(() => {
    if (snapshot.state !== "CONNECTED") return null;
    return telemetry?.metrics ?? null;
  }, [snapshot.state, telemetry]);

  const buildReportJson = useCallback(() => {
    return buildSanitizedDiagnosticsReport({
      snapshot,
      systemInfo,
      services,
      logs,
    });
  }, [logs, services, snapshot, systemInfo]);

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
    startBackend,
    stopBackend,
    restartBackend,
    refreshMetadata,
    refreshLogs,
    buildReportJson,
  };
}

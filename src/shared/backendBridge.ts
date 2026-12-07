import { HardwareMetricsResponseSchema } from "@/services/hardwareTypes";
import { z } from "zod";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { detectEnvironment } from "@/desktop/environment";

export function isTauriRuntime(): boolean {
  return detectEnvironment().environment === "tauri";
}

export const ConnectionStateSchema = z.enum([
  "DISCONNECTED",
  "STARTING",
  "CONNECTING",
  "CONNECTED",
  "RECONNECTING",
  "ERROR",
  "STOPPING",
]);

export type ConnectionState = z.infer<typeof ConnectionStateSchema>;

export const BackendDiagnosticIssueSchema = z.object({
  code: z.string(),
  severity: z.string(),
  title: z.string(),
  detail: z.string(),
  actionHint: z.string(),
});

export type BackendDiagnosticIssue = z.infer<typeof BackendDiagnosticIssueSchema>;

export const BackendLogEntrySchema = z.object({
  id: z.number(),
  timestampMs: z.number(),
  source: z.string(),
  level: z.string(),
  message: z.string(),
});

export type BackendLogEntry = z.infer<typeof BackendLogEntrySchema>;

export const HardwareMetricsSnapshotSchema = z.object({
  cpu_percent: z.number(),
  cpu_per_core: z.array(z.number()).optional().default([]),
  ram_percent: z.number(),
  ram_used_mb: z.number(),
  ram_total_mb: z.number(),
  disk_percent: z.number(),
  disk_used_gb: z.number(),
  disk_total_gb: z.number(),
  gpu: z.object({
    status: z.string(),
    reason: z.string().optional(),
  }).passthrough(),
  timestamp: z.string(),
  stale: z.boolean(),
});

export type HardwareMetricsSnapshot = z.infer<typeof HardwareMetricsSnapshotSchema>;

export const TelemetryPacketSchema = z.object({
  type: z.literal("telemetry"),
  timestamp: z.string(),
  health: z.object({
    status: z.string(),
    version: z.string(),
    uptime_seconds: z.number(),
    monitoring_enabled: z.boolean(),
    stale: z.boolean(),
  }).passthrough(),
  metrics: HardwareMetricsSnapshotSchema.nullable(),
  hardware: HardwareMetricsResponseSchema.nullable().optional(),
  resources: z.record(z.unknown()).nullable().optional(),
});

export type TelemetryPacket = z.infer<typeof TelemetryPacketSchema>;

export const BackendBridgeSnapshotSchema = z.object({
  state: ConnectionStateSchema,
  managedPid: z.number().nullable(),
  instanceId: z.string().nullable().optional().default(null),
  backendVersion: z.string().nullable(),
  expectedVersion: z.string(),
  host: z.string(),
  port: z.number(),
  httpLatencyMs: z.number().nullable(),
  wsConnected: z.boolean(),
  reconnectAttempts: z.number(),
  lastError: BackendDiagnosticIssueSchema.nullable(),
  lastTelemetry: z.unknown().nullable(),
  lastUpdatedMs: z.number(),
});

export type BackendBridgeSnapshot = z.infer<typeof BackendBridgeSnapshotSchema>;

export const SystemInfoSchema = z.object({
  os: z.string(),
  os_release: z.string(),
  architecture: z.string(),
  python_version: z.string(),
  cpu_logical_cores: z.number(),
  cpu_physical_cores: z.number().nullable(),
  ram_total_gb: z.number(),
  gpu: z.object({
    status: z.string(),
    reason: z.string().optional(),
  }).passthrough(),
}).passthrough();

export type SystemInfoPayload = z.infer<typeof SystemInfoSchema>;

export const ServiceDescriptorSchema = z.object({
  name: z.string(),
  status: z.string(),
  enabled: z.boolean(),
  active_in_phase: z.boolean(),
  description: z.string(),
});

export const ServicesRegistrySchema = z.object({
  services: z.array(ServiceDescriptorSchema),
});

export type ServiceDescriptor = z.infer<typeof ServiceDescriptorSchema>;

export function createDisconnectedSnapshot(): BackendBridgeSnapshot {
  return {
    state: "DISCONNECTED",
    managedPid: null,
    instanceId: null,
    backendVersion: null,
    expectedVersion: "0.6.0",
    host: "127.0.0.1",
    port: 8765,
    httpLatencyMs: null,
    wsConnected: false,
    reconnectAttempts: 0,
    lastError: null,
    lastTelemetry: null,
    lastUpdatedMs: Date.now(),
  };
}

export function parseTelemetryPacket(raw: unknown): TelemetryPacket | null {
  const res = TelemetryPacketSchema.safeParse(raw);
  return res.success ? res.data : null;
}

export async function invokeBackendStatus(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_status");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendStart(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_start");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendStop(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_stop");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendRestart(): Promise<BackendBridgeSnapshot> {
  if (!isTauriRuntime()) return createDisconnectedSnapshot();
  const raw = await invoke<unknown>("backend_restart");
  return BackendBridgeSnapshotSchema.parse(raw);
}

export async function invokeBackendFetchSystemInfo(): Promise<SystemInfoPayload | null> {
  if (!isTauriRuntime()) return null;
  const raw = await invoke<unknown>("backend_fetch", { endpoint: "/api/v1/system/info" });
  const parsed = SystemInfoSchema.safeParse(raw);
  return parsed.success ? parsed.data : null;
}

export async function invokeBackendFetchServices(): Promise<ServiceDescriptor[]> {
  if (!isTauriRuntime()) return [];
  const raw = await invoke<unknown>("backend_fetch", { endpoint: "/api/v1/services" });
  const parsed = ServicesRegistrySchema.safeParse(raw);
  return parsed.success ? parsed.data.services : [];
}

export async function invokeBackendLogs(limit = 150): Promise<BackendLogEntry[]> {
  if (!isTauriRuntime()) return [];
  const raw = await invoke<unknown>("backend_logs", { limit });
  const parsed = z.array(BackendLogEntrySchema).safeParse(raw);
  return parsed.success ? parsed.data : [];
}

export async function subscribeBackendEvents(handlers: {
  onState: (snapshot: BackendBridgeSnapshot) => void;
  onTelemetry: (packet: TelemetryPacket) => void;
  onLog: (entry: BackendLogEntry) => void;
}): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const unlisteners: UnlistenFn[] = [];

  unlisteners.push(
    await listen<unknown>("nexa://backend-state", (event) => {
      const parsed = BackendBridgeSnapshotSchema.safeParse(event.payload);
      if (parsed.success) handlers.onState(parsed.data);
    }),
  );

  unlisteners.push(
    await listen<unknown>("nexa://telemetry", (event) => {
      const parsed = TelemetryPacketSchema.safeParse(event.payload);
      if (parsed.success) handlers.onTelemetry(parsed.data);
    }),
  );

  unlisteners.push(
    await listen<unknown>("nexa://backend-log", (event) => {
      const parsed = BackendLogEntrySchema.safeParse(event.payload);
      if (parsed.success) handlers.onLog(parsed.data);
    }),
  );

  return () => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}

export function buildSanitizedDiagnosticsReport(params: {
  snapshot: BackendBridgeSnapshot;
  systemInfo: SystemInfoPayload | null;
  services: ServiceDescriptor[];
  logs: BackendLogEntry[];
}): string {
  const report = {
    generatedAt: new Date().toISOString(),
    appVersion: "0.4.1",
    runtime: isTauriRuntime() ? "tauri-desktop" : "browser-preview",
    connection: {
      state: params.snapshot.state,
      host: params.snapshot.host,
      port: params.snapshot.port,
      managedPid: params.snapshot.managedPid,
      instanceId: params.snapshot.instanceId ?? null,
      backendVersion: params.snapshot.backendVersion,
      expectedVersion: params.snapshot.expectedVersion,
      httpLatencyMs: params.snapshot.httpLatencyMs,
      wsConnected: params.snapshot.wsConnected,
      reconnectAttempts: params.snapshot.reconnectAttempts,
      lastError: params.snapshot.lastError,
    },
    hardwareSummary: params.systemInfo
      ? {
          os: params.systemInfo.os,
          osRelease: params.systemInfo.os_release,
          architecture: params.systemInfo.architecture,
          pythonVersion: params.systemInfo.python_version,
          cpuLogicalCores: params.systemInfo.cpu_logical_cores,
          ramTotalGb: params.systemInfo.ram_total_gb,
          gpuStatus: params.systemInfo.gpu.status,
        }
      : null,
    services: params.services.map((s) => ({
      name: s.name,
      status: s.status,
      activeInPhase: s.active_in_phase,
    })),
    recentSanitizedLogs: params.logs.slice(-50),
  };
  return JSON.stringify(report, null, 2);
}

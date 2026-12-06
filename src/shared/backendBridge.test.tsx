import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import {
  BackendBridgeSnapshotSchema,
  buildSanitizedDiagnosticsReport,
  createDisconnectedSnapshot,
  parseTelemetryPacket,
} from "./backendBridge";
import { BackendStatusBadge } from "@/components/BackendStatusBadge";
import { DiagnosticsCenterModal } from "@/components/DiagnosticsCenterModal";

describe("backendBridge contracts & sanitization", () => {
  it("validates a well-formed BackendBridgeSnapshot", () => {
    const snap = createDisconnectedSnapshot();
    const parsed = BackendBridgeSnapshotSchema.parse(snap);
    expect(parsed.state).toBe("DISCONNECTED");
    expect(parsed.port).toBe(8765);
  });

  it("parses valid telemetry packets and rejects malformed payloads", () => {
    const valid = parseTelemetryPacket({
      type: "telemetry",
      timestamp: "2026-12-06T20:00:00Z",
      health: {
        status: "ok",
        version: "0.4.0",
        uptime_seconds: 12.5,
        monitoring_enabled: true,
        stale: false,
      },
      metrics: {
        cpu_percent: 23.4,
        cpu_per_core: [20.1, 26.7],
        ram_percent: 54.2,
        ram_used_mb: 4440,
        ram_total_mb: 8192,
        disk_percent: 48.0,
        disk_used_gb: 240.0,
        disk_total_gb: 500.0,
        gpu: { status: "NOT_MONITORED", reason: "Disabled in Phase 03" },
        timestamp: "2026-12-06T20:00:00Z",
        stale: false,
      },
    });
    expect(valid).not.toBeNull();
    expect(valid?.metrics?.cpu_percent).toBe(23.4);

    const invalid = parseTelemetryPacket({ type: "telemetry", broken: true });
    expect(invalid).toBeNull();
  });

  it("builds a sanitized diagnostics report without exposing tokens", () => {
    const reportJson = buildSanitizedDiagnosticsReport({
      snapshot: {
        ...createDisconnectedSnapshot(),
        state: "CONNECTED",
        managedPid: 4321,
        backendVersion: "0.4.0",
        httpLatencyMs: 6,
        wsConnected: true,
      },
      systemInfo: {
        os: "Windows",
        os_release: "11",
        architecture: "AMD64",
        python_version: "3.12.4",
        cpu_logical_cores: 16,
        cpu_physical_cores: 8,
        ram_total_gb: 16,
        gpu: { status: "NOT_MONITORED" },
      },
      services: [
        {
          name: "hardware_monitoring",
          status: "RUNNING",
          enabled: true,
          active_in_phase: true,
          description: "Monitoramento real de CPU, RAM e Disco",
        },
      ],
      logs: [
        {
          id: 1,
          timestampMs: 1733515200000,
          source: "rust.orchestrator",
          level: "INFO",
          message: "Handshake autenticado concluído",
        },
      ],
    });

    expect(reportJson).toContain('"state": "CONNECTED"');
    expect(reportJson).toContain('"hardware_monitoring"');
    expect(reportJson).not.toContain("X-Nexa-Token");
    expect(reportJson).not.toContain("NEXA_SESSION_TOKEN");
  });
});

describe("BackendStatusBadge & DiagnosticsCenterModal UI", () => {
  it("renders connected latency and opens diagnostics modal on click", () => {
    const onOpen = vi.fn();
    render(
      <BackendStatusBadge
        snapshot={{
          ...createDisconnectedSnapshot(),
          state: "CONNECTED",
          httpLatencyMs: 8,
          wsConnected: true,
        }}
        isStale={false}
        isDesktopRuntime={true}
        onOpenDiagnostics={onOpen}
      />,
    );

    expect(screen.getByText("Backend Conectado")).toBeTruthy();
    expect(screen.getByText("8ms")).toBeTruthy();
    fireEvent.click(screen.getByTestId("backend-status-badge"));
    expect(onOpen).toHaveBeenCalledTimes(1);
  });

  it("displays structured diagnostic error and real hardware metrics inside modal", () => {
    render(
      <DiagnosticsCenterModal
        open={true}
        onClose={vi.fn()}
        snapshot={{
          ...createDisconnectedSnapshot(),
          state: "ERROR",
          lastError: {
            code: "PORT_OCCUPIED",
            severity: "error",
            title: "Porta local 8765 já está em uso",
            detail: "Outro processo ocupa 127.0.0.1:8765.",
            actionHint: "Feche o processo externo e clique em Reiniciar.",
          },
        }}
        metrics={{
          cpu_percent: 31.5,
          cpu_per_core: [31.5],
          ram_percent: 62.0,
          ram_used_mb: 5079,
          ram_total_mb: 8192,
          disk_percent: 51.2,
          disk_used_gb: 256,
          disk_total_gb: 500,
          gpu: { status: "NOT_MONITORED", reason: "Monitoramento de GPU não habilitado nesta fase." },
          timestamp: "2026-12-06T20:00:00Z",
          stale: false,
        }}
        history={[{ ts: Date.now(), cpuPercent: 31.5, ramPercent: 62.0 }]}
        systemInfo={null}
        services={[]}
        logs={[]}
        isTelemetryStale={false}
        actionBusy={false}
        isDesktopRuntime={true}
        uptimeSeconds={42}
        onStart={vi.fn().mockResolvedValue(undefined)}
        onStop={vi.fn().mockResolvedValue(undefined)}
        onRestart={vi.fn().mockResolvedValue(undefined)}
        onRefreshLogs={vi.fn().mockResolvedValue(undefined)}
        onBuildReportJson={() => "{}"}
      />,
    );

    expect(screen.getByTestId("backend-diagnostic-error")).toBeTruthy();
    expect(screen.getByText("PORT_OCCUPIED")).toBeTruthy();
    expect(screen.getByText("31.5%")).toBeTruthy();
    expect(screen.getByText("62.0%")).toBeTruthy();
    expect(screen.getByText("NOT_MONITORED")).toBeTruthy();
  });
});

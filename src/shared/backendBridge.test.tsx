import { useBackendStore, bumpHardwareSessionGeneration } from "@/stores/useBackendStore";
import { hardwareService } from "@/services/hardwareService";
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import {
  BackendBridgeSnapshotSchema,
  buildSanitizedDiagnosticsReport,
  createDisconnectedSnapshot,
  parseTelemetryPacket,
  ProfileSelectRequestSchema,
  ResourcePolicyUpdateRequestSchema,
  ResourceStatusResponseSchema,
  ResourceStreamSummarySchema,
} from "./backendBridge";
import { ResourcesPage } from "@/pages/ResourcesPage";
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
        version: "0.7.1",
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
        backendVersion: "0.7.1",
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
          gpu: {
            status: "NOT_MONITORED",
            reason: "Monitoramento de GPU não habilitado nesta fase.",
          },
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

  it("valida estrutura e tipos do payload hardware no TelemetryPacket e rejeita tipos incorretos", () => {
    const validHardware = {
      contract_version: "0.7.1",
      timestamp: "2026-12-07T10:00:00Z",
      sample_sequence: 7,
      sample_age_seconds: 0.04,
      is_stale: false,
      cpu: {
        usage_percent: 18.4,
        current_freq_mhz: 3500,
        temperature_celsius: 52.0,
        temperature_state: "AVAILABLE",
      },
      gpus: [
        {
          adapter_id: "gpu-0",
          name: "NVIDIA RTX 4070",
          vendor: "NVIDIA",
          adapter_type: "dedicated",
          provider: "pynvml",
          state: "AVAILABLE",
          state_reason: null,
          vram_total_mb: 12288,
          vram_used_mb: 1024,
          vram_usage_percent: 8.3,
          gpu_utilization_percent: 12,
          temperature_celsius: 44,
          power_watts: 35,
          throttling: false,
          throttle_reasons: [],
        },
      ],
      primary_gpu_id: "gpu-0",
      ram: {
        total_mb: 32768,
        used_mb: 12288,
        usage_percent: 37.5,
        memory_pressure: "low",
        nexa_processes: {
          python_backend_rss_mb: 95.2,
          rust_host_rss_mb: 24.0,
          webview_rss_mb: 110.5,
          nexa_aggregate_rss_mb: 229.7,
        },
      },
      storage: {
        volumes: [
          { volume_id: "c", mountpoint: "C:\\", total_gb: 950, used_gb: 400, free_gb: 550 },
        ],
        io_state: "AVAILABLE",
      },
      thermal: {
        is_stale: false,
        throttling_detected: false,
        sensors: [
          {
            sensor_id: "cpu-pkg",
            label: "CPU Package",
            component: "cpu",
            state: "AVAILABLE",
            temperature_celsius: 52.0,
            provider: "psutil",
            reason: null,
          },
        ],
      },
      power: {
        state: "AVAILABLE",
        on_ac_power: true,
        battery_present: false,
        battery_percent: null,
        power_plan: "High performance",
      },
      profile: {
        tier: "High",
        ram_total_gb: 32,
        dedicated_vram_gb: 12,
        primary_gpu_name: "NVIDIA RTX 4070",
        bottlenecks: [],
        guidance: "Adequado para cargas locais.",
        advisory_only: true,
      },
    };

    const validPacket = {
      type: "telemetry",
      timestamp: "2026-12-07T10:00:00Z",
      health: {
        status: "ok",
        version: "0.7.1",
        uptime_seconds: 12,
        monitoring_enabled: true,
        stale: false,
      },
      metrics: null,
      hardware: validHardware,
    };

    const accepted = parseTelemetryPacket(validPacket);
    expect(accepted?.hardware?.sample_sequence).toBe(7);
    expect(accepted?.hardware?.primary_gpu_id).toBe("gpu-0");

    const invalidMutations: Array<(hw: Record<string, unknown>) => void> = [
      (hw) => {
        (hw["cpu"] as Record<string, unknown>)["usage_percent"] = "alto";
      },
      (hw) => {
        hw["gpus"] = "invalido";
      },
      (hw) => {
        (hw["ram"] as Record<string, unknown>)["total_mb"] = "32GB";
      },
      (hw) => {
        (hw["storage"] as Record<string, unknown>)["volumes"] = 123;
      },
      (hw) => {
        (hw["thermal"] as Record<string, unknown>)["is_stale"] = "nao";
      },
      (hw) => {
        (hw["power"] as Record<string, unknown>)["on_ac_power"] = 1;
      },
      (hw) => {
        hw["sample_sequence"] = 0;
      },
      (hw) => {
        hw["contract_version"] = "";
      },
    ];

    for (const mutate of invalidMutations) {
      const cloned = JSON.parse(JSON.stringify(validHardware)) as Record<string, unknown>;
      mutate(cloned);
      expect(parseTelemetryPacket({ ...validPacket, hardware: cloned })).toBeNull();
    }
  });

  it("atualiza hardwareMetrics via WebSocket sem polling HTTP e descarta respostas atrasadas de sessao antiga", async () => {
    const getMetricsSpy = vi.spyOn(hardwareService, "getMetrics");
    const getInfoSpy = vi.spyOn(hardwareService, "getInfo");
    const getCapsSpy = vi.spyOn(hardwareService, "getCapabilities");

    (window as unknown as Record<string, unknown>)["__TAURI_INTERNALS__"] = {};
    bumpHardwareSessionGeneration(true);
    useBackendStore.setState((s) => ({
      snapshot: { ...s.snapshot, state: "CONNECTED", instanceId: "sess-1", managedPid: 1001 },
      hardwareInfo: {
        contract_version: "0.7.1",
        revision: 1,
        is_stale: false,
        stale_reason: null,
        discovered_at: "2026-12-07T10:00:00Z",
        cpu: {
          vendor: "AMD",
          model: "Ryzen 7",
          architecture: "x86_64",
          physical_cores: 8,
          logical_cores: 16,
          max_freq_mhz: 4500,
        },
        gpus: [],
        primary_gpu_id: null,
        ram_total_mb: 32768,
        cuda: {
          state: "UNAVAILABLE",
          nvidia_gpu_detected: false,
          driver_version: null,
          nvml_operational: false,
          cuda_driver_compatible: false,
          cuda_driver_version: null,
          compute_capability: null,
          cuda_toolkit_installed: false,
          inference_runtime_available: false,
          validation_note: "CPU only",
        },
        profile: {
          tier: "Balanced",
          ram_total_gb: 32,
          dedicated_vram_gb: null,
          primary_gpu_name: null,
          bottlenecks: [],
          guidance: "CPU",
          advisory_only: true,
        },
      },
    }));

    const wsHw = {
      contract_version: "0.7.1",
      timestamp: "2026-12-07T10:00:01Z",
      sample_sequence: 42,
      sample_age_seconds: 0.02,
      is_stale: false,
      cpu: {
        usage_percent: 25.0,
        current_freq_mhz: 3800,
        temperature_celsius: 50.0,
        temperature_state: "AVAILABLE" as const,
      },
      gpus: [],
      primary_gpu_id: null,
      ram: {
        total_mb: 32768,
        used_mb: 10240,
        usage_percent: 31.25,
        memory_pressure: "low" as const,
        nexa_processes: {
          python_backend_rss_mb: 90,
          rust_host_rss_mb: 25,
          webview_rss_mb: 100,
          nexa_aggregate_rss_mb: 215,
        },
      },
      thermal: { is_stale: false, throttling_detected: false, sensors: [] },
      power: {
        state: "AVAILABLE" as const,
        on_ac_power: true,
        battery_present: false,
        battery_percent: null,
        power_plan: null,
      },
      profile: {
        tier: "Balanced" as const,
        ram_total_gb: 32,
        dedicated_vram_gb: null,
        primary_gpu_name: null,
        bottlenecks: [],
        guidance: "OK",
        advisory_only: true,
      },
    };

    useBackendStore.getState().appendTelemetryPacket({
      type: "telemetry",
      timestamp: "2026-12-07T10:00:01Z",
      health: {
        status: "ok",
        version: "0.7.1",
        uptime_seconds: 5,
        monitoring_enabled: true,
        stale: false,
      },
      metrics: null,
      hardware: wsHw,
    });

    expect(useBackendStore.getState().hardwareMetrics?.sample_sequence).toBe(42);
    expect(getMetricsSpy).not.toHaveBeenCalled();

    // Simula resposta HTTP atrasada de uma sessao anterior sendo descartada apos mudanca de sessao
    bumpHardwareSessionGeneration(true);
    let resolveStaleInfo!: (val: unknown) => void;
    getInfoSpy.mockReturnValueOnce(
      new Promise((res) => {
        resolveStaleInfo = res;
      }) as never,
    );
    getCapsSpy.mockResolvedValueOnce({
      contract_version: "0.7.1",
      revision: 1,
      is_stale: false,
      stale_reason: null,
      updated_at: "2026-12-07T10:00:02Z",
      summary_by_state: {},
      capabilities: [],
    });
    getMetricsSpy.mockResolvedValueOnce(wsHw);

    const pendingSync = useBackendStore.getState().refreshHardwareStatic();
    // Nova sessao inicia antes da resposta anterior chegar
    bumpHardwareSessionGeneration(true);
    resolveStaleInfo(useBackendStore.getState().hardwareInfo);
    await pendingSync;

    expect(useBackendStore.getState().hardwareMetrics).toBeNull();
    delete (window as unknown as Record<string, unknown>)["__TAURI_INTERNALS__"];
    vi.restoreAllMocks();
  });
});

describe("Fase 06.2 — contratos de recursos (Zod) e store", () => {
  const validScheduler = {
    lifecycle_state: "RUNNING",
    max_queue_size: 20,
    max_concurrency: 4,
    max_p0_concurrency: 2,
    queued_tasks: 0,
    running_tasks: 0,
    active_p0_tasks: 0,
    completed_tasks: 5,
    cancelled_tasks: 0,
    rejected_backpressure_tasks: 0,
    admission_denied_tasks: 0,
    timed_out_tasks: 0,
    reserved_ram_mb: 0,
    reserved_vram_mb: 0,
    last_admission_reason: null,
    queue_by_priority: {},
    accepting_optional_workloads: true,
  };

  const validSummary = {
    contract_version: "0.7.1",
    operational_state: "NORMAL",
    selection_mode: "Automatic",
    hardware_tier: "Balanced",
    requested_profile: "Balanced",
    effective_profile: "Balanced",
    target_fps: 30,
    processing_resolution: "720p",
    allowed_workers: 2,
    optional_workloads_paused: false,
    cpu_moving_average_percent: 10,
    cpu_pressure: "Normal",
    ram_available_mb: 8000,
    nexa_ram_budget_mb: 4000,
    ram_pressure: "low",
    vram_available: true,
    vram_free_mb: 6000,
    nexa_vram_budget_mb: 4000,
    vram_pressure: "Normal",
    thermal_state: "Normal",
    highest_temp_celsius: 55,
    power_mode: "ac_full",
    session_id: "inst-res-1",
    evaluation_sequence: 3,
    is_stale: false,
    restriction_reasons: [],
    recent_decisions: [],
    budget: null,
    scheduler: validScheduler,
  };

  it("aceita resumo de recursos válido e rejeita tipos, enums, campos ausentes e versão errada", () => {
    expect(ResourceStreamSummarySchema.safeParse(validSummary).success).toBe(true);

    const wrongType = { ...validSummary, target_fps: "trinta" };
    expect(ResourceStreamSummarySchema.safeParse(wrongType).success).toBe(false);

    const badEnum = { ...validSummary, operational_state: "WEIRD" };
    expect(ResourceStreamSummarySchema.safeParse(badEnum).success).toBe(false);

    const badRam = { ...validSummary, ram_pressure: "extrema" };
    expect(ResourceStreamSummarySchema.safeParse(badRam).success).toBe(false);

    const missing = { ...validSummary } as Record<string, unknown>;
    delete missing["effective_profile"];
    expect(ResourceStreamSummarySchema.safeParse(missing).success).toBe(false);

    const oldVersion = { ...validSummary, contract_version: "0.6.1" };
    expect(ResourceStreamSummarySchema.safeParse(oldVersion).success).toBe(false);

    const badScheduler = {
      ...validSummary,
      scheduler: { ...validScheduler, lifecycle_state: "VOANDO" },
    };
    expect(ResourceStreamSummarySchema.safeParse(badScheduler).success).toBe(false);
  });

  it("valida corpos de POST de perfil e políticas com intervalos do Pydantic", () => {
    expect(ProfileSelectRequestSchema.safeParse({ mode: "Automatic" }).success).toBe(true);
    expect(ProfileSelectRequestSchema.safeParse({ mode: "Manual", profile: "Low" }).success).toBe(
      true,
    );
    expect(ProfileSelectRequestSchema.safeParse({ mode: "Manual" }).success).toBe(false);
    expect(ProfileSelectRequestSchema.safeParse({ mode: "Forcibly", profile: "Low" }).success).toBe(
      false,
    );
    expect(ProfileSelectRequestSchema.safeParse({ mode: "Manual", profile: "Turbo" }).success).toBe(
      false,
    );

    expect(
      ResourcePolicyUpdateRequestSchema.safeParse({ windows_ram_reserve_mb: 2048 }).success,
    ).toBe(true);
    expect(
      ResourcePolicyUpdateRequestSchema.safeParse({ windows_ram_reserve_mb: 100 }).success,
    ).toBe(false);
    expect(
      ResourcePolicyUpdateRequestSchema.safeParse({ windows_ram_reserve_mb: 40000 }).success,
    ).toBe(false);
    expect(ResourcePolicyUpdateRequestSchema.safeParse({ vram_reserve_mb: 64 }).success).toBe(
      false,
    );
    expect(ResourcePolicyUpdateRequestSchema.safeParse({}).success).toBe(true);
  });

  it("valida ResourceStatusResponse completo e rejeita versão divergente", () => {
    const validStatus = {
      contract_version: "0.7.1",
      timestamp: "2026-12-07T10:00:00Z",
      operational_state: "NORMAL",
      selection_mode: "Automatic",
      hardware_tier: "Balanced",
      requested_profile: "Balanced",
      recommended_profile: "Balanced",
      effective_profile: "Balanced",
      target_fps: 30,
      processing_resolution: "720p",
      allowed_workers: 2,
      optional_workloads_paused: false,
      restriction_reasons: [],
      cpu_pressure: "Normal",
      ram_pressure: "low",
      vram_pressure: "Normal",
      thermal: {
        state: "Normal",
        reliable_sensors_count: 1,
        highest_celsius: 55,
        highest_component: "CPU Package",
        throttling_detected: false,
        is_stale: false,
        recommended_action: "Manter perfil",
        reason: "Temperaturas normais",
      },
      power: {
        mode: "ac_full",
        on_ac_power: true,
        battery_present: false,
        battery_percent: null,
        power_plan: "High performance",
        profile_cap: "Extreme",
        suspend_optional_recommended: false,
        reason: "Alimentação AC",
      },
      scheduler: validScheduler,
      last_evaluation_duration_ms: 1.2,
      evaluation_count: 3,
    };
    expect(ResourceStatusResponseSchema.safeParse(validStatus).success).toBe(true);
    expect(
      ResourceStatusResponseSchema.safeParse({ ...validStatus, contract_version: "0.6.0" }).success,
    ).toBe(false);
  });

  it("applyResourceTelemetry mescla status, só substitui orçamento completo e descarta sessão anterior", () => {
    const store = useBackendStore;
    const baseStatus = {
      contract_version: "0.7.1",
      timestamp: "2026-12-07T10:00:00Z",
      operational_state: "NORMAL",
      selection_mode: "Automatic",
      hardware_tier: "Balanced",
      requested_profile: "Balanced",
      recommended_profile: "Balanced",
      effective_profile: "Balanced",
      target_fps: 30,
      processing_resolution: "720p",
      allowed_workers: 2,
      optional_workloads_paused: false,
      restriction_reasons: [],
      cpu_pressure: "Normal",
      ram_pressure: "low",
      vram_pressure: "Normal",
      thermal: {
        state: "Normal",
        reliable_sensors_count: 1,
        highest_celsius: 55,
        highest_component: "CPU",
        throttling_detected: false,
        is_stale: false,
        recommended_action: "Manter",
        reason: "ok",
      },
      power: {
        mode: "ac_full",
        on_ac_power: true,
        battery_present: false,
        battery_percent: null,
        power_plan: null,
        profile_cap: "Extreme",
        suspend_optional_recommended: false,
        reason: "ok",
      },
      scheduler: validScheduler,
      last_evaluation_duration_ms: 1.0,
      evaluation_count: 2,
    };
    const baseBudget = {
      contract_version: "0.7.1",
      timestamp: "2026-12-07T10:00:00Z",
      operational_state: "NORMAL",
      effective_profile: "Balanced",
      cpu: {
        logical_cores: 16,
        physical_cores: 8,
        instant_usage_percent: 10,
        moving_average_percent: 10,
        process_usage_percent: 5,
        pressure: "Normal",
        recommended_max_workers: 2,
        throttle_non_essential: false,
        reason: "ok",
      },
      ram: {
        total_mb: 32768,
        os_available_mb: 16000,
        used_total_mb: 12000,
        nexa_rss_mb: 95,
        windows_reserve_mb: 2048,
        nexa_additional_budget_mb: 4000,
        allocated_internal_mb: 0,
        remaining_internal_budget_mb: 4000,
        usage_percent: 37.5,
        pressure: "low",
        can_allocate_heavy: true,
        reason: "ok",
      },
      vram: {
        available: true,
        provider: "pynvml",
        adapter_name: "RTX 4070",
        total_dedicated_mb: 12288,
        used_mb: 1024,
        free_mb: 6000,
        reserve_mb: 512,
        nexa_additional_budget_mb: 4000,
        allocated_internal_mb: 0,
        remaining_internal_budget_mb: 4000,
        pressure: "Normal",
        recommended_behavior: "full",
        conservative_policy_active: false,
        reason: "ok",
      },
      target_fps: 30,
      processing_resolution: "720p",
      allowed_workers: 2,
      optional_workloads_paused: false,
    };

    store.setState({
      resourceSessionId: null,
      resourceTelemetry: null,
      lastResourceTelemetryAt: null,
      resourcesStatus: baseStatus as never,
      resourcesBudget: baseBudget as never,
      resourcesWorkloads: null,
      snapshot: { ...store.getState().snapshot, state: "CONNECTED", instanceId: "inst-res-1" },
      nowTick: Date.now(),
    });

    // Resumo sem budget: mescla status e mantém o orçamento HTTP.
    store.getState().applyResourceTelemetry({
      ...validSummary,
      effective_profile: "Low",
      evaluation_sequence: 4,
      budget: null,
      scheduler: null,
    } as never);
    let s = store.getState();
    expect(s.resourcesStatus?.effective_profile).toBe("Low");
    expect(s.resourcesStatus?.evaluation_count).toBe(4);
    expect(s.resourcesBudget).toBe(baseBudget);
    expect(s.resourceSessionId).toBe("inst-res-1");
    expect(s.isResourcesStale()).toBe(false);

    // Resumo de outra sessão: descartado por completo.
    store.getState().applyResourceTelemetry({
      ...validSummary,
      session_id: "inst-outra",
      effective_profile: "High",
    } as never);
    s = store.getState();
    expect(s.resourcesStatus?.effective_profile).toBe("Low");
    expect(s.resourceSessionId).toBe("inst-res-1");

    // Desconectado: marcado como desatualizado.
    store.setState({ snapshot: { ...store.getState().snapshot, state: "DISCONNECTED" } });
    expect(store.getState().isResourcesStale()).toBe(true);
  });

  it("ResourcesPage faz uma única carga inicial e nenhum polling com o tempo", async () => {
    vi.useFakeTimers();
    try {
      const refreshSpy = vi.fn().mockResolvedValue(undefined);
      useBackendStore.setState({
        resourcesStatus: null,
        resourcesBudget: null,
        resourcesProfiles: null,
        resourcesDecisions: null,
        resourcesWorkloads: null,
        resourcesPolicies: null,
        resourcesLoading: false,
        resourcesError: null,
        resourceTelemetry: null,
        resourceSessionId: null,
        lastResourceTelemetryAt: null,
        refreshResources: refreshSpy as never,
        snapshot: {
          ...useBackendStore.getState().snapshot,
          state: "DISCONNECTED",
          instanceId: null,
        },
      });

      render(<ResourcesPage />);
      await vi.runAllTimersAsync();
      expect(refreshSpy).toHaveBeenCalledTimes(1);

      await vi.advanceTimersByTimeAsync(180_000);
      expect(refreshSpy).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
});

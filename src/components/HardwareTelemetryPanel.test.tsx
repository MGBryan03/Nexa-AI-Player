import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { HardwareTelemetryPanel } from "./HardwareTelemetryPanel";
import { useHardwareTelemetry } from "@/hooks/useHardwareTelemetry";

const reloadAllMock = vi.fn();

const baseAvailableHookState = {
  info: {
    contract_version: "0.5.2",
    discovered_at: "2026-12-06T21:00:00Z",
    revision: 1,
    is_stale: false,
    stale_reason: null,
    cpu: {
      vendor: "GenuineIntel",
      model: "Intel Core i7-13700H",
      architecture: "x86_64",
      physical_cores: 14,
      logical_cores: 20,
      max_freq_mhz: 5000,
    },
    gpus: [
      {
        adapter_id: "nvidia:0",
        name: "NVIDIA GeForce RTX 4060",
        vendor: "NVIDIA",
        adapter_type: "dedicated" as const,
        driver_version: "560.94",
        dedicated_vram_mb: 8192,
        provider: "nvidia_nvml",
        state: "AVAILABLE" as const,
        state_reason: null,
        inference_candidate: true,
      },
    ],
    primary_gpu_id: "nvidia:0",
    ram_total_mb: 32768,
    storage_volumes: [
      {
        mount_point: "C:\\",
        media_type: "NVMe",
        total_gb: 953.0,
        used_gb: 412.5,
        free_gb: 540.5,
      },
    ],
    cuda: {
      state: "AVAILABLE" as const,
      nvidia_gpu_detected: true,
      driver_version: "560.94",
      nvml_operational: true,
      cuda_driver_compatible: true,
      cuda_driver_version: "12.6",
      compute_capability: "8.9",
      cuda_toolkit_installed: true,
      inference_runtime_available: true,
      validation_note: "Driver CUDA operacional.",
    },
    profile: {
      tier: "High" as const,
      ram_total_gb: 32,
      dedicated_vram_gb: 8,
      primary_gpu_name: "NVIDIA GeForce RTX 4060",
      bottlenecks: [],
      guidance: "Hardware apto para inferencia local acelerada por GPU.",
      advisory_only: true,
    },
  },
  metrics: {
    contract_version: "0.5.2",
    timestamp: "2026-12-06T21:00:02Z",
    sample_sequence: 12,
    sample_age_seconds: 0.2,
    is_stale: false,
    cpu: { usage_percent: 18.5, current_freq_mhz: 3600, temperature_celsius: 54, temperature_state: "AVAILABLE" as const },
    gpus: [
      {
        adapter_id: "nvidia:0",
        name: "NVIDIA GeForce RTX 4060",
        vendor: "NVIDIA",
        adapter_type: "dedicated" as const,
        provider: "nvidia_nvml",
        state: "AVAILABLE" as const,
        state_reason: null,
        vram_total_mb: 8192,
        vram_used_mb: 1024,
        vram_usage_percent: 12.5,
        gpu_utilization_percent: 9,
        temperature_celsius: 46,
        power_watts: 22.4,
        throttling: false,
        throttle_reasons: [],
      },
    ],
    primary_gpu_id: "nvidia:0",
    ram: {
      total_mb: 32768,
      used_mb: 9200,
      usage_percent: 28.1,
      memory_pressure: "low" as const,
      nexa_processes: {
        python_backend_rss_mb: 112.4,
        rust_host_rss_mb: 48.2,
        webview_rss_mb: 185.0,
        nexa_aggregate_rss_mb: 345.6,
      },
    },
    storage: {
      state: "AVAILABLE" as const,
      volumes: [
        {
          mount_point: "C:\\",
          media_type: "NVMe",
          total_gb: 953.0,
          used_gb: 412.5,
          free_gb: 540.5,
        },
      ],
    },
    thermal: {
      is_stale: false,
      throttling_detected: false,
      sensors: [
        {
          sensor_id: "gpu0_temp",
          label: "GPU Core",
          component: "gpu" as const,
          state: "AVAILABLE" as const,
          temperature_celsius: 46,
          provider: "nvidia_nvml",
          reason: null,
        },
      ],
    },
    power: {
      state: "AVAILABLE" as const,
      on_ac_power: true,
      battery_present: true,
      battery_percent: 100,
      power_plan: "Balanced",
    },
    profile: {
      tier: "High" as const,
      ram_total_gb: 32,
      dedicated_vram_gb: 8,
      primary_gpu_name: "NVIDIA GeForce RTX 4060",
      bottlenecks: [],
      guidance: "Hardware apto para inferencia local acelerada por GPU.",
      advisory_only: true,
    },
  },
  capabilities: {
    contract_version: "0.5.2",
    updated_at: "2026-12-06T21:00:00Z",
    revision: 1,
    is_stale: false,
    stale_reason: null,
    summary_by_state: { AVAILABLE: 1 },
    capabilities: [
      {
        capability_id: "gpu.cuda",
        category: "compute",
        display_name: "CUDA Runtime",
        state: "AVAILABLE" as const,
        provider: "nvidia_nvml",
        reason: null,
        last_checked_at: "2026-12-06T21:00:00Z",
        contract_version: "0.5.2",
      },
    ],
  },
  loading: false,
  refreshing: false,
  error: null,
  reloadAll: reloadAllMock,
};

vi.mock("@/hooks/useHardwareTelemetry", () => ({
  useHardwareTelemetry: vi.fn(),
}));

describe("HardwareTelemetryPanel", () => {
  beforeEach(() => {
    reloadAllMock.mockReset();
    vi.mocked(useHardwareTelemetry).mockImplementation((enabled = true) =>
      enabled
        ? baseAvailableHookState
        : {
            info: null,
            metrics: null,
            capabilities: null,
            loading: false,
            refreshing: false,
            error: null,
            reloadAll: reloadAllMock,
          },
    );
  });

  it("exibe aviso quando backend esta desconectado", () => {
    render(<HardwareTelemetryPanel backendConnected={false} />);
    expect(screen.getByText(/Conecte o backend local/i)).toBeTruthy();
  });

  it("exibe perfil, CPU, RAM, GPU com capacidade de VRAM, armazenamento, CUDA e capacidades quando AVAILABLE", () => {
    render(<HardwareTelemetryPanel backendConnected={true} />);
    expect(screen.getByText(/Perfil Preliminar: High/i)).toBeTruthy();
    expect(screen.getByText(/Intel Core i7-13700H/i)).toBeTruthy();
    expect(screen.getByText(/NVIDIA GeForce RTX 4060/i)).toBeTruthy();
    expect(screen.getByText(/Cap\. VRAM: 8\.0 GB \(8192 MB\)/i)).toBeTruthy();
    expect(screen.getByText(/412\.5 \/ 953\.0 GB \(540\.5 GB livres\)/i)).toBeTruthy();
    expect(screen.getByText(/CUDA Runtime/i)).toBeTruthy();
    expect(screen.getByText(/345\.6 MB/i)).toBeTruthy();
  });

  it("exibe estados UNAVAILABLE e modo degradado sem inventar valores", () => {
    vi.mocked(useHardwareTelemetry).mockReturnValue({
      ...baseAvailableHookState,
      info: {
        ...baseAvailableHookState.info,
        is_stale: true,
        stale_reason: "WMI respondeu parcialmente",
        gpus: [
          {
            adapter_id: "igpu:0",
            name: "Intel Iris Xe Graphics",
            vendor: "Intel",
            adapter_type: "integrated",
            driver_version: "31.0.101",
            dedicated_vram_mb: null,
            provider: "windows_wmi",
            state: "UNAVAILABLE",
            state_reason: "Driver WMI nao expoe VRAM dedicada nem sensores dinamicos.",
            inference_candidate: false,
          },
        ],
      },
      metrics: {
        ...baseAvailableHookState.metrics,
        cpu: { usage_percent: 12.0, current_freq_mhz: null, temperature_celsius: null, temperature_state: "UNAVAILABLE" },
        gpus: [],
        thermal: {
          is_stale: false,
          throttling_detected: null,
          sensors: [
            {
              sensor_id: "acpi_tz0",
              label: "Zona Termica ACPI",
              component: "system",
              state: "UNAVAILABLE",
              temperature_celsius: null,
              provider: "windows_wmi",
              reason: "Firmware bloqueou leitura termica",
            },
          ],
        },
      },
    });

    render(<HardwareTelemetryPanel backendConnected={true} />);
    expect(screen.getByText(/Inventário anterior preservado em modo degradado/i)).toBeTruthy();
    expect(screen.getByText(/Intel Iris Xe Graphics/i)).toBeTruthy();
    expect(screen.getByText(/Driver WMI nao expoe VRAM dedicada/i)).toBeTruthy();
    expect(screen.getByText(/Indisponível \(driver OEM\)/i)).toBeTruthy();
    expect(screen.getAllByText(/Indisponível no driver/i).length).toBeGreaterThan(0);
  });

  it("aciona reloadAll ao clicar no botao Atualizar inventario e exibe erro se ocorrer", () => {
    vi.mocked(useHardwareTelemetry).mockReturnValue({
      ...baseAvailableHookState,
      error: "[HTTP_503] Falha temporaria ao sondar hardware.",
    });

    render(<HardwareTelemetryPanel backendConnected={true} />);
    expect(screen.getByText(/HTTP_503/i)).toBeTruthy();

    const refreshBtn = screen.getByRole("button", { name: /Atualizar inventário/i });
    fireEvent.click(refreshBtn);
    expect(reloadAllMock).toHaveBeenCalledTimes(1);
  });
});

import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { HardwareTelemetryPanel } from "./HardwareTelemetryPanel";

vi.mock("@/hooks/useHardwareTelemetry", () => ({
  useHardwareTelemetry: vi.fn((enabled: boolean) =>
    enabled
      ? {
          info: {
            contract_version: "0.5.2",
            discovered_at: "2026-12-06T21:00:00Z", revision: 1, is_stale: false, stale_reason: null,
            cpu: {
              vendor: "GenuineIntel",
              model: "Intel Core i7",
              architecture: "x86_64",
              physical_cores: 8,
              logical_cores: 16,
              max_freq_mhz: 4800,
            },
            gpus: [
              {
                adapter_id: "nvidia:0",
                name: "NVIDIA GeForce RTX 4060",
                vendor: "NVIDIA",
                adapter_type: "dedicated",
                driver_version: "560.94",
                dedicated_vram_mb: 8192,
                provider: "nvidia_nvml",
                state: "AVAILABLE",
                state_reason: null,
                inference_candidate: true,
              },
            ],
            primary_gpu_id: "nvidia:0",
            ram_total_mb: 32768,
            cuda: {
              state: "AVAILABLE",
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
              tier: "High",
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
            cpu: { usage_percent: 18.5, current_freq_mhz: 3600, temperature_celsius: 54, temperature_state: "AVAILABLE" },
            gpus: [
              {
                adapter_id: "nvidia:0",
                name: "NVIDIA GeForce RTX 4060",
                vendor: "NVIDIA",
                adapter_type: "dedicated",
                provider: "nvidia_nvml",
                state: "AVAILABLE",
                state_reason: null,
                vram_total_mb: 8192,
                vram_used_mb: 1024,
                vram_usage_percent: 12.5,
                gpu_utilization_percent: 9,
                temperature_celsius: 46,
                power_watts: 22.4, throttling: false, throttle_reasons: [],
              },
            ],
            primary_gpu_id: "nvidia:0",
            ram: {
              total_mb: 32768,
              used_mb: 9200,
              usage_percent: 28.1,
              memory_pressure: "low",
              nexa_processes: {
                python_backend_rss_mb: 112.4,
                rust_host_rss_mb: 48.2,
                webview_rss_mb: 185.0,
                nexa_aggregate_rss_mb: 345.6,
              },
            },
            thermal: {
              is_stale: false,
              throttling_detected: false,
              sensors: [
                {
                  sensor_id: "gpu0_temp",
                  label: "GPU Core",
                  component: "gpu",
                  state: "AVAILABLE",
                  temperature_celsius: 46,
                  provider: "nvidia_nvml",
                  reason: null,
                },
              ],
            },
            power: {
              state: "AVAILABLE",
              on_ac_power: true,
              battery_present: true,
              battery_percent: 100,
              power_plan: "Balanced",
            },
            profile: {
              tier: "High",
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
            updated_at: "2026-12-06T21:00:00Z", revision: 1, is_stale: false, stale_reason: null,
            summary_by_state: { AVAILABLE: 1 },
            capabilities: [
              {
                capability_id: "gpu.cuda",
                category: "compute",
                display_name: "CUDA Runtime",
                state: "AVAILABLE",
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
          reloadAll: vi.fn(),
        }
      : {
          info: null,
          metrics: null,
          capabilities: null,
          loading: false,
          refreshing: false,
          error: null,
          reloadAll: vi.fn(),
        },
  ),
}));

describe("HardwareTelemetryPanel", () => {
  it("exibe aviso quando backend esta desconectado", () => {
    render(<HardwareTelemetryPanel backendConnected={false} />);
    expect(screen.getByText(/Conecte o backend local/i)).toBeTruthy();
  });

  it("exibe perfil, GPU, CUDA, sensores e capacidades quando conectado", () => {
    render(<HardwareTelemetryPanel backendConnected={true} />);
    expect(screen.getByText(/Perfil Preliminar: High/i)).toBeTruthy();
    expect(screen.getByText(/NVIDIA GeForce RTX 4060/i)).toBeTruthy();
    expect(screen.getByText(/CUDA Runtime/i)).toBeTruthy();
    expect(screen.getByText(/345.6 MB/i)).toBeTruthy();
  });
});

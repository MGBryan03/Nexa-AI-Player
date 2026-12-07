import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "@/shared/backendBridge";
import {
  HardwareCapabilitiesResponse,
  HardwareInfoResponse,
  HardwareMetricsResponse,
} from "./hardwareTypes";

async function fetchHardwareEndpoint<T>(endpoint: string): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error("Telemetria nativa de hardware disponivel apenas no runtime desktop Tauri.");
  }
  return await invoke<T>("backend_fetch", { endpoint });
}

export const hardwareService = {
  getInfo(): Promise<HardwareInfoResponse> {
    return fetchHardwareEndpoint<HardwareInfoResponse>("/api/v1/hardware/info");
  },
  getMetrics(): Promise<HardwareMetricsResponse> {
    return fetchHardwareEndpoint<HardwareMetricsResponse>("/api/v1/hardware/metrics");
  },
  getCapabilities(): Promise<HardwareCapabilitiesResponse> {
    return fetchHardwareEndpoint<HardwareCapabilitiesResponse>("/api/v1/hardware/capabilities");
  },
  async refreshInventory(): Promise<HardwareInfoResponse> {
    if (!isTauriRuntime()) {
      throw new Error("Telemetria nativa de hardware disponivel apenas no runtime desktop Tauri.");
    }
    return await invoke<HardwareInfoResponse>("backend_refresh_hardware");
  },
};
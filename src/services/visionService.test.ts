import { describe, expect, it, vi, beforeEach } from "vitest";
import { visionService, VisionUnavailableError, VisionContractError } from "./visionService";

const invokeMock = vi.fn();
const isTauriMock = vi.fn(() => true);

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));

vi.mock("@/shared/backendBridge", () => ({
  isTauriRuntime: () => isTauriMock(),
}));

const sampleConfig = {
  mode: "NATIVE_SPATIAL_ANALYZER" as const,
  target_fps: 10,
  confidence_threshold: 0.45,
  max_detections: 16,
  enable_motion_detection: true,
  roi: { x: 0, y: 0, width: 1, height: 1 },
  model_id: null,
  model_label: null,
};

const sampleStatus = {
  state: "RUNNING" as const,
  session_id: "vis-1",
  capture_session_id: "cap-1",
  state_reason: "Pipeline ativo.",
  config_requested: sampleConfig,
  config_effective: sampleConfig,
  resource_state: "NORMAL" as const,
  telemetry_unavailable: false,
  frames_analyzed: 4,
  frames_skipped: 0,
  average_latency_ms: 1.25,
  inference_fps: 10,
  allocated_bytes: 2097152,
  revision: 3,
};

describe("visionService", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    isTauriMock.mockReturnValue(true);
  });

  it("falha explicitamente fora do runtime Tauri", async () => {
    isTauriMock.mockReturnValue(false);
    await expect(visionService.getStatus()).rejects.toBeInstanceOf(VisionUnavailableError);
  });

  it("valida o status retornado por vision_start via Zod", async () => {
    invokeMock.mockResolvedValueOnce(sampleStatus);
    const res = await visionService.start(sampleConfig);
    expect(invokeMock).toHaveBeenCalledWith("vision_start", { config: sampleConfig });
    expect(res.session_id).toBe("vis-1");
    expect(res.state).toBe("RUNNING");
  });

  it("rejeita payload invalido com VisionContractError", async () => {
    invokeMock.mockResolvedValueOnce({ state: "INVALID_STATE" });
    await expect(visionService.getStatus()).rejects.toBeInstanceOf(VisionContractError);
  });

  it("comandos de recurso/config nunca invocam vision_start (Fase 08.4, item 10)", async () => {
    invokeMock.mockResolvedValue(sampleStatus);
    await visionService.resume();
    await visionService.updateConfig(sampleConfig);
    await visionService.applyResourceState("NORMAL");
    invokeMock.mockResolvedValue({ ok: true });
    await visionService.setResourceBudget({
      ram_bytes: null,
      vram_bytes: null,
      max_inference_fps: null,
    });
    await visionService.reportBackendUnavailable(false);
    expect(invokeMock).not.toHaveBeenCalledWith("vision_start", expect.anything());
    expect(invokeMock).toHaveBeenCalledWith("vision_resume", {});
    expect(invokeMock).toHaveBeenCalledWith("vision_update_config", { config: sampleConfig });
    expect(invokeMock).toHaveBeenCalledWith("vision_apply_resource_state", { state: "NORMAL" });
    expect(invokeMock).toHaveBeenCalledWith("vision_set_resource_budget", {
      ramBytes: null,
      vramBytes: null,
      maxInferenceFps: null,
    });
    expect(invokeMock).toHaveBeenCalledWith("vision_report_backend_unavailable", {
      unavailable: false,
    });
  });

  it("vision_start e o unico caminho de ativacao (Fase 08.4, item 10)", async () => {
    invokeMock.mockResolvedValueOnce(sampleStatus);
    const res = await visionService.start(sampleConfig);
    expect(invokeMock).toHaveBeenCalledWith("vision_start", { config: sampleConfig });
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(res.state).toBe("RUNNING");
  });
});

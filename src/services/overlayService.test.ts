import { describe, expect, it, vi, beforeEach } from "vitest";
import {
  overlayService,
  subscribeOverlayEvents,
  OverlayUnavailableError,
  OverlayContractError,
} from "./overlayService";
import { defaultOverlayConfig } from "@/types/overlay";

const invokeMock = vi.fn();
const isTauriMock = vi.fn(() => true);
const listenHandlers = new Map<string, (event: { payload: unknown }) => void>();
const listenMock = vi.fn(async (...args: unknown[]) => {
  const [name, handler] = args as [string, (event: { payload: unknown }) => void];
  listenHandlers.set(name, handler);
  return () => {
    listenHandlers.delete(name);
  };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

vi.mock("@/shared/backendBridge", () => ({
  isTauriRuntime: () => isTauriMock(),
}));

const sampleSession = {
  session_id: "ovl-1",
  generation: 1,
  window_id: "win-1",
  window_title: "Nexa Test Window",
  selection_generation: 2,
  capture_session_id: "cap-1",
  capture_session_generation: 1,
  geometry_revision: 1,
  config_revision: 1,
  created_at: "2026-12-09T10:00:00.000Z",
  state: "VISIBLE" as const,
};

const sampleStatus = {
  state: "VISIBLE" as const,
  session: sampleSession,
  config_requested: defaultOverlayConfig(),
  config_effective: defaultOverlayConfig(),
  geometry: null,
  visible: true,
  mode: "Informative" as const,
  resource_pressure: "NORMAL" as const,
  telemetry_unavailable: false,
  effective_update_hz: 2,
  state_reason: "ok",
  revision: 1,
};

const sampleSnapshot = {
  overlay_session_id: "ovl-1",
  generation: 1,
  sequence: 1,
  timestamp: "2026-12-09T10:00:00.000Z",
  source_status: "AVAILABLE" as const,
  capture_state: "CAPTURING" as const,
  resource_pressure: "NORMAL" as const,
  hardware: {
    cpu_name: "Intel Core i7-12700H",
    cpu_percent: 18,
    gpu_name: "NVIDIA GeForce RTX 3060",
    gpu_percent: 24,
    ram_percent: 80,
    ram_used_mb: 6400,
    ram_total_mb: 8000,
    vram_used_mb: 1200,
    vram_total_mb: 4000,
    cpu_temperature_celsius: 62,
    gpu_temperature_celsius: 58,
  },
  capture: {
    capture_fps: 30,
    processing_fps: 15,
    preview_fps: 10,
    capture_latency_ms: 2.3,
    processing_latency_ms: 1.1,
    frame_age_ms: 34,
    buffer_usage: 1,
    buffer_capacity: 3,
  },
  data_age_ms: 120,
  telemetry_stale: false,
  telemetry_available: true,
  warnings: [],
};

describe("overlayService", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    listenMock.mockClear();
    listenHandlers.clear();
    isTauriMock.mockReturnValue(true);
  });

  it("falha explicitamente fora do runtime Tauri — nunca simula sessão operacional", async () => {
    isTauriMock.mockReturnValue(false);
    await expect(overlayService.getCapabilities()).rejects.toBeInstanceOf(OverlayUnavailableError);
    await expect(overlayService.start("win-1", null, true, "ovl-adm-1")).rejects.toBeInstanceOf(
      OverlayUnavailableError,
    );
    await expect(overlayService.getStatus()).rejects.toBeInstanceOf(OverlayUnavailableError);
    await expect(overlayService.getSnapshot()).rejects.toBeInstanceOf(OverlayUnavailableError);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("start exige autorização explícita antes de qualquer IPC", async () => {
    await expect(overlayService.start("win-1", null, false, "ovl-adm-1")).rejects.toBeInstanceOf(
      OverlayContractError,
    );
    await expect(overlayService.start("", null, true, "ovl-adm-1")).rejects.toBeInstanceOf(OverlayContractError);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("start exige admission_id válido antes de qualquer IPC", async () => {
    // Fase 09.2 (§8): sem tentativa de admissão não há início — o
    // Admission ID vincula a concessão pré-sessão ao início.
    await expect(
      overlayService.start("win-1", null, true, undefined as unknown as string),
    ).rejects.toBeInstanceOf(OverlayContractError);
    await expect(overlayService.start("win-1", null, true, "")).rejects.toBeInstanceOf(
      OverlayContractError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("requestAdmission valida e cancela a tentativa", async () => {
    invokeMock.mockResolvedValueOnce({ admission_id: "ovl-adm-1", window_id: "win-1" });
    await expect(overlayService.requestAdmission("win-1", true)).resolves.toBe("ovl-adm-1");
    expect(invokeMock).toHaveBeenCalledWith("overlay_request_admission", {
      window_id: "win-1",
      authorized: true,
    });
    invokeMock.mockResolvedValueOnce({ ok: true, admission_id: "ovl-adm-1" });
    await expect(overlayService.cancelAdmission("ovl-adm-1")).resolves.toBeUndefined();
    expect(invokeMock).toHaveBeenCalledWith("overlay_cancel_admission", {
      admission_id: "ovl-adm-1",
    });
    await expect(overlayService.requestAdmission("win-1", false)).rejects.toBeInstanceOf(
      OverlayContractError,
    );
    await expect(overlayService.cancelAdmission("")).rejects.toBeInstanceOf(OverlayContractError);
  });

  it("setResourceBudget valida o resultado da concessão", async () => {
    invokeMock.mockResolvedValueOnce({ outcome: "applied", grant_state: "NEGOTIATED" });
    await expect(
      overlayService.setResourceBudget({ ram_bytes: 50 * 1024 * 1024, vram_bytes: 0 }),
    ).resolves.toEqual({ outcome: "applied", grant_state: "NEGOTIATED" });
    invokeMock.mockResolvedValueOnce({ outcome: "rejected", grant_state: "UNKNOWN" });
    await expect(
      overlayService.setResourceBudget({ ram_bytes: 50 * 1024 * 1024, vram_bytes: 0 }),
    ).resolves.toEqual({ outcome: "rejected", grant_state: "UNKNOWN" });
    invokeMock.mockResolvedValueOnce({ outcome: "invalid", grant_state: "UNKNOWN" });
    await expect(
      overlayService.setResourceBudget({ ram_bytes: 50 * 1024 * 1024, vram_bytes: 0 }),
    ).rejects.toBeInstanceOf(OverlayContractError);
    await expect(overlayService.setResourceBudget({ ram_bytes: -1, vram_bytes: 0 })).rejects.toBeInstanceOf(
      OverlayContractError,
    );
  });

  it("start com origem válida cria sessão via overlay_start", async () => {
    invokeMock.mockResolvedValueOnce(sampleSession);
    const res = await overlayService.start("win-1", null, true, "ovl-adm-1");
    expect(invokeMock).toHaveBeenCalledWith("overlay_start", {
      window_id: "win-1",
      config: null,
      authorized: true,
      admission_id: "ovl-adm-1",
    });
    expect(res.session_id).toBe("ovl-1");
    expect(res.window_id).toBe("win-1");
  });

  it("rejeita payload inválido do Rust com OverlayContractError", async () => {
    invokeMock.mockResolvedValueOnce({ state: "INVALID_STATE" });
    await expect(overlayService.getStatus()).rejects.toBeInstanceOf(OverlayContractError);
    invokeMock.mockResolvedValueOnce({ ...sampleSession, generation: -1 });
    await expect(overlayService.start("win-1", null, true, "ovl-adm-1")).rejects.toBeInstanceOf(
      OverlayContractError,
    );
  });

  it("updateConfig rejeita configuração inválida sem IPC (opacidade fora dos limites)", async () => {
    await expect(
      overlayService.updateConfig({ ...defaultOverlayConfig(), opacity: 150 }),
    ).rejects.toBeInstanceOf(OverlayContractError);
    await expect(
      overlayService.updateConfig({ ...defaultOverlayConfig(), visual_scale: 20 }),
    ).rejects.toBeInstanceOf(OverlayContractError);
    await expect(
      overlayService.updateConfig({ ...defaultOverlayConfig(), margin_px: -3 }),
    ).rejects.toBeInstanceOf(OverlayContractError);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("updateConfig válida envia overlay_update_config", async () => {
    const config = { ...defaultOverlayConfig(), opacity: 75 };
    invokeMock.mockResolvedValueOnce(config);
    const res = await overlayService.updateConfig(config);
    expect(invokeMock).toHaveBeenCalledWith("overlay_update_config", { config });
    expect(res.opacity).toBe(75);
  });

  it("show/hide/setMode/getSnapshot/getDiagnostics usam os comandos do PDF §19", async () => {
    invokeMock.mockResolvedValueOnce(sampleStatus);
    await overlayService.show();
    expect(invokeMock).toHaveBeenCalledWith("overlay_show", {});

    invokeMock.mockResolvedValueOnce({ ...sampleStatus, state: "HIDDEN", visible: false });
    await overlayService.hide();
    expect(invokeMock).toHaveBeenCalledWith("overlay_hide", {});

    invokeMock.mockResolvedValueOnce({
      ...sampleStatus,
      state: "INTERACTIVE",
      mode: "Interactive",
    });
    await overlayService.setMode("Interactive");
    expect(invokeMock).toHaveBeenCalledWith("overlay_set_mode", { mode: "Interactive" });

    invokeMock.mockResolvedValueOnce(sampleSnapshot);
    const snapshot = await overlayService.getSnapshot();
    expect(invokeMock).toHaveBeenCalledWith("overlay_get_snapshot", {});
    expect(snapshot.sequence).toBe(1);

    invokeMock.mockResolvedValueOnce({
      state: "VISIBLE",
      session: {
        session_id: "ovl-1",
        generation: 1,
        window_id: "win-1",
        window_title: "Nexa Test Window",
      },
      telemetry_available: true,
      telemetry_stale: false,
      snapshot_age_ms: 120,
      events_discarded: 0,
      last_error: null,
      monitors: [],
      scale_factor: 1,
      effective_update_hz: 2,
      revision: 1,
    });
    await overlayService.getDiagnostics();
    expect(invokeMock).toHaveBeenCalledWith("overlay_get_diagnostics", {});
  });

  it("setPosition valida a posição antes do IPC", async () => {
    await expect(
      overlayService.setPosition({ anchor: "top-left", margin_px: -1 }),
    ).rejects.toBeInstanceOf(OverlayContractError);
    expect(invokeMock).not.toHaveBeenCalled();

    const geometry = {
      x: 100,
      y: 50,
      width: 320,
      height: 200,
      physical_x: 100,
      physical_y: 50,
      physical_width: 320,
      physical_height: 200,
      scale_factor: 1,
      monitor_id: "monitor-0",
      monitor_name: "Principal",
      work_area: { x: 0, y: 0, width: 1920, height: 1040 },
      anchor: "top-left" as const,
      margin_px: 12,
      revision: 2,
      within_work_area: true,
    };
    invokeMock.mockResolvedValueOnce(geometry);
    const res = await overlayService.setPosition({ anchor: "top-left", margin_px: 12 });
    expect(invokeMock).toHaveBeenCalledWith("overlay_set_position", {
      position: { anchor: "top-left", margin_px: 12 },
    });
    expect(res.revision).toBe(2);
  });

  it("getAuthorizationIdentity devolve null sem sessão ativa (ausência = não autorizado)", async () => {
    invokeMock.mockResolvedValueOnce(null);
    await expect(overlayService.getAuthorizationIdentity()).resolves.toBeNull();
    expect(invokeMock).toHaveBeenCalledWith("overlay_get_authorization_identity", {});
  });

  it("getCapabilities informa indisponibilidade nativa sem simular sucesso", async () => {
    invokeMock.mockResolvedValueOnce({
      supported: false,
      reason: "Plataforma sem suporte a janela transparente.",
      multi_monitor: false,
      dpi_aware: false,
      transparent_window: false,
      max_update_hz: 0,
      vision_manager_enabled: false,
    });
    const caps = await overlayService.getCapabilities();
    expect(caps.supported).toBe(false);
    expect(caps.vision_manager_enabled).toBe(false);
  });

  it("nenhum comando do overlay toca o Vision Manager ou quadros de captura", async () => {
    invokeMock.mockResolvedValueOnce(sampleStatus);
    await overlayService.getStatus();
    invokeMock.mockResolvedValueOnce({
      requested: defaultOverlayConfig(),
      effective: defaultOverlayConfig(),
    });
    await overlayService.getConfig();
    invokeMock.mockResolvedValueOnce(sampleSnapshot);
    await overlayService.getSnapshot();
    for (const [command] of invokeMock.mock.calls) {
      expect(String(command)).toMatch(/^overlay_/);
    }
    expect(invokeMock).not.toHaveBeenCalledWith(
      expect.stringMatching(/vision|preview_frame|capture_/),
      expect.anything(),
    );
  });

  it("subscribeOverlayEvents registra os oito eventos e descarta payload inválido", async () => {
    const handler = vi.fn();
    const unsub = await subscribeOverlayEvents(handler);
    expect(listenMock).toHaveBeenCalledTimes(8);
    for (const name of [
      "overlay://state-changed",
      "overlay://snapshot-updated",
      "overlay://geometry-changed",
      "overlay://configuration-changed",
      "overlay://authorization-revoked",
      "overlay://resource-constrained",
      "overlay://session-ended",
      "overlay://error",
    ]) {
      expect(listenHandlers.has(name)).toBe(true);
    }

    listenHandlers.get("overlay://state-changed")?.({
      payload: {
        event: "state-changed",
        session_id: "ovl-1",
        generation: 1,
        revision: 1,
        state: "VISIBLE",
        reason: "ok",
        at: "2026-12-09T10:00:00Z",
      },
    });
    expect(handler).toHaveBeenCalledTimes(1);

    // Payload fora do contrato: descartado, sem quebrar a assinatura.
    listenHandlers.get("overlay://state-changed")?.({
      payload: { event: "state-changed", state: "INVALID" },
    });
    expect(handler).toHaveBeenCalledTimes(1);

    unsub();
    expect(listenHandlers.size).toBe(0);
  });

  it("subscribeOverlayEvents sem Tauri é no-op", async () => {
    isTauriMock.mockReturnValue(false);
    const unsub = await subscribeOverlayEvents(vi.fn());
    expect(listenMock).not.toHaveBeenCalled();
    expect(() => unsub()).not.toThrow();
  });

  it("falha no meio da assinatura remove os listeners já criados", async () => {
    listenMock.mockImplementationOnce(async () => () => {});
    listenMock.mockRejectedValueOnce(new Error("listen falhou"));
    await expect(subscribeOverlayEvents(vi.fn())).rejects.toThrow("listen falhou");
    // O primeiro listener foi removido na limpeza (map vazio).
    expect(listenHandlers.size).toBe(0);
  });
});

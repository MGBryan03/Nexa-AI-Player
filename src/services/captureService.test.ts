import { afterEach, describe, expect, it, vi } from "vitest";
import { captureService } from "@/services/captureService";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

function native() {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
}

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  invoke.mockReset();
});

const statusPayload = {
  contract_version: "0.8.0",
  state: "CAPTURING",
  session: {
    session_id: "cap-1",
    window_id: "w-100-111-0",
    window_title: "App",
    state: "CAPTURING",
    generation: 1,
    started_at: "2026-12-08T00:00:00Z",
    source_revision: 3,
  },
  config_requested: {
    profile: "balanced",
    target_fps: 30,
    max_width: 640,
    max_height: 640,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  },
  config_effective: {
    profile: "balanced",
    target_fps: 30,
    max_width: 640,
    max_height: 640,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  },
  resource_state: "NORMAL",
  manual_paused: false,
  revision: 5,
};

describe("captureService — IPC tipado da Fase 08", () => {
  it("não chama Rust quando executado no navegador", async () => {
    await expect(captureService.getCapabilities()).rejects.toThrow(/indisponível/);
    await expect(captureService.getStatus()).rejects.toThrow(/indisponível/);
    await expect(captureService.getPreviewFrame()).rejects.toThrow(/indisponível/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("exige autorização explícita antes de invocar o Rust", async () => {
    native();
    await expect(captureService.startCapture("w-100-111-0", null, false)).rejects.toThrow(
      /autorização explícita/,
    );
    expect(invoke).not.toHaveBeenCalled();
  });

  it("rejeita identificador vazio antes de invocar o Rust", async () => {
    native();
    await expect(captureService.startCapture("  ", null, true)).rejects.toThrow(/vazio/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("invoca capture_start com os parâmetros exatos e valida a resposta", async () => {
    native();
    invoke.mockResolvedValue(statusPayload.session);
    const session = await captureService.startCapture("w-100-111-0", null, true);
    expect(session.session_id).toBe("cap-1");
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      window_id: "w-100-111-0",
      config: null,
      authorized: true,
    });
  });

  it("rejeita payload nativo com versão divergente", async () => {
    native();
    invoke.mockResolvedValue({ ...statusPayload, contract_version: "0.7.2" });
    await expect(captureService.getStatus()).rejects.toThrow(/Resposta inválida/);
  });

  it("invoca capture_pause/capture_stop e valida a prévia", async () => {
    native();
    invoke.mockResolvedValueOnce(statusPayload.session);
    const paused = await captureService.pauseCapture();
    expect(paused.session_id).toBe("cap-1");
    expect(invoke).toHaveBeenCalledWith("capture_pause", {});

    invoke.mockResolvedValueOnce({ ok: true });
    await captureService.stopCapture();
    expect(invoke).toHaveBeenCalledWith("capture_stop", {});

    invoke.mockResolvedValueOnce(null);
    await expect(captureService.getPreviewFrame()).resolves.toBeNull();
    expect(invoke).toHaveBeenCalledWith("capture_get_preview_frame", {});
  });

  it("rejeita configuração inválida antes de invocar o Rust", async () => {
    native();
    await expect(
      captureService.updateConfig({
        profile: "balanced",
        target_fps: 0,
        max_width: 640,
        max_height: 640,
        max_buffers: 3,
        preserve_aspect_ratio: true,
      }),
    ).rejects.toThrow(/configuração inválida/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("preserva erros nativos tipados", async () => {
    native();
    invoke.mockRejectedValue({ code: "Unauthorized", message: "sem autorização" });
    await expect(captureService.startCapture("w-100-111-0", null, true)).rejects.toMatchObject({
      message: "sem autorização",
    });
  });
});

import { afterEach, describe, expect, it, vi } from "vitest";
import { windowService } from "@/services/windowService";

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

const listPayload = {
  contract_version: "0.8.0",
  revision: 2,
  timestamp: "2026-12-07T19:00:00Z",
  windows: [],
  total: 0,
  truncated: false,
};

describe("windowService — IPC tipado da Fase 07", () => {
  it("não chama Rust quando executado no navegador", async () => {
    await expect(windowService.listWindows()).rejects.toThrow(/indisponível/);
    await expect(windowService.getMonitors()).rejects.toThrow(/indisponível/);
    await expect(windowService.selectWindow("w-1-1-0")).rejects.toThrow(/indisponível/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("rejeita identificador vazio antes de invocar o Rust", async () => {
    native();
    await expect(windowService.selectWindow("  ")).rejects.toThrow(/vazio/);
    await expect(windowService.getGeometry("")).rejects.toThrow(/vazio/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("rejeita filtro inválido antes de invocar o Rust", async () => {
    native();
    await expect(windowService.listWindows({ visibility: "sideways" as never })).rejects.toThrow(
      /filtro inválido/,
    );
    expect(invoke).not.toHaveBeenCalled();
  });

  it("invoca window_list com o filtro e valida a resposta", async () => {
    native();
    invoke.mockResolvedValue(listPayload);
    const res = await windowService.listWindows({ query: "note", visibility: "visible" });
    expect(res.revision).toBe(2);
    expect(invoke).toHaveBeenCalledWith("window_list", {
      filter: { query: "note", visibility: "visible" },
    });
  });

  it("rejeita payload nativo com versão divergente sem simulação", async () => {
    native();
    invoke.mockResolvedValue({ ...listPayload, contract_version: "0.6.2" });
    await expect(windowService.listWindows()).rejects.toThrow(/Resposta inválida/);
  });

  it("invoca window_select/window_deselect e window_get_geometry", async () => {
    native();
    invoke.mockResolvedValueOnce({
      selection: {
        window_id: "w-100-111-0",
        state: "TRACKING",
        validated_at: "2026-12-07T19:00:00Z",
        revision: 4,
      },
      window: {
        window_id: "w-100-111-0",
        hwnd: 100,
        pid: 111,
        title: "Bloco de Notas",
        class_name: "Notepad",
        process_name: "notepad.exe",
        visible: true,
        minimized: false,
        maximized: false,
        focused: true,
        cloaked: false,
        window_bounds: {
          x: 0,
          y: 0,
          width: 800,
          height: 600,
          unit: "physical_px",
          coordinate_system: "screen",
        },
        client_bounds: {
          x: 0,
          y: 0,
          width: 800,
          height: 560,
          unit: "physical_px",
          coordinate_system: "client",
        },
        monitor_id: "mon-0",
        dpi: 96,
        scale_factor: 1,
        last_updated: "2026-12-07T19:00:00Z",
        availability: "AVAILABLE",
        identity: { hwnd: 100, pid: 111, process_start_time: 1, generation: 0 },
      },
      state: "TRACKING",
    });
    const selected = await windowService.selectWindow("w-100-111-0");
    expect(selected.state).toBe("TRACKING");
    expect(invoke).toHaveBeenCalledWith("window_select", { window_id: "w-100-111-0" });

    invoke.mockResolvedValueOnce({ ok: true });
    await windowService.deselectWindow();
    expect(invoke).toHaveBeenCalledWith("window_deselect", {});

    invoke.mockResolvedValueOnce({
      window_id: "w-100-111-0",
      window_bounds: {
        x: 10,
        y: 10,
        width: 800,
        height: 600,
        unit: "physical_px",
        coordinate_system: "screen",
      },
      client_bounds: {
        x: 0,
        y: 0,
        width: 800,
        height: 560,
        unit: "physical_px",
        coordinate_system: "client",
      },
      monitor_id: "mon-0",
      dpi: 96,
      scale_factor: 1,
    });
    const geo = await windowService.getGeometry("w-100-111-0");
    expect(geo.window_bounds.x).toBe(10);
  });

  it("preserva erros nativos tipados", async () => {
    native();
    invoke.mockRejectedValue({ code: "InvalidArgument", message: "HWND inválido" });
    await expect(windowService.selectWindow("w-0-0-0")).rejects.toMatchObject({
      message: "HWND inválido",
    });
  });
});

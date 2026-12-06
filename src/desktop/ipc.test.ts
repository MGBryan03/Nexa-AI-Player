import { afterEach, describe, expect, it, vi } from "vitest";
import { desktopIpc } from "./ipc";
import { diagnosticsSchema, windowActionSchema } from "./contracts";
const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
function native() {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
}
afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  invoke.mockReset();
});
describe("IPC desktop restrito", () => {
  it("não chama Rust quando executado no navegador", async () => {
    await expect(desktopIpc.diagnostics()).rejects.toMatchObject({ code: "UNAVAILABLE" });
    expect(invoke).not.toHaveBeenCalled();
  });
  it("rejeita dados nativos inválidos sem substituir por simulação", async () => {
    native();
    invoke.mockResolvedValue({ version: "0.2.0" });
    await expect(desktopIpc.diagnostics()).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
  });
  it("preserva erros nativos tipados de acesso a arquivos", async () => {
    native();
    invoke.mockRejectedValue({ code: "IO", message: "Diretório inacessível" });
    await expect(desktopIpc.readStorage()).rejects.toMatchObject({
      code: "IO",
      message: "Diretório inacessível",
    });
  });
  it("não permite caminhos arbitrários como chaves de armazenamento", () => {
    native();
    expect(() => desktopIpc.writeStorage("../../secret" as never, {})).toThrow();
    expect(invoke).not.toHaveBeenCalled();
  });
  it("somente permite ações conhecidas sobre a janela própria", () => {
    expect(windowActionSchema.safeParse("exec").success).toBe(false);
    expect(windowActionSchema.safeParse("minimize").success).toBe(true);
    expect(windowActionSchema.safeParse("maximize").success).toBe(true);
    expect(windowActionSchema.safeParse("restore").success).toBe(true);
    expect(windowActionSchema.safeParse("close").success).toBe(true);
  });
  it("aceita confirmação nativa antes de concluir uma gravação", async () => {
    native();
    invoke.mockResolvedValue({ ok: true });
    await expect(desktopIpc.writeStorage("agents", [])).resolves.toEqual({ ok: true });
    expect(invoke).toHaveBeenCalledWith("storage_write", { key: "agents", value: [] });
  });
  it("rejeita registros de agentes nativos inválidos", async () => {
    native();
    invoke.mockResolvedValue({ agents: [{ id: "a", state: "RUNNING" }] });
    await expect(desktopIpc.readStorage()).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
  });
  it("não aceita captura ou agentes como serviços implementados", () => {
    const serviceData = {
      version: "0.2.0",
      environment: "tauri",
      mode: "production",
      os: "windows",
      osVersion: null,
      architecture: "x86_64",
      dataDirectory: "C:/Nexa",
      process: { pid: 42, uptimeSeconds: 0 },
      state: "ready",
      directories: [],
      rememberWindow: false,
      checks: [],
      services: {
        diagnostics: true,
        storage: true,
        windowManagement: true,
        nativeCapture: true,
        hardwareMonitoring: false,
        pythonBackend: false,
        vision: false,
        simulation: false,
        agents: false,
      },
    };
    expect(diagnosticsSchema.safeParse(serviceData).success).toBe(false);
  });
});

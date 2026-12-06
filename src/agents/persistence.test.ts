import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/app-store";
import { transitionAgent } from "./machine";

const agent = (id: string) => ({
  id,
  name: `Agente ${id}`,
  strategy: "Balanceada" as const,
  state: "IDLE" as const,
});
describe("Regressões de segurança e persistência", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    useAppStore.setState({ agents: [], emergency: false, logs: [] });
  });
  it("cadastros concorrentes preservam ambos os agentes na memória e no disco", async () => {
    await Promise.all([
      useAppStore.getState().addAgent(agent("a")),
      useAppStore.getState().addAgent(agent("b")),
    ]);
    expect(useAppStore.getState().agents.map((a) => a.id)).toEqual(["a", "b"]);
    expect(JSON.parse(localStorage.getItem("nexa:agents") ?? "null")).toEqual(
      useAppStore.getState().agents,
    );
  });
  it("rejeita identificadores duplicados sem sobrescrever o registro", async () => {
    await useAppStore.getState().addAgent(agent("a"));
    await expect(useAppStore.getState().addAgent(agent("a"))).rejects.toThrow("duplicados");
    expect(useAppStore.getState().agents).toHaveLength(1);
  });
  it("falha ao cadastrar não anuncia sucesso nem modifica o estado", async () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("QuotaExceeded");
    });
    await expect(useAppStore.getState().addAgent(agent("a"))).rejects.toThrow("QuotaExceeded");
    expect(useAppStore.getState().agents).toEqual([]);
    expect(useAppStore.getState().logs).toEqual([]);
  });
  it("falha ao excluir preserva o agente", async () => {
    await useAppStore.getState().addAgent(agent("a"));
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("QuotaExceeded");
    });
    await expect(useAppStore.getState().removeAgent("a")).rejects.toThrow("QuotaExceeded");
    expect(useAppStore.getState().agents.map((a) => a.id)).toEqual(["a"]);
  });
  it("erro tardio não rebaixa EMERGENCY_STOP para ERROR", () => {
    expect(
      transitionAgent("EMERGENCY_STOP", "FAIL", { mode: "simulation", simulatorAvailable: true }),
    ).toBe("EMERGENCY_STOP");
  });
  it("logs no mesmo milissegundo têm identificadores distintos e ficam limitados a 200", () => {
    vi.spyOn(Date, "now").mockReturnValue(123);
    for (let i = 0; i < 205; i++) useAppStore.getState().log(`Evento ${i}`);
    const logs = useAppStore.getState().logs;
    expect(logs).toHaveLength(200);
    expect(logs[0]?.message).toBe("Evento 5");
    expect(new Set(logs.map((l) => l.id)).size).toBe(200);
  });
});

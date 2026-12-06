import { beforeEach, describe, expect, it } from "vitest";
import { agentStates, transitionAgent } from "./machine";
import { useAppStore } from "@/stores/app-store";
const simulation = { mode: "simulation" as const, simulatorAvailable: true };
describe("Segurança operacional", () => {
  beforeEach(() => {
    localStorage.clear();
    useAppStore.setState({ agents: [], emergency: false, hydrated: false, logs: [] });
  });
  it("inclui os oito estados operacionais", () =>
    expect(agentStates).toEqual([
      "IDLE",
      "INITIALIZING",
      "READY",
      "RUNNING",
      "PAUSED",
      "STOPPING",
      "ERROR",
      "EMERGENCY_STOP",
    ]));
  it("novo agente nunca inicia automaticamente", async () => {
    await useAppStore
      .getState()
      .addAgent({ id: "a", name: "Teste", strategy: "Balanceada", state: "RUNNING" });
    expect(useAppStore.getState().agents[0]?.state).toBe("IDLE");
  });
  it("execução fora do simulador é proibida", () =>
    expect(() =>
      transitionAgent("READY", "START", { mode: "observation", simulatorAvailable: true }),
    ).toThrow("restrita"));
  it("simulador indisponível bloqueia execução", () =>
    expect(() =>
      transitionAgent("READY", "START", { mode: "simulation", simulatorAvailable: false }),
    ).toThrow("restrita"));
  it("máquina valida o ciclo de execução no simulador", () => {
    let state = transitionAgent("IDLE", "INITIALIZE", simulation);
    state = transitionAgent(state, "READY", simulation);
    state = transitionAgent(state, "START", simulation);
    state = transitionAgent(state, "PAUSE", simulation);
    state = transitionAgent(state, "RESUME", simulation);
    state = transitionAgent(state, "STOP", simulation);
    expect(transitionAgent(state, "STOPPED", simulation)).toBe("IDLE");
  });
  it("emergência interrompe todos os estados", () => {
    for (const state of agentStates)
      expect(transitionAgent(state, "EMERGENCY", simulation)).toBe("EMERGENCY_STOP");
  });
  it("bloqueio centralizado atinge todos os agentes", async () => {
    await useAppStore
      .getState()
      .addAgent({ id: "a", name: "Teste", strategy: "Balanceada", state: "IDLE" });
    useAppStore.getState().emergencyStop();
    expect(useAppStore.getState().emergency).toBe(true);
    expect(useAppStore.getState().agents[0]?.state).toBe("EMERGENCY_STOP");
  });
  it("liberar emergência não executa agentes", async () => {
    await useAppStore
      .getState()
      .addAgent({ id: "a", name: "Teste", strategy: "Balanceada", state: "IDLE" });
    useAppStore.getState().emergencyStop();
    useAppStore.getState().resetEmergency();
    expect(useAppStore.getState().agents[0]?.state).toBe("IDLE");
  });
  it("recarregar nunca restaura RUNNING", () => {
    localStorage.setItem(
      "nexa:agents",
      JSON.stringify([{ id: "a", name: "Teste", strategy: "Balanceada", state: "RUNNING" }]),
    );
    useAppStore.getState().hydrate();
    expect(useAppStore.getState().agents[0]?.state).toBe("IDLE");
  });
});

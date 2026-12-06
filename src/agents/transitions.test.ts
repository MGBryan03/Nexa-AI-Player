import { describe, expect, it } from "vitest";
import { agentStates, transitionAgent, type AgentEvent, type OperationalMode } from "./machine";

const context = { mode: "simulation" as const, simulatorAvailable: true };
describe("Transições proibidas e bloqueios", () => {
  const allowed: Record<string, Partial<Record<AgentEvent, string>>> = {
    IDLE: { INITIALIZE: "INITIALIZING" },
    INITIALIZING: { READY: "READY", STOP: "STOPPING" },
    READY: { START: "RUNNING", STOP: "STOPPING" },
    RUNNING: { PAUSE: "PAUSED", STOP: "STOPPING" },
    PAUSED: { RESUME: "RUNNING", STOP: "STOPPING" },
    STOPPING: { STOPPED: "IDLE" },
    ERROR: { RESET: "IDLE" },
    EMERGENCY_STOP: { RESET: "IDLE" },
  };
  const events: AgentEvent[] = [
    "INITIALIZE",
    "READY",
    "START",
    "PAUSE",
    "RESUME",
    "STOP",
    "STOPPED",
    "RESET",
  ];
  for (const state of agentStates)
    it(`rejeita todos os atalhos de transição em ${state}`, () => {
      for (const event of events) {
        const next = allowed[state]?.[event];
        if (next) expect(transitionAgent(state, event, context)).toBe(next);
        else expect(() => transitionAgent(state, event, context)).toThrow("Transição inválida");
      }
    });
  for (const mode of [
    "observation",
    "recordings",
    "diagnostic",
    "training",
    "evaluation",
  ] satisfies OperationalMode[]) {
    it(`bloqueia START e RESUME em ${mode}`, () => {
      expect(() => transitionAgent("READY", "START", { mode, simulatorAvailable: true })).toThrow(
        "restrita",
      );
      expect(() => transitionAgent("PAUSED", "RESUME", { mode, simulatorAvailable: true })).toThrow(
        "restrita",
      );
    });
  }
  it("autonomia sem simulador não inicia nem retoma", () => {
    for (const [state, event] of [
      ["READY", "START"],
      ["PAUSED", "RESUME"],
    ] as const)
      expect(() =>
        transitionAgent(state, event, { mode: "autonomous", simulatorAvailable: false }),
      ).toThrow("restrita");
  });
});

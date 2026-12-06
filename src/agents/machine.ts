export const agentStates = [
  "IDLE",
  "INITIALIZING",
  "READY",
  "RUNNING",
  "PAUSED",
  "STOPPING",
  "ERROR",
  "EMERGENCY_STOP",
] as const;
export type AgentState = (typeof agentStates)[number];
export type OperationalMode =
  | "observation"
  | "recordings"
  | "diagnostic"
  | "simulation"
  | "training"
  | "evaluation"
  | "autonomous";
export type AgentEvent =
  | "INITIALIZE"
  | "READY"
  | "START"
  | "PAUSE"
  | "RESUME"
  | "STOP"
  | "STOPPED"
  | "FAIL"
  | "EMERGENCY"
  | "RESET";
export function transitionAgent(
  state: AgentState,
  event: AgentEvent,
  context: { mode: OperationalMode; simulatorAvailable: boolean },
): AgentState {
  if (event === "EMERGENCY") return "EMERGENCY_STOP";
  if (event === "FAIL") return state === "EMERGENCY_STOP" ? state : "ERROR";
  if (event === "RESET" && (state === "ERROR" || state === "EMERGENCY_STOP")) return "IDLE";
  if (
    (event === "START" || event === "RESUME") &&
    (!context.simulatorAvailable || !["simulation", "autonomous"].includes(context.mode))
  )
    throw new Error("Execução restrita ao simulador próprio disponível.");
  const transitions: Partial<Record<AgentState, Partial<Record<AgentEvent, AgentState>>>> = {
    IDLE: { INITIALIZE: "INITIALIZING" },
    INITIALIZING: { READY: "READY", STOP: "STOPPING" },
    READY: { START: "RUNNING", STOP: "STOPPING" },
    RUNNING: { PAUSE: "PAUSED", STOP: "STOPPING" },
    PAUSED: { RESUME: "RUNNING", STOP: "STOPPING" },
    STOPPING: { STOPPED: "IDLE" },
  };
  const next = transitions[state]?.[event];
  if (!next) throw new Error(`Transição inválida: ${state} → ${event}`);
  return next;
}

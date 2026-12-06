import { create } from "zustand";
import {
  performanceSchema,
  profiles,
  type PerformanceConfig,
  type ProfileId,
} from "@/core/performance";
import { transitionAgent, type AgentState } from "@/agents/machine";
import { readLocal, writeLocal } from "@/services/local-storage";
import { registrySchema } from "@/shared/registry-schema";

import { agentSchema, type Agent } from "@/agents/record";
const agentsSchema = registrySchema(agentSchema);
let agentWrites: Promise<void> = Promise.resolve();
let logId = 0;
function queueAgentWrite(operation: () => Promise<void>): Promise<void> {
  const pending = agentWrites.then(operation);
  agentWrites = pending.catch(() => {});
  return pending;
}
export { agentSchema, type Agent } from "@/agents/record";
export interface LogEvent {
  id: number;
  time: string;
  level: "INFO" | "WARN" | "ERROR";
  message: string;
  source: string;
}
interface AppState {
  collapsed: boolean;
  config: PerformanceConfig;
  agents: Agent[];
  emergency: boolean;
  hydrated: boolean;
  logs: LogEvent[];
  toggleSidebar(): void;
  hydrate(): void;
  setProfile(profile: ProfileId): Promise<void>;
  saveConfig(config: PerformanceConfig): Promise<void>;
  addAgent(agent: Agent): Promise<void>;
  removeAgent(id: string): Promise<void>;
  emergencyStop(): void;
  resetEmergency(): void;
  log(message: string, level?: LogEvent["level"], source?: string): void;
}
export const useAppStore = create<AppState>((set, get) => ({
  collapsed: false,
  config: profiles.equilibrado,
  agents: [],
  emergency: false,
  hydrated: false,
  logs: [],
  toggleSidebar: () => set((s) => ({ collapsed: !s.collapsed })),
  hydrate: () => {
    if (get().hydrated) return;
    const config = performanceSchema.safeParse(readLocal("performance"));
    const agents = agentsSchema.safeParse(readLocal("agents"));
    set({
      hydrated: true,
      config: config.success ? config.data : profiles.equilibrado,
      agents: agents.success ? agents.data.map((a) => ({ ...a, state: "IDLE" as AgentState })) : [],
    });
    get().log("Interface inicializada. Captura, visão e simulador indisponíveis.", "INFO", "core");
  },
  setProfile: (profile) => get().saveConfig({ ...profiles[profile] }),
  saveConfig: async (input) => {
    const config = performanceSchema.parse(input);
    await writeLocal("performance", config);
    set({ config });
    get().log(
      `Perfil ${config.profile} salvo localmente. Metas não representam medições.`,
      "INFO",
      "settings",
    );
  },
  addAgent: (input) =>
    queueAgentWrite(async () => {
      if (get().emergency)
        throw new Error("Libere a parada de emergência antes de cadastrar agentes.");
      const agent = agentSchema.parse({ ...input, state: "IDLE" });
      const agents = agentsSchema.parse([...get().agents, agent]);
      await writeLocal("agents", agents);
      set({
        agents: get().emergency ? agents.map((a) => ({ ...a, state: "EMERGENCY_STOP" })) : agents,
      });
      get().log(`Agente ${agent.name} cadastrado. Nenhuma execução iniciada.`, "INFO", "agents");
    }),
  removeAgent: (id) =>
    queueAgentWrite(async () => {
      const agents = get().agents.filter((a) => a.id !== id);
      await writeLocal("agents", agents);
      set({
        agents: get().emergency ? agents.map((a) => ({ ...a, state: "EMERGENCY_STOP" })) : agents,
      });
    }),
  emergencyStop: () => {
    set((s) => ({
      emergency: true,
      agents: s.agents.map((a) => ({
        ...a,
        state: transitionAgent(a.state, "EMERGENCY", {
          mode: "simulation",
          simulatorAvailable: false,
        }),
      })),
    }));
    get().log("Parada de emergência acionada. Execução bloqueada.", "WARN", "safety");
  },
  resetEmergency: () => {
    set((s) => ({ emergency: false, agents: s.agents.map((a) => ({ ...a, state: "IDLE" })) }));
    get().log("Bloqueio liberado. Agentes permanecem em IDLE.", "INFO", "safety");
  },
  log: (message, level = "INFO", source = "core") =>
    set((s) => ({
      logs: [
        ...s.logs,
        { id: ++logId, time: new Date().toLocaleTimeString("pt-BR"), level, message, source },
      ].slice(-200),
    })),
}));

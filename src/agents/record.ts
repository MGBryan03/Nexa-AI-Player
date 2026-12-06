import { z } from "zod";
import { agentStates } from "./machine";
export const agentSchema = z.object({
  id: z.string().min(1),
  name: z.string().trim().min(2).max(60),
  strategy: z.enum(["Exploração", "Defensiva", "Balanceada"]),
  state: z.enum(agentStates),
});
export type Agent = z.infer<typeof agentSchema>;

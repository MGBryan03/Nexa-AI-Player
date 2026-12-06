import { z } from "zod";
export const scenarioSchema = z.object({
  id: z.string().min(1),
  name: z.string().trim().min(2).max(60),
  episodes: z.number().int().min(1).max(100000),
  rewardGoal: z.number().min(-100).max(100),
  penaltyCollision: z.number().min(-100).max(0),
  seed: z.number().int().min(0).max(2147483647),
});
export type Scenario = z.infer<typeof scenarioSchema>;

import { z } from "zod";

export const profileIdSchema = z.enum(["economico", "equilibrado", "desempenho"]);
export type ProfileId = z.infer<typeof profileIdSchema>;
export const performanceSchema = z.object({
  profile: profileIdSchema,
  captureFps: z.number().int().min(1).max(60),
  inferenceWidth: z.number().int().min(128).max(1920),
  inferenceHeight: z.number().int().min(128).max(1920),
  telemetryHz: z.number().min(0.2).max(10),
  reducedEffects: z.boolean(),
  adaptive: z.boolean(),
  preferGpu: z.boolean(),
  ramLimitMb: z.number().int().min(512).max(4096),
  maxQueuedFrames: z.number().int().min(1).max(4),
});
export type PerformanceConfig = z.infer<typeof performanceSchema>;
export const profiles: Record<ProfileId, PerformanceConfig> = {
  economico: {
    profile: "economico",
    captureFps: 15,
    inferenceWidth: 416,
    inferenceHeight: 416,
    telemetryHz: 0.5,
    reducedEffects: true,
    adaptive: true,
    preferGpu: false,
    ramLimitMb: 1536,
    maxQueuedFrames: 1,
  },
  equilibrado: {
    profile: "equilibrado",
    captureFps: 30,
    inferenceWidth: 640,
    inferenceHeight: 640,
    telemetryHz: 1,
    reducedEffects: false,
    adaptive: true,
    preferGpu: true,
    ramLimitMb: 2048,
    maxQueuedFrames: 2,
  },
  desempenho: {
    profile: "desempenho",
    captureFps: 60,
    inferenceWidth: 640,
    inferenceHeight: 640,
    telemetryHz: 5,
    reducedEffects: false,
    adaptive: true,
    preferGpu: true,
    ramLimitMb: 3072,
    maxQueuedFrames: 2,
  },
};
export const profileLabels: Record<ProfileId, string> = {
  economico: "Econômico",
  equilibrado: "Equilibrado",
  desempenho: "Desempenho",
};

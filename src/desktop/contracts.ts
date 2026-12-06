import { z } from "zod";
import { performanceSchema } from "@/core/performance";
import { agentSchema } from "@/agents/record";
import { modelSchema } from "@/models/registry";
import { scenarioSchema } from "@/training/scenario";
import { preferencesSchema } from "@/settings/preferences";
import { registrySchema } from "@/shared/registry-schema";
export const storageKeySchema = z.enum([
  "performance",
  "preferences",
  "agents",
  "models",
  "scenarios",
]);
export type StorageKey = z.infer<typeof storageKeySchema>;
export const nativeErrorSchema = z.object({
  code: z.enum([
    "UNAVAILABLE",
    "INVALID_ARGUMENT",
    "IO",
    "INVALID_RESPONSE",
    "IPC",
    "SHUTTING_DOWN",
  ]),
  message: z.string(),
});
export type NativeErrorCode = z.infer<typeof nativeErrorSchema>["code"];
export class NativeError extends Error {
  constructor(
    public readonly code: NativeErrorCode,
    message: string,
  ) {
    super(message);
    this.name = "NativeError";
  }
}
export const servicesSchema = z.object({
  diagnostics: z.boolean(),
  storage: z.boolean(),
  windowManagement: z.boolean(),
  nativeCapture: z.literal(false),
  hardwareMonitoring: z.literal(false),
  pythonBackend: z.literal(false),
  vision: z.literal(false),
  simulation: z.literal(false),
  agents: z.literal(false),
});
export const diagnosticsSchema = z.object({
  version: z.string().min(1),
  environment: z.literal("tauri"),
  mode: z.enum(["development", "production"]),
  os: z.string().min(1),
  osVersion: z.string().nullable(),
  architecture: z.string().min(1),
  dataDirectory: z.string().min(1),
  process: z.object({ pid: z.number().int().positive(), uptimeSeconds: z.number().nonnegative() }),
  state: z.enum(["ready", "stopping"]),
  services: servicesSchema,
  directories: z.array(z.object({ name: z.string(), path: z.string(), accessible: z.boolean() })),
  rememberWindow: z.boolean(),
  checks: z.array(z.object({ name: z.string(), ok: z.boolean(), detail: z.string() })),
});
export type DesktopDiagnostics = z.infer<typeof diagnosticsSchema>;
export const storageSnapshotSchema = z
  .object({
    performance: performanceSchema.optional(),
    preferences: preferencesSchema.optional(),
    agents: registrySchema(agentSchema).optional(),
    models: registrySchema(modelSchema).optional(),
    scenarios: registrySchema(scenarioSchema).optional(),
  })
  .strict();
export const ackSchema = z.object({ ok: z.literal(true) });
export const windowPreferenceSchema = z.object({ remember: z.boolean() }).strict();
export const windowActionSchema = z.enum(["minimize", "maximize", "restore", "close"]);
export interface FutureDesktopServices {
  authorizeCapture(
    sourceId: string,
    consent: { grantedAt: string; expiresAt: string },
  ): Promise<void>;
  createOverlay(): Promise<void>;
  connectPython(): Promise<void>;
  hardwareSnapshot(): Promise<unknown>;
}

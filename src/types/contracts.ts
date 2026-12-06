import { z } from "zod";
import type { AgentState, OperationalMode } from "@/agents/machine";
import type { PerformanceConfig } from "@/core/performance";

export type ServiceStatus = "unavailable" | "disconnected" | "connecting" | "connected" | "error";
export const envelopeSchema = z.object({
  version: z.literal(1),
  id: z.string().min(1).max(100),
  timestamp: z.string().datetime(),
  type: z.enum(["health", "telemetry", "error", "agent_state"]),
  payload: z.unknown(),
});
export const telemetrySchema = z.object({
  cpuPercent: z.number().min(0).max(100).nullable(),
  gpuPercent: z.number().min(0).max(100).nullable(),
  ramMb: z.number().nonnegative().nullable(),
  vramMb: z.number().nonnegative().nullable(),
  captureFps: z.number().nonnegative().nullable(),
  inferenceMs: z.number().nonnegative().nullable(),
  queueLength: z.number().int().nonnegative(),
  droppedFrames: z.number().int().nonnegative(),
});
export type Telemetry = z.infer<typeof telemetrySchema>;
export interface BackendService {
  status: ServiceStatus;
  connect(endpoint: string, token: string): Promise<void>;
  disconnect(): Promise<void>;
}
export interface CaptureSource {
  id: string;
  name: string;
  kind: "screen" | "window" | "recording";
}
export interface CaptureService {
  status: ServiceStatus;
  sources(): Promise<CaptureSource[]>;
  start(
    sourceId: string,
    authorization: { granted: boolean; grantedAt: string },
    config: PerformanceConfig,
  ): Promise<void>;
  stop(): Promise<void>;
}
export interface Detection {
  className: string;
  confidence: number;
  box: { x: number; y: number; width: number; height: number };
}
export interface VisionService {
  status: ServiceStatus;
  loadModel(id: string): Promise<void>;
  unloadModel(id: string): Promise<void>;
  infer(frame: ArrayBuffer): Promise<Detection[]>;
}
export interface AgentService {
  status: ServiceStatus;
  state: AgentState;
  run(mode: OperationalMode): Promise<void>;
  stop(emergency: boolean): Promise<void>;
}
export interface ResourceController {
  telemetry(): Promise<Telemetry>;
  discardOldFrames(maxAgeMs: number): void;
  trimQueue(maxFrames: number): void;
  releaseUnusedModels(): Promise<void>;
  suspendIdleServices(): Promise<void>;
  throttle(hz: number): void;
  stopOnCritical(reason: string): Promise<void>;
}
export interface SimulationService {
  status: ServiceStatus;
  reset(scenarioId: string): Promise<void>;
  step(
    action: number[],
  ): Promise<{ observation: ArrayBuffer; reward: number; terminated: boolean }>;
}
export interface TrainingService {
  status: ServiceStatus;
  start(config: { scenarioId: string; episodes: number; seed: number }): Promise<void>;
  stop(): Promise<void>;
}
export interface ModelRecord {
  id: string;
  name: string;
  version: string;
  format: "onnx" | "pytorch";
  description: string;
  accuracy: number | null;
}
export interface LocalStorageService {
  read<T>(key: string, validate: (value: unknown) => T): Promise<T | null>;
  write(key: string, value: unknown): Promise<void>;
  remove(key: string): Promise<void>;
}
export interface DesktopBridge {
  environment: "web" | "tauri";
  capabilities: { nativeCapture: boolean; processControl: boolean; sqlite: boolean };
}
export const localEndpointSchema = z
  .string()
  .url()
  .refine((value) => {
    const url = new URL(value);
    return (
      url.protocol === "http:" &&
      ["127.0.0.1", "localhost", "[::1]"].includes(url.hostname) &&
      !url.username &&
      !url.password
    );
  }, "Use um endereço HTTP local (127.0.0.1, localhost ou [::1]).");

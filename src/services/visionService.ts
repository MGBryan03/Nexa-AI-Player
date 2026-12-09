import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";
import { isTauriRuntime } from "@/shared/backendBridge";
import {
  CaptureAuthorizationIdentitySchema,
  VisionConfigBundleSchema,
  VisionDiagnosticsSchema,
  VisionFrameResultSchema,
  VisionStatusSchema,
} from "@/shared/visionContracts";
import type { ResourcePressure } from "@/types/capture";
import type {
  CaptureAuthorizationIdentity,
  VisionConfig,
  VisionConfigBundle,
  VisionDiagnostics,
  VisionFrameResult,
  VisionResourceBudget,
  VisionStatus,
} from "@/types/vision";

const AckSchema = z.object({ ok: z.boolean() });

export class VisionUnavailableError extends Error {
  constructor() {
    super(
      "Backend nativo indisponivel neste ambiente (web). " +
        "O pipeline de visao computacional exige o aplicativo desktop.",
    );
    this.name = "VisionUnavailableError";
  }
}

export class VisionContractError extends Error {
  constructor(
    public readonly command: string,
    detail: string,
  ) {
    super(`Resposta invalida do backend em ${command}: ${detail}`);
    this.name = "VisionContractError";
  }
}

async function invokeVisionCommand<T>(
  command: string,
  params: Record<string, unknown>,
  schema: z.ZodType<T>,
): Promise<T> {
  if (!isTauriRuntime()) throw new VisionUnavailableError();
  const raw = await invoke<unknown>(command, params);
  const parsed = schema.safeParse(raw);
  if (!parsed.success) {
    throw new VisionContractError(command, parsed.error.issues.map((i) => i.message).join("; "));
  }
  return parsed.data;
}

export const EVENT_VISION_STATE_CHANGED = "vision://state-changed";
export const EVENT_VISION_DETECTIONS_UPDATED = "vision://detections-updated";

export const visionService = {
  getStatus(): Promise<VisionStatus> {
    return invokeVisionCommand("vision_get_status", {}, VisionStatusSchema);
  },

  /**
   * Único caminho de ativação do processamento visual (Fase 08.4,
   * item 10): ação explícita do usuário. Os demais comandos nunca
   * ativam o Vision Manager — só operam sobre um manager já ativado.
   */
  start(config?: VisionConfig | null): Promise<VisionStatus> {
    return invokeVisionCommand("vision_start", { config: config ?? null }, VisionStatusSchema);
  },

  stop(): Promise<VisionStatus> {
    return invokeVisionCommand("vision_stop", {}, VisionStatusSchema);
  },

  pause(): Promise<VisionStatus> {
    return invokeVisionCommand("vision_pause", {}, VisionStatusSchema);
  },

  resume(): Promise<VisionStatus> {
    return invokeVisionCommand("vision_resume", {}, VisionStatusSchema);
  },

  getConfig(): Promise<VisionConfigBundle> {
    return invokeVisionCommand("vision_get_config", {}, VisionConfigBundleSchema);
  },

  updateConfig(config: VisionConfig): Promise<VisionStatus> {
    return invokeVisionCommand("vision_update_config", { config }, VisionStatusSchema);
  },

  getLatestDetections(): Promise<VisionFrameResult | null> {
    return invokeVisionCommand(
      "vision_get_latest_detections",
      {},
      VisionFrameResultSchema.nullable(),
    );
  },

  /**
   * Identidade de autorização VIGENTE da captura (item 7.2 da
   * auditoria da Fase 08.6): o snapshot leve
   * `consumer_frame_identity()` do backend, sem pixels. A store
   * revalida a identidade carregada por cada evento visual contra
   * esta identidade antes de aceitá-lo. `null` quando não há sessão
   * ativa, nenhum quadro retido, ou a autorização vigente foi
   * revogada — a ausência já significa "não autorizado". Só leitura:
   * nunca ativa o Vision Manager.
   */
  getCaptureIdentity(): Promise<CaptureAuthorizationIdentity | null> {
    return invokeVisionCommand(
      "vision_get_capture_identity",
      {},
      CaptureAuthorizationIdentitySchema.nullable(),
    );
  },

  getDiagnostics(): Promise<VisionDiagnostics> {
    return invokeVisionCommand("vision_get_diagnostics", {}, VisionDiagnosticsSchema);
  },

  async reportBackendUnavailable(unavailable: boolean): Promise<void> {
    await invokeVisionCommand("vision_report_backend_unavailable", { unavailable }, AckSchema);
  },

  applyResourceState(state: ResourcePressure): Promise<VisionStatus> {
    return invokeVisionCommand("vision_apply_resource_state", { state }, VisionStatusSchema);
  },

  async setResourceBudget(budget: VisionResourceBudget): Promise<void> {
    await invokeVisionCommand(
      "vision_set_resource_budget",
      {
        ramBytes: budget.ram_bytes,
        vramBytes: budget.vram_bytes,
        maxInferenceFps: budget.max_inference_fps,
      },
      AckSchema,
    );
  },

  async onStateChanged(handler: (status: VisionStatus) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return listen<unknown>(EVENT_VISION_STATE_CHANGED, (event) => {
      const parsed = VisionStatusSchema.safeParse(event.payload);
      if (parsed.success) handler(parsed.data);
    });
  },

  async onDetectionsUpdated(handler: (result: VisionFrameResult) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return listen<unknown>(EVENT_VISION_DETECTIONS_UPDATED, (event) => {
      const parsed = VisionFrameResultSchema.safeParse(event.payload);
      if (parsed.success) handler(parsed.data);
    });
  },
};

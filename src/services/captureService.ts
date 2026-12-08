import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";
import { isTauriRuntime } from "@/shared/backendBridge";
import {
  CaptureCapabilitiesSchema,
  CaptureConfigPairSchema,
  CaptureConfigSchema,
  CaptureDiagnosticsSchema,
  CaptureEventPayloadSchema,
  CaptureSessionInfoSchema,
  CaptureStatisticsSchema,
  CaptureStatusSchema,
  PreviewFrameSchema,
} from "@/shared/captureContracts";
import type {
  CaptureCapabilities,
  CaptureConfig,
  CaptureConfigPair,
  CaptureDiagnostics,
  CaptureEventPayload,
  CaptureSessionInfo,
  CaptureStatistics,
  CaptureStatus,
  PreviewFrame,
  ResourcePressure,
} from "@/types/capture";

/**
 * Fase 08 — sem fallback HTTP e sem comando genérico.
 *
 * Os doze comandos IPC (`capture_get_capabilities`, `capture_start`,
 * `capture_stop`, `capture_pause`, `capture_resume`, `capture_get_status`,
 * `capture_get_statistics`, `capture_get_config`, `capture_update_config`,
 * `capture_get_diagnostics`, `capture_get_preview_frame`,
 * `capture_apply_resource_state`) são os únicos pontos de entrada do
 * Capture Manager. No ambiente web o backend nativo não existe: as
 * chamadas falham explicitamente com `CaptureUnavailableError` em vez de
 * tentar um HTTP sem autenticação. Todas as respostas passam por
 * validação Zod; payloads inválidos são rejeitados em vez de sofrerem
 * cast genérico (`as T`).
 *
 * Nenhum quadro trafega por eventos JSON: a prévia é servida sob demanda
 * por `capture_get_preview_frame`, já reduzida e limitada (item 19).
 */
export class CaptureUnavailableError extends Error {
  constructor() {
    super(
      "Backend nativo indisponível neste ambiente (web). " +
        "A captura visual exige o aplicativo desktop no Windows (Windows Graphics Capture).",
    );
    this.name = "CaptureUnavailableError";
  }
}

export class CaptureContractError extends Error {
  constructor(
    public readonly command: string,
    detail: string,
  ) {
    super(`Resposta inválida do backend em ${command}: ${detail}`);
    this.name = "CaptureContractError";
  }
}

async function invokeCaptureCommand<T>(
  command: string,
  params: Record<string, unknown>,
  schema: z.ZodType<T>,
): Promise<T> {
  if (!isTauriRuntime()) throw new CaptureUnavailableError();
  const raw = await invoke<unknown>(command, params);
  const parsed = schema.safeParse(raw);
  if (!parsed.success) {
    throw new CaptureContractError(command, parsed.error.issues.map((i) => i.message).join("; "));
  }
  return parsed.data;
}

function assertWindowId(windowId: string): void {
  if (typeof windowId !== "string" || windowId.trim() === "") {
    throw new CaptureContractError("capture_start", "identificador da janela não pode estar vazio");
  }
}

/**
 * Nomes dos eventos Tauri do Capture Manager (item 20). O prefixo
 * `capture://` é fixo; nenhum evento fora desta lista é emitido. Eventos
 * carregam alterações relevantes e métricas agrupadas — nunca pixels.
 */
export const CAPTURE_EVENT_NAMES = [
  "capture://state-changed",
  "capture://statistics-updated",
  "capture://configuration-changed",
  "capture://source-lost",
  "capture://error",
  "capture://session-ended",
] as const;

export type CaptureEventName = (typeof CAPTURE_EVENT_NAMES)[number];

export const captureService = {
  getCapabilities: (): Promise<CaptureCapabilities> =>
    invokeCaptureCommand("capture_get_capabilities", {}, CaptureCapabilitiesSchema),

  startCapture: async (
    windowId: string,
    config: CaptureConfig | null,
    authorized: boolean,
  ): Promise<CaptureSessionInfo> => {
    assertWindowId(windowId);
    if (!authorized) {
      throw new CaptureContractError(
        "capture_start",
        "a captura exige autorização explícita do usuário",
      );
    }
    return invokeCaptureCommand(
      "capture_start",
      { window_id: windowId, config, authorized },
      CaptureSessionInfoSchema,
    );
  },

  stopCapture: (): Promise<void> =>
    invokeCaptureCommand(
      "capture_stop",
      {},
      z.object({ ok: z.boolean() }).transform(() => undefined),
    ),

  pauseCapture: (): Promise<CaptureSessionInfo> =>
    invokeCaptureCommand("capture_pause", {}, CaptureSessionInfoSchema),

  resumeCapture: (): Promise<CaptureSessionInfo> =>
    invokeCaptureCommand("capture_resume", {}, CaptureSessionInfoSchema),

  getStatus: (): Promise<CaptureStatus> =>
    invokeCaptureCommand("capture_get_status", {}, CaptureStatusSchema),

  getStatistics: (): Promise<CaptureStatistics> =>
    invokeCaptureCommand("capture_get_statistics", {}, CaptureStatisticsSchema),

  getConfig: (): Promise<CaptureConfigPair> =>
    invokeCaptureCommand("capture_get_config", {}, CaptureConfigPairSchema),

  updateConfig: (config: CaptureConfig): Promise<CaptureConfig> => {
    const checked = CaptureConfigSchema.safeParse(config);
    if (!checked.success) {
      return Promise.reject(
        new CaptureContractError(
          "capture_update_config",
          `configuração inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
        ),
      );
    }
    return invokeCaptureCommand(
      "capture_update_config",
      { config: checked.data },
      CaptureConfigSchema,
    );
  },

  getDiagnostics: (): Promise<CaptureDiagnostics> =>
    invokeCaptureCommand("capture_get_diagnostics", {}, CaptureDiagnosticsSchema),

  getPreviewFrame: (): Promise<PreviewFrame | null> =>
    invokeCaptureCommand("capture_get_preview_frame", {}, PreviewFrameSchema.nullable()),

  applyResourceState: (state: ResourcePressure): Promise<CaptureStatus> =>
    invokeCaptureCommand("capture_apply_resource_state", { state }, CaptureStatusSchema),
};

/**
 * Assinatura única dos seis eventos `capture://*`.
 *
 * Uma única chamada registra os seis listeners; o retorno remove todos.
 * Payloads inválidos são descartados (nunca quebram a assinatura). O
 * chamador deve chamar o retorno exatamente uma vez ao desmontar.
 */
export async function subscribeCaptureEvents(
  handler: (payload: CaptureEventPayload) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const unlisteners: UnlistenFn[] = [];
  for (const name of CAPTURE_EVENT_NAMES) {
    unlisteners.push(
      await listen<unknown>(name, (event) => {
        const parsed = CaptureEventPayloadSchema.safeParse(event.payload);
        if (parsed.success) handler(parsed.data);
      }),
    );
  }
  return () => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}

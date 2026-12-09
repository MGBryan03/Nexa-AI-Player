import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";
import { isTauriRuntime } from "@/shared/backendBridge";
import {
  AdmissionInfoSchema,
  BudgetApplicationResultSchema,
  CaptureBudgetIdentitySchema,
  CaptureCapabilitiesSchema,
  CaptureConfigPairSchema,
  CaptureConfigSchema,
  CaptureDiagnosticsSchema,
  CaptureEventPayloadSchema,
  CaptureSessionInfoSchema,
  CaptureStatisticsSchema,
  CaptureStatusSchema,
  PreviewConfirmationSchema,
  PreviewFrameHeaderSchema,
  PreviewFrameSchema,
  SessionCostEstimateSchema,
} from "@/shared/captureContracts";
import type {
  AdmissionInfo,
  CaptureBudgetIdentity,
  PreviewConfirmation,
  SessionCostEstimate,
} from "@/shared/captureContracts";
import type { BudgetApplicationResult } from "@/types/capture";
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
 * Fase 08.1 — sem fallback HTTP e sem comando genérico.
 *
 * Os dezoito comandos IPC (`capture_get_capabilities`, `capture_start`,
 * `capture_stop`, `capture_pause`, `capture_resume`, `capture_get_status`,
 * `capture_get_statistics`, `capture_get_config`, `capture_update_config`,
 * `capture_get_diagnostics`, `capture_get_preview_frame`,
 * `capture_apply_resource_state`, `capture_note_preview_presented`,
 * `capture_report_backend_unavailable`, `capture_set_resource_budget`,
 * `capture_estimate_session_cost`, `capture_request_admission`,
 * `capture_cancel_admission`) são os únicos pontos de entrada do
 * Capture Manager. No ambiente web o backend nativo não existe: as
 * chamadas falham explicitamente com `CaptureUnavailableError` em vez de
 * tentar um HTTP sem autenticação. Todas as respostas passam por
 * validação Zod; payloads inválidos são rejeitados em vez de sofrerem
 * cast genérico (`as T`).
 *
 * Fase 08.6 (item 6) — `capture_request_admission` e
 * `capture_cancel_admission` estão registrados como comandos Tauri
 * em `src-tauri/src/main.rs`; `capture_start` envia `admission_id`
 * quando a tentativa foi registrada no Rust e o comando Rust roteia
 * para `start_with_admission` nesse caso.
 *
 * Auditoria Fase 08.6 (item 7.1) — o caminho legado de admissão foi
 * RESTRINGIDO: `capture_start` sem Admission ID válido é rejeitado
 * pelo IPC de produção, então `startCapture` EXIGE o `admissionId`
 * (e o rejeita antes do IPC quando ausente/vazio). Não existe mais
 * início de produção sem tentativa registrada no Rust — o método
 * simplificado sem Admission ID (`start_without_admission_for_tests`)
 * é exclusivo de testes e do benchmark nativo, e o caminho de
 * produção nunca o alcança.
 *
 * Nenhum quadro trafega por eventos JSON: a prévia é servida sob demanda
 * por `capture_get_preview_frame` como bytes brutos (`tauri::ipc::Response`,
 * sem Base64 nem JSON — item 19), já reduzida e limitada (no máximo
 * 640×360, BGRA8, `row_pitch = width × 4`).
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
 * Resposta de comando nativo sem conteúdo: `NativeResult<()>` chega como
 * `null` e `NativeResult<Ack>` como `{ ok: true }`. Aceita os dois, para o
 * frontend não depender de qual das duas formas o Rust usa.
 */
const NativeAckSchema = z
  .union([z.object({ ok: z.boolean() }), z.null()])
  .transform(() => undefined);

/** Teto do cabeçalho JSON da prévia binária (16 KiB — folga ampla). */
const MAX_PREVIEW_METADATA_LEN = 65536;

/**
 * Normaliza o retorno binário de `capture_get_preview_frame` para
 * `Uint8Array`. O `invoke` resolve com os bytes brutos (`Uint8Array` ou
 * `ArrayBuffer`); qualquer outro tipo é erro de contrato.
 */
function toPreviewBytes(raw: unknown): Uint8Array {
  if (raw instanceof Uint8Array) return raw;
  if (raw instanceof ArrayBuffer) return new Uint8Array(raw);
  if (ArrayBuffer.isView(raw)) {
    return new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
  }
  throw new CaptureContractError(
    "capture_get_preview_frame",
    "resposta binária esperada (Uint8Array/ArrayBuffer)",
  );
}

/**
 * Fase 08.1 — decodifica a resposta binária de `capture_get_preview_frame`.
 *
 * Layout exato do corpo: `[u32 little-endian metadata_len][metadata JSON
 * UTF-8][pixels BGRA8]`. Corpo vazio (0 bytes) significa que não há quadro
 * disponível e retorna `null`. Qualquer divergência — cabeçalho curto,
 * `metadata_len` acima do teto, JSON inválido, metadados fora do contrato,
 * `row_pitch` diferente de `width × 4` ou comprimento total diferente de
 * `4 + metadata_len + width × height × 4` — lança `CaptureContractError`:
 * um quadro corrompido nunca é apresentado.
 */
export function parsePreviewResponse(raw: unknown): PreviewFrame | null {
  const bytes = toPreviewBytes(raw);
  if (bytes.byteLength === 0) return null;
  if (bytes.byteLength < 4) {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      `resposta binária com ${bytes.byteLength} bytes, menor que o cabeçalho de 4 bytes`,
    );
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const metadataLen = view.getUint32(0, true);
  if (metadataLen > MAX_PREVIEW_METADATA_LEN) {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      `metadata_len ${metadataLen} acima do teto de ${MAX_PREVIEW_METADATA_LEN} bytes`,
    );
  }
  if (bytes.byteLength < 4 + metadataLen) {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      `resposta truncada: ${bytes.byteLength} bytes para metadata_len ${metadataLen}`,
    );
  }
  const headerText = new TextDecoder("utf-8", { fatal: true }).decode(
    bytes.subarray(4, 4 + metadataLen),
  );
  let headerJson: unknown;
  try {
    headerJson = JSON.parse(headerText);
  } catch {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      "metadata JSON inválido no cabeçalho da prévia",
    );
  }
  const header = PreviewFrameHeaderSchema.safeParse(headerJson);
  if (!header.success) {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      `cabeçalho da prévia fora do contrato: ${header.error.issues.map((i) => i.message).join("; ")}`,
    );
  }
  const { metadata, width, height, row_pitch } = header.data;
  if (row_pitch !== width * 4) {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      `row_pitch ${row_pitch} diferente de width × 4 (${width * 4})`,
    );
  }
  const pixelsLen = width * height * 4;
  if (bytes.byteLength !== 4 + metadataLen + pixelsLen) {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      `comprimento ${bytes.byteLength} diferente do esperado ${4 + metadataLen + pixelsLen} ` +
        `(quadro ${width}×${height})`,
    );
  }
  const frame: PreviewFrame = {
    metadata,
    width,
    height,
    row_pitch,
    bytes: bytes.subarray(4 + metadataLen),
  };
  const checked = PreviewFrameSchema.safeParse(frame);
  if (!checked.success) {
    throw new CaptureContractError(
      "capture_get_preview_frame",
      `prévia fora do contrato: ${checked.error.issues.map((i) => i.message).join("; ")}`,
    );
  }
  return checked.data;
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

  /**
   * Fase 08.6 (item 6) — registra a tentativa de admissão no Rust
   * ANTES da negociação (`CaptureManager::request_admission`): vincula
   * janela + configuração solicitada e devolve o Admission ID cunhado
   * pelo Rust com o custo estimado nas dimensões nativas. Sem esse
   * registro não há concessão vinculada nem início com Admission ID.
   */
  requestAdmission: async (
    windowId: string,
    config: CaptureConfig | null,
    authorized: boolean,
  ): Promise<AdmissionInfo> => {
    assertWindowId(windowId);
    if (!authorized) {
      throw new CaptureContractError(
        "capture_request_admission",
        "a captura exige autorização explícita do usuário",
      );
    }
    if (config !== null) {
      const checked = CaptureConfigSchema.safeParse(config);
      if (!checked.success) {
        throw new CaptureContractError(
          "capture_request_admission",
          `configuração inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
        );
      }
    }
    return invokeCaptureCommand(
      "capture_request_admission",
      { windowId, config, authorized },
      AdmissionInfoSchema,
    );
  },

  /**
   * Fase 08.6 (item 6) — cancela a tentativa de admissão pendente no
   * Rust (`CaptureManager::cancel_admission`): a reserva negociada para
   * a tentativa é INVALIDADA e a concessão vinculada não pode mais ser
   * transferida para nenhuma sessão. Tentativa desconhecida ou já
   * consumida/invalidada → erro do Rust (quem chama ignora: a
   * invalidação local já vale para o fluxo em voo).
   */
  cancelAdmission: (admissionId: string): Promise<void> => {
    if (typeof admissionId !== "string" || admissionId.trim() === "") {
      return Promise.reject(
        new CaptureContractError(
          "capture_cancel_admission",
          "identificador da tentativa não pode estar vazio",
        ),
      );
    }
    return invokeCaptureCommand(
      "capture_cancel_admission",
      { admission_id: admissionId },
      NativeAckSchema,
    );
  },

  /**
   * Auditoria Fase 08.6 (item 7.1) — o início de produção EXIGE o
   * Admission ID da tentativa registrada no Rust
   * (`requestAdmission`): sem ele, o IPC de produção
   * (`capture_start`) rejeita o início — não existe mais início de
   * produção pelo caminho simplificado sem admissão (exclusivo de
   * testes/benchmark). Um ID ausente ou vazio é rejeitado AQUI, antes
   * de qualquer IPC, com `CaptureContractError`.
   */
  startCapture: async (
    windowId: string,
    config: CaptureConfig | null,
    authorized: boolean,
    admissionId: string,
  ): Promise<CaptureSessionInfo> => {
    assertWindowId(windowId);
    if (!authorized) {
      throw new CaptureContractError(
        "capture_start",
        "a captura exige autorização explícita do usuário",
      );
    }
    if (typeof admissionId !== "string" || admissionId.trim() === "") {
      throw new CaptureContractError(
        "capture_start",
        "início de produção exige Admission ID válido (tentativa registrada por capture_request_admission) — sem ele o IPC de produção rejeita o início",
      );
    }
    return invokeCaptureCommand(
      "capture_start",
      { windowId, config, authorized, admission_id: admissionId },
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

  getPreviewFrame: async (): Promise<PreviewFrame | null> => {
    if (!isTauriRuntime()) throw new CaptureUnavailableError();
    const raw = await invoke<unknown>("capture_get_preview_frame", {});
    return parsePreviewResponse(raw);
  },

  /**
   * Fase 08.3 (item 13) — confirma ao Rust que o quadro foi desenhado,
   * para as métricas de apresentação (`presented_frames`, latência fim
   * a fim). A confirmação é identificada por sessão, gerações e
   * sequência (vindos do cabeçalho binário da prévia): o Rust só conta
   * quadros efetivamente servidos na sessão ativa e ainda não
   * contabilizados — confirmação repetida, de sessão anterior ou de
   * quadro nunca servido é descartada. Retorna `NativeResult<null>`.
   *
   * Fase 08.4 (item 13) — a identificação completa é OBRIGATÓRIA no
   * caminho de produção: uma confirmação parcial (qualquer campo
   * ausente ou inválido) é rejeitada aqui, antes do IPC, com
   * `CaptureContractError` — nenhum IPC é disparado. O comando Rust
   * também exige os quatro campos desde a v0.8.4.
   */
  notePreviewPresented: (confirmation: PreviewConfirmation): Promise<void> => {
    const checked = PreviewConfirmationSchema.safeParse(confirmation);
    if (!checked.success) {
      return Promise.reject(
        new CaptureContractError(
          "capture_note_preview_presented",
          `confirmação parcial de prévia rejeitada: ${checked.error.issues.map((i) => i.message).join("; ")}`,
        ),
      );
    }
    return invokeCaptureCommand(
      "capture_note_preview_presented",
      {
        sequence: checked.data.sequence,
        session_id: checked.data.session_id,
        session_generation: checked.data.session_generation,
        config_generation: checked.data.config_generation,
      },
      NativeAckSchema,
    );
  },

  /**
   * Fase 08.4 (item 7) — estimativa de custo de uma sessão, produzida
   * pelo Rust (`capture_estimate_session_cost`), que conhece as dimensões
   * nativas da origem, o frame pool e os recursos efetivamente utilizados.
   * É a estimativa PRINCIPAL da negociação de recursos antes da captura
   * (item 7.1): o cálculo TS independente (`estimateCaptureVramMb`, na
   * store) NÃO é usado no caminho de negociação — só como fallback
   * claramente marcado quando este IPC não está disponível. Os parâmetros
   * usam as chaves snake_case exatas do comando; a resposta é
   * `{ ram_bytes, vram_bytes }` em bytes.
   */
  estimateSessionCost: (
    width: number,
    height: number,
    maxWidth: number,
    maxHeight: number,
    maxBuffers: number,
  ): Promise<SessionCostEstimate> => {
    for (const [name, value] of [
      ["width", width],
      ["height", height],
      ["max_width", maxWidth],
      ["max_height", maxHeight],
      ["max_buffers", maxBuffers],
    ] as const) {
      if (!Number.isInteger(value) || value < 0) {
        return Promise.reject(
          new CaptureContractError(
            "capture_estimate_session_cost",
            `${name} deve ser um inteiro maior ou igual a zero`,
          ),
        );
      }
    }
    return invokeCaptureCommand(
      "capture_estimate_session_cost",
      {
        width,
        height,
        max_width: maxWidth,
        max_height: maxHeight,
        max_buffers: maxBuffers,
      },
      SessionCostEstimateSchema,
    );
  },

  /**
   * Fase 08.3 (item 10) — informa ao Capture Manager o orçamento
   * CONCEDIDO pelo Resource Management Engine ao consumidor
   * `visual_capture` (RAM/VRAM em bytes). `null` = concessão
   * desconhecida para aquele recurso (nunca zero — sem concessão
   * conhecida, só o teto global de 256 MiB limita a admissão).
   *
   * Fase 08.4 (item 7.2) — aceita a identidade opcional da concessão
   * (`session_id`, `session_generation`, `budget_revision`,
   * `backend_session_id`): ela é enviada ao comando Rust com as chaves
   * snake_case exatas, e só as chaves definidas são enviadas. O Rust
   * descarta concessões com identidade divergente da sessão ativa ou
   * revisão obsoleta. Na concessão pré-sessão (negociada antes de
   * `capture_start`) não há sessão ainda: `session_id` e
   * `session_generation` são omitidos e a concessão é identificada por
   * `budget_revision` + `backend_session_id` + `admission_id`.
   *
   * Fase 08.5 (item 6) — o retorno DEIXOU de ser `CaptureStatus` e
   * passou a ser o resultado EXPLÍCITO (`BudgetApplicationResult`):
   * `applied` (aplicada), `discarded` (descartada pelo Rust) ou
   * `rejected` (recusada). Só `applied` conta como aplicação — quem
   * chama NUNCA deve tratar a conclusão do IPC como confirmação.
   * Compatibilidade: o comando Rust da v0.8.4 devolve `Ack { ok: true }`
   * (ou `null`) e o da v0.8.3 devolvia `CaptureStatus` — ambos são
   * interpretados como `applied` (com o status, quando houver). O
   * formato novo da v0.8.5 (`{ outcome, status?, reason? }`, também
   * com a chave `result` ou como string nua) é interpretado
   * literalmente. Resposta fora de todos os formatos → erro de
   * contrato (nunca presumida como aplicada).
   */
  setResourceBudget: (
    ramBytes: number | null,
    vramBytes: number | null,
    identity?: CaptureBudgetIdentity,
  ): Promise<BudgetApplicationResult> => {
    const params: Record<string, unknown> = { ram_bytes: ramBytes, vram_bytes: vramBytes };
    if (identity !== undefined) {
      const checked = CaptureBudgetIdentitySchema.safeParse(identity);
      if (!checked.success) {
        return Promise.reject(
          new CaptureContractError(
            "capture_set_resource_budget",
            `identidade da concessão inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
          ),
        );
      }
      if (checked.data.session_id !== undefined) params["session_id"] = checked.data.session_id;
      if (checked.data.session_generation !== undefined)
        params["session_generation"] = checked.data.session_generation;
      if (checked.data.budget_revision !== undefined)
        params["budget_revision"] = checked.data.budget_revision;
      if (checked.data.backend_session_id !== undefined && checked.data.backend_session_id !== null)
        params["backend_session_id"] = checked.data.backend_session_id;
      if (checked.data.admission_id !== undefined)
        params["admission_id"] = checked.data.admission_id;
    }
    return invokeCaptureCommand(
      "capture_set_resource_budget",
      params,
      BudgetApplicationResultSchema,
    );
  },

  /**
   * Fase 08.1 — avisa o Capture Manager que o backend Python está
   * indisponível (`unavailable: true`) ou voltou (`false`), para ele aplicar
   * a política conservadora enquanto a telemetria não chega. Retorna
   * `NativeResult<null>` no Rust.
   */
  reportBackendUnavailable: (unavailable: boolean): Promise<void> =>
    invokeCaptureCommand("capture_report_backend_unavailable", { unavailable }, NativeAckSchema),

  applyResourceState: (state: ResourcePressure): Promise<CaptureStatus> =>
    invokeCaptureCommand("capture_apply_resource_state", { state }, CaptureStatusSchema),
};

/**
 * Assinatura única dos seis eventos `capture://*`.
 *
 * Uma única chamada registra os seis listeners; o retorno remove todos.
 * Payloads inválidos são descartados (nunca quebram a assinatura). O
 * chamador deve chamar o retorno exatamente uma vez ao desmontar. Se a
 * inicialização falhar no meio, os listeners já criados são removidos
 * antes de propagar o erro (nunca fica assinatura parcial).
 */
export async function subscribeCaptureEvents(
  handler: (payload: CaptureEventPayload) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const unlisteners: UnlistenFn[] = [];
  try {
    for (const name of CAPTURE_EVENT_NAMES) {
      unlisteners.push(
        await listen<unknown>(name, (event) => {
          const parsed = CaptureEventPayloadSchema.safeParse(event.payload);
          if (parsed.success) handler(parsed.data);
        }),
      );
    }
  } catch (err) {
    // Falha no meio da assinatura: remove os listeners já criados para não
    // deixar assinatura parcial vazando eventos para um handler órfão.
    for (const unlisten of unlisteners) {
      unlisten();
    }
    throw err;
  }
  return () => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}

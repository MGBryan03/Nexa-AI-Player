import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";
import { isTauriRuntime } from "@/shared/backendBridge";
import {
  OverlayAuthorizationIdentitySchema,
  OverlayCapabilitiesSchema,
  OverlayConfigPairSchema,
  OverlayConfigSchema,
  OverlayDiagnosticsSchema,
  OverlayEventPayloadSchema,
  OverlayGeometrySchema,
  OverlayGrantOutcomeSchema,
  OverlayPositionRequestSchema,
  OverlayRequestAdmissionResponseSchema,
  OverlaySessionInfoSchema,
  OverlaySetResourceBudgetResponseSchema,
  OverlaySnapshotSchema,
  OverlayStatusSchema,
} from "@/shared/overlayContracts";
import type { OverlayEventPayload } from "@/types/overlay";
import { OVERLAY_EVENT_NAMES } from "@/types/overlay";
import type {
  OverlayAuthorizationIdentity,
  OverlayCapabilities,
  OverlayConfig,
  OverlayConfigPair,
  OverlayDiagnostics,
  OverlayEventName,
  OverlayGeometry,
  OverlayMode,
  OverlayPositionRequest,
  OverlaySessionInfo,
  OverlaySnapshot,
  OverlayStatus,
} from "@/types/overlay";

/**
 * Fase 09 — Overlay Manager (seção 19).
 *
 * Os comandos IPC (`overlay_get_capabilities`, `overlay_request_admission`,
 * `overlay_cancel_admission`, `overlay_set_resource_budget`,
 * `overlay_start`, `overlay_stop`, `overlay_show`, `overlay_hide`,
 * `overlay_set_mode`, `overlay_get_status`, `overlay_get_config`,
 * `overlay_update_config`, `overlay_set_position`, `overlay_get_snapshot`,
 * `overlay_get_diagnostics`) são os únicos pontos de entrada do Overlay
 * Manager, mais `overlay_get_authorization_identity` (identidade de
 * autorização vigente, espelho de `vision_get_capture_identity` da Fase
 * 08.6 — implementado no Rust na integração; não listado no PDF §19).
 * chamadas falham explicitamente com `OverlayUnavailableError` em vez
 * de simular uma sessão operacional bem-sucedida. Todas as respostas
 * passam por validação Zod; payloads inválidos são rejeitados em vez de
 * sofrerem cast genérico (`as T`).
 *
 * O overlay consome apenas snapshots e metadados autorizados — nenhum
 * acesso a pixels (`latest_frame_for_consumer`, Frame Buffer, Vision
 * Manager). O Vision Manager permanece desabilitado e nenhum comando
 * aqui o ativa.
 */
export class OverlayUnavailableError extends Error {
  constructor() {
    super(
      "Backend nativo indisponível neste ambiente (web). " +
        "O overlay exige o aplicativo desktop no Windows.",
    );
    this.name = "OverlayUnavailableError";
  }
}

export class OverlayContractError extends Error {
  constructor(
    public readonly command: string,
    detail: string,
  ) {
    super(`Resposta inválida do backend em ${command}: ${detail}`);
    this.name = "OverlayContractError";
  }
}

async function invokeOverlayCommand<T>(
  command: string,
  params: Record<string, unknown>,
  schema: z.ZodType<T>,
): Promise<T> {
  if (!isTauriRuntime()) throw new OverlayUnavailableError();
  const raw = await invoke<unknown>(command, params);
  const parsed = schema.safeParse(raw);
  if (!parsed.success) {
    throw new OverlayContractError(command, parsed.error.issues.map((i) => i.message).join("; "));
  }
  return parsed.data;
}

/**
 * Resposta de comando nativo sem conteúdo: `NativeResult<()>` chega como
 * `null` e `NativeResult<Ack>` como `{ ok: true }`. Aceita os dois, para
 * o frontend não depender de qual das duas formas o Rust usa.
 */
const NativeAckSchema = z
  .union([z.object({ ok: z.boolean() }), z.null()])
  .transform(() => undefined);

function assertWindowId(windowId: string): void {
  if (typeof windowId !== "string" || windowId.trim() === "") {
    throw new OverlayContractError("overlay_start", "identificador da janela não pode estar vazio");
  }
}

export const overlayService = {
  getCapabilities: (): Promise<OverlayCapabilities> =>
    invokeOverlayCommand("overlay_get_capabilities", {}, OverlayCapabilitiesSchema),

  /**
   * Solicita uma tentativa de admissão (Fase 09.2, §8.2): o Admission ID
   * devolvido vincula a concessão pré-sessão (via `setResourceBudget`) e
   * o início (via `start`). Só existe UMA tentativa pendente por vez.
   */
  requestAdmission: (windowId: string, authorized: boolean): Promise<string> => {
    assertWindowId(windowId);
    if (!authorized) {
      return Promise.reject(
        new OverlayContractError(
          "overlay_request_admission",
          "a admissão exige autorização explícita do usuário para a origem",
        ),
      );
    }
    return invokeOverlayCommand(
      "overlay_request_admission",
      { window_id: windowId, authorized },
      OverlayRequestAdmissionResponseSchema,
    ).then((res) => res.admission_id);
  },

  /**
   * Cancela uma tentativa de admissão pendente (Fase 09.2, §8.2): a
   * reserva negociada para a tentativa é invalidada.
   */
  cancelAdmission: (admissionId: string): Promise<void> =>
    invokeOverlayCommand(
      "overlay_cancel_admission",
      { admission_id: admissionId },
      NativeAckSchema,
    ),

  /**
   * Concessão de recursos do consumidor `floating_overlay` (Fase 09.2,
   * §8.2): informa ao Rust o orçamento concedido pelo Resource Registry
   * (ou o fallback local explícito). O resultado é EXPLÍCITO
   * (`applied` / `discarded` / `rejected`) — descarte ou rejeição nunca
   * parecem sucesso.
   */
  setResourceBudget: (budget: {
    ram_bytes?: number | null;
    vram_bytes?: number | null;
    session_id?: string | null;
    session_generation?: number | null;
    budget_revision?: number | null;
    backend_session_id?: string | null;
    admission_id?: string | null;
    local_fallback?: boolean;
  }): Promise<{ outcome: z.infer<typeof OverlayGrantOutcomeSchema>; grant_state: string }> =>
    invokeOverlayCommand(
      "overlay_set_resource_budget",
      {
        ram_bytes: budget.ram_bytes ?? null,
        vram_bytes: budget.vram_bytes ?? null,
        session_id: budget.session_id ?? null,
        session_generation: budget.session_generation ?? null,
        budget_revision: budget.budget_revision ?? null,
        backend_session_id: budget.backend_session_id ?? null,
        admission_id: budget.admission_id ?? null,
        local_fallback: budget.local_fallback ?? false,
      },
      OverlaySetResourceBudgetResponseSchema,
    ),

  /**
   * Inicia uma sessão de overlay associada a uma origem explicitamente
   * autorizada (seção 10). Sem autorização explícita ou sem janela, o
   * início é rejeitado AQUI, antes de qualquer IPC — nunca se cria
   * sessão sem origem válida. A configuração é validada por Zod antes
   * do IPC; configuração inválida é rejeitada sem tocar o backend.
   * Dois starts simultâneos são deduplicados na store (single-flight);
   * o Rust é a fonte de verdade e rejeita a segunda sessão ativa.
   *
   * Fase 09.2 (§8.2): o início de produção exige o Admission ID da
   * tentativa registrada por `requestAdmission` — sem ele, o Rust
   * recusa a criação (a concessão pré-sessão é transferida no início).
   */
  start: async (
    windowId: string,
    config: OverlayConfig | null,
    authorized: boolean,
    admissionId: string,
  ): Promise<OverlaySessionInfo> => {
    assertWindowId(windowId);
    if (!authorized) {
      throw new OverlayContractError(
        "overlay_start",
        "o overlay exige autorização explícita do usuário para a origem",
      );
    }
    if (typeof admissionId !== "string" || admissionId.trim() === "") {
      throw new OverlayContractError(
        "overlay_start",
        "o início exige admission_id (solicite overlay_request_admission antes)",
      );
    }
    if (config !== null) {
      const checked = OverlayConfigSchema.safeParse(config);
      if (!checked.success) {
        throw new OverlayContractError(
          "overlay_start",
          `configuração inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
        );
      }
    }
    return invokeOverlayCommand(
      "overlay_start",
      { window_id: windowId, config, authorized, admission_id: admissionId },
      OverlaySessionInfoSchema,
    );
  },

  stop: (): Promise<void> => invokeOverlayCommand("overlay_stop", {}, NativeAckSchema),

  show: (): Promise<OverlayStatus> => invokeOverlayCommand("overlay_show", {}, OverlayStatusSchema),

  hide: (): Promise<OverlayStatus> => invokeOverlayCommand("overlay_hide", {}, OverlayStatusSchema),

  setMode: (mode: OverlayMode): Promise<OverlayStatus> =>
    invokeOverlayCommand("overlay_set_mode", { mode }, OverlayStatusSchema),

  getStatus: (): Promise<OverlayStatus> =>
    invokeOverlayCommand("overlay_get_status", {}, OverlayStatusSchema),

  getConfig: (): Promise<OverlayConfigPair> =>
    invokeOverlayCommand("overlay_get_config", {}, OverlayConfigPairSchema),

  /**
   * Atualização de configuração com validação ESTRITA (seção 26):
   * opacidade fora de 0–100, margem negativa ou escala fora de 50–200
   * são rejeitadas aqui, antes do IPC — nunca normalizadas em silêncio
   * neste caminho. Para normalização explícita (clamp com exibição ao
   * usuário), use `normalizeOverlayConfig` de `overlayContracts`.
   */
  updateConfig: (config: OverlayConfig): Promise<OverlayConfig> => {
    const checked = OverlayConfigSchema.safeParse(config);
    if (!checked.success) {
      return Promise.reject(
        new OverlayContractError(
          "overlay_update_config",
          `configuração inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
        ),
      );
    }
    return invokeOverlayCommand(
      "overlay_update_config",
      { config: checked.data },
      OverlayConfigSchema,
    );
  },

  setPosition: (position: OverlayPositionRequest): Promise<OverlayGeometry> => {
    const checked = OverlayPositionRequestSchema.safeParse(position);
    if (!checked.success) {
      return Promise.reject(
        new OverlayContractError(
          "overlay_set_position",
          `posição inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
        ),
      );
    }
    return invokeOverlayCommand(
      "overlay_set_position",
      { position: checked.data },
      OverlayGeometrySchema,
    );
  },

  getSnapshot: (): Promise<OverlaySnapshot> =>
    invokeOverlayCommand("overlay_get_snapshot", {}, OverlaySnapshotSchema),

  getDiagnostics: (): Promise<OverlayDiagnostics> =>
    invokeOverlayCommand("overlay_get_diagnostics", {}, OverlayDiagnosticsSchema),

  /**
   * Identidade de autorização VIGENTE do overlay (espelho de
   * `vision_get_capture_identity`, Fase 08.6 item 7.2): o snapshot leve
   * da autorização, sem pixels. A store revalida a identidade carregada
   * por cada evento contra esta identidade antes de aceitá-lo. `null`
   * quando não há sessão ativa ou a autorização vigente foi revogada —
   * a ausência já significa "não autorizado". Só leitura: nunca cria
   * sessão nem ativa o Vision Manager. Comando implementado no Rust
   * (`overlay_get_authorization_identity`, em `main.rs`); não listado no
   * PDF §19, criado por analogia a `vision_get_capture_identity`.
   */
  getAuthorizationIdentity: (): Promise<OverlayAuthorizationIdentity | null> =>
    invokeOverlayCommand(
      "overlay_get_authorization_identity",
      {},
      OverlayAuthorizationIdentitySchema.nullable(),
    ),
};

/**
 * Assinatura única dos oito eventos `overlay://*` (seção 20).
 *
 * Uma única chamada registra os oito listeners; o retorno remove todos.
 * Payloads inválidos são descartados (nunca quebram a assinatura). O
 * chamador deve chamar o retorno exatamente uma vez ao desmontar. Se a
 * inicialização falhar no meio, os listeners já criados são removidos
 * antes de propagar o erro (nunca fica assinatura parcial). Eventos de
 * segurança (revogação, encerramento, erro) chegam pelo mesmo canal e
 * nunca são descartados por agrupamento — o agrupamento/coalescing é
 * responsabilidade da store e só vale para snapshots repetidos.
 */
export async function subscribeOverlayEvents(
  handler: (payload: OverlayEventPayload) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const unlisteners: UnlistenFn[] = [];
  try {
    for (const name of OVERLAY_EVENT_NAMES as readonly OverlayEventName[]) {
      unlisteners.push(
        await listen<unknown>(name, (event) => {
          const parsed = OverlayEventPayloadSchema.safeParse(event.payload);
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

import { invoke } from "@tauri-apps/api/core";
import {
  ResourceBudgetResponseSchema,
  ResourceDecisionsResponseSchema,
  ResourceDiagnosticsResponseSchema,
  ResourcePolicyConfigSchema,
  ResourcePolicyUpdateRequestSchema,
  ResourceProfilesResponseSchema,
  ResourceStatusResponseSchema,
  ResourceWorkloadsResponseSchema,
  ProfileSelectRequestSchema,
  ConsumerModuleEntrySchema,
  VisualCaptureStateRequestSchema,
  FloatingOverlayStateRequestSchema,
  isTauriRuntime,
} from "@/shared/backendBridge";
import type { z } from "zod";
import type {
  CustomProfileOverrides,
  OperationalProfileId,
  ProfileSelectionMode,
  ResourceBudgetResponse,
  ResourceDecisionsResponse,
  ResourceDiagnosticsResponse,
  ResourcePolicyConfig,
  ResourceProfilesResponse,
  ResourceStatusResponse,
  ResourceWorkloadsResponse,
  VisualCaptureState,
  ConsumerModuleEntry,
} from "../types/resources";

/**
 * Fase 06.2 — sem fallback HTTP.
 *
 * O endereço genérico anterior (FALLBACK_BASE_URL) não corresponde à
 * comunicação autenticada do projeto e foi removido. No ambiente web o
 * backend nativo não existe: as chamadas falham explicitamente com
 * BackendUnavailableError em vez de tentar um HTTP sem autenticação.
 * O token de sessão nunca sai do Rust — este módulo não o manipula.
 * Todas as respostas passam por validação Zod; payloads inválidos são
 * rejeitados em vez de sofrerem cast genérico (`as T`).
 */
export class BackendUnavailableError extends Error {
  constructor() {
    super(
      "Backend nativo indisponível neste ambiente (web). " +
        "O gerenciamento de recursos exige o aplicativo desktop com o backend local em execução.",
    );
    this.name = "BackendUnavailableError";
  }
}

export class ResourceContractError extends Error {
  constructor(
    public readonly endpoint: string,
    detail: string,
  ) {
    super(`Resposta inválida do backend em ${endpoint}: ${detail}`);
    this.name = "ResourceContractError";
  }
}

async function requestGet<T>(endpoint: string, schema: z.ZodType<T>): Promise<T> {
  if (!isTauriRuntime()) throw new BackendUnavailableError();
  const raw = await invoke<unknown>("backend_fetch", { endpoint });
  const parsed = schema.safeParse(raw);
  if (!parsed.success) {
    throw new ResourceContractError(endpoint, parsed.error.issues.map((i) => i.message).join("; "));
  }
  return parsed.data;
}

async function requestPost<T>(
  endpoint: string,
  body: unknown,
  bodySchema: z.ZodType<unknown> | null,
  responseSchema: z.ZodType<T>,
): Promise<T> {
  if (!isTauriRuntime()) throw new BackendUnavailableError();
  if (bodySchema) {
    const checked = bodySchema.safeParse(body);
    if (!checked.success) {
      throw new ResourceContractError(
        endpoint,
        `corpo da requisição inválido: ${checked.error.issues.map((i) => i.message).join("; ")}`,
      );
    }
  }
  const raw = await invoke<unknown>("backend_post", { endpoint, body: body ?? null });
  const parsed = responseSchema.safeParse(raw);
  if (!parsed.success) {
    throw new ResourceContractError(endpoint, parsed.error.issues.map((i) => i.message).join("; "));
  }
  return parsed.data;
}

const R = "/api/v1/resources";

export const resourcesApi = {
  getStatus: (): Promise<ResourceStatusResponse> =>
    requestGet(`${R}/status`, ResourceStatusResponseSchema),
  getBudget: (): Promise<ResourceBudgetResponse> =>
    requestGet(`${R}/budget`, ResourceBudgetResponseSchema),
  getProfiles: (): Promise<ResourceProfilesResponse> =>
    requestGet(`${R}/profiles`, ResourceProfilesResponseSchema),
  getDecisions: (limit = 100): Promise<ResourceDecisionsResponse> =>
    requestGet(`${R}/decisions?limit=${limit}`, ResourceDecisionsResponseSchema),
  getWorkloads: (): Promise<ResourceWorkloadsResponse> =>
    requestGet(`${R}/workloads`, ResourceWorkloadsResponseSchema),
  getPolicies: (): Promise<ResourcePolicyConfig> =>
    requestGet(`${R}/policies`, ResourcePolicyConfigSchema),
  getDiagnostics: (): Promise<ResourceDiagnosticsResponse> =>
    requestGet(`${R}/diagnostics`, ResourceDiagnosticsResponseSchema),

  selectProfile: (payload: {
    mode: ProfileSelectionMode;
    profile?: OperationalProfileId;
    custom_profile?: CustomProfileOverrides;
  }): Promise<ResourceStatusResponse> =>
    requestPost(
      `${R}/profile/select`,
      payload,
      ProfileSelectRequestSchema,
      ResourceStatusResponseSchema,
    ),

  updatePolicies: (payload: {
    windows_ram_reserve_mb?: number;
    vram_reserve_mb?: number;
    custom_profile?: CustomProfileOverrides;
  }): Promise<ResourcePolicyConfig> =>
    requestPost(
      `${R}/policies`,
      payload,
      ResourcePolicyUpdateRequestSchema,
      ResourcePolicyConfigSchema,
    ),

  pauseOptional: (): Promise<ResourceStatusResponse> =>
    requestPost(`${R}/pause`, null, null, ResourceStatusResponseSchema),

  resumeOperation: (): Promise<ResourceStatusResponse> =>
    requestPost(`${R}/resume`, null, null, ResourceStatusResponseSchema),

  /**
   * Fase 08.1 (item 11) — informa ao Resource Registry o estado real da
   * sessão de captura visual, para o registro acompanhar a sessão
   * (inativa, inicializando, ativa, suspensa, encerrada) em vez de ficar
   * fixo em ACTIVE/50 MB. O token de sessão nunca sai do Rust: a chamada
   * passa pelo `backend_post` autenticado. Falha aqui nunca quebra a
   * captura — quem chama ignora o erro.
   */
  reportVisualCaptureState: (payload: {
    state: VisualCaptureState;
    ram_mb?: number;
    vram_mb?: number;
    session_id?: string | null;
    /**
     * Fase 08.3 (item 10) — a VRAM enviada é sempre a estimativa
     * fundamentada de `estimateCaptureVramMb` (o frontend não mede
     * VRAM); este campo marca a estimativa como tal no registro, para
     * nunca ser lida como ausência de consumo gráfico.
     */
    vram_estimated?: boolean;
    /**
     * Fase 08.3 (item 10) — geração da sessão de captura que originou
     * a transição; o backend descarta transições atrasadas de uma
     * sessão anterior.
     */
    session_generation?: number | null;
  }): Promise<ConsumerModuleEntry> =>
    requestPost(
      `${R}/consumers/visual_capture/state`,
      {
        state: payload.state,
        ram_mb: payload.ram_mb ?? 0,
        vram_mb: payload.vram_mb ?? 0,
        session_id: payload.session_id ?? null,
        vram_estimated: payload.vram_estimated ?? false,
        session_generation: payload.session_generation ?? null,
      },
      VisualCaptureStateRequestSchema,
      ConsumerModuleEntrySchema,
    ),

  /**
   * Fase 09.2 (§8) — informa ao Resource Registry o estado real da
   * sessão de overlay, para o registro acompanhar a sessão (inativa,
   * inicializando, ativa, suspensa, encerrada) em vez de ficar fixo em
   * PLANNED/0 MB. O overlay negocia como consumidor P3 próprio
   * (`floating_overlay`) — a concessão da captura NUNCA financia o
   * overlay. O token de sessão nunca sai do Rust: a chamada passa pelo
   * `backend_post` autenticado. Falha aqui nunca quebra o overlay — quem
   * chama ignora o erro e cai no fallback local explícito.
   */
  reportFloatingOverlayState: (payload: {
    state: VisualCaptureState;
    ram_mb?: number;
    vram_mb?: number;
    session_id?: string | null;
    vram_estimated?: boolean;
    session_generation?: number | null;
  }): Promise<ConsumerModuleEntry> =>
    requestPost(
      `${R}/consumers/floating_overlay/state`,
      {
        state: payload.state,
        ram_mb: payload.ram_mb ?? 0,
        vram_mb: payload.vram_mb ?? 0,
        session_id: payload.session_id ?? null,
        vram_estimated: payload.vram_estimated ?? false,
        session_generation: payload.session_generation ?? null,
      },
      FloatingOverlayStateRequestSchema,
      ConsumerModuleEntrySchema,
    ),
};

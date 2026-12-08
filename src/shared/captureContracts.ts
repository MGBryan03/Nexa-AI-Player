// ---------------------------------------------------------------------------
// Contratos Zod do Capture Manager — Fase 08.
// Espelham os contratos Rust de src-tauri/src/capture/capture_types.rs (fonte
// de verdade). A versão do contrato é validada literalmente: uma resposta com
// versão diferente é rejeitada em vez de ser aceita com cast inseguro.
// Métricas indisponíveis são `nullable()` — nunca zero como substituto.
// ---------------------------------------------------------------------------

import { z } from "zod";
import type {
  BudgetApplicationResult,
  CaptureCapabilities,
  CaptureConfig,
  CaptureConfigPair,
  CaptureDiagnostics,
  CaptureEventPayload,
  CaptureFrameMetadata,
  CaptureSessionInfo,
  CaptureStatistics,
  CaptureStatus,
  CaptureTransition,
  PreviewFrame,
  PreviewFrameMetadata,
} from "@/types/capture";

export const CAPTURE_CONTRACT_VERSION = "0.8.6" as const;

export const CaptureContractVersionSchema = z.literal(CAPTURE_CONTRACT_VERSION);

export const CaptureStateSchema = z.enum([
  "IDLE",
  "VALIDATING",
  "INITIALIZING",
  "CAPTURING",
  "PAUSED",
  "SUSPENDED",
  "RECONFIGURING",
  "STOPPING",
  "STOPPED",
  "ERROR",
]);

export const CaptureProfileSchema = z.enum([
  "minimal",
  "low",
  "balanced",
  "high",
  "extreme",
  "custom",
]);

export const PixelFormatSchema = z.enum(["bgra8", "rgba8", "unknown"]);

export const FrameAvailabilitySchema = z.enum(["AVAILABLE", "UNAVAILABLE"]);

export const ResourcePressureSchema = z.enum([
  "NORMAL",
  "CONSTRAINED",
  "DEGRADED",
  "CRITICAL",
  "RECOVERING",
  // Fase 08.1 — estados do Resource Engine que o Rust aceita
  // (`ResourcePressure::from_operational_state`): sem eles, um status
  // com INITIALIZING/PAUSED/ERROR seria rejeitado pelo Zod.
  "INITIALIZING",
  "PAUSED",
  "ERROR",
]);

export const CaptureFrameMetadataSchema = z.object({
  frame_id: z.number().int().nonnegative(),
  session_id: z.string().min(1),
  sequence: z.number().int().nonnegative(),
  window_id: z.string().min(1),
  captured_at: z.string(),
  received_at: z.string(),
  processed_at: z.string().nullable(),
  presented_at: z.string().nullable(),
  width: z.number().int().nonnegative(),
  height: z.number().int().nonnegative(),
  pixel_format: PixelFormatSchema,
  // Espaçamento REAL entre linhas: pode ser maior que largura × 4.
  row_pitch: z.number().int().nonnegative(),
  buffer_size: z.number().nonnegative(),
  capture_latency_ms: z.number().nullable(),
  geometry_revision: z.number().int().nonnegative(),
  availability: FrameAvailabilitySchema,
  // Fase 08.1 — métricas do transporte da prévia.
  transfer_latency_ms: z.number().nullable(),
  received_frames: z.number().int().nonnegative(),
  presented_frames: z.number().int().nonnegative(),
});

export const CaptureConfigSchema = z.object({
  profile: CaptureProfileSchema,
  target_fps: z.number().int().min(1).max(60),
  max_width: z.number().int().min(64).max(1920),
  max_height: z.number().int().min(64).max(1920),
  max_buffers: z.number().int().min(1).max(8),
  preserve_aspect_ratio: z.literal(true),
});

export const CaptureSessionInfoSchema = z.object({
  session_id: z.string().min(1),
  window_id: z.string().min(1),
  window_title: z.string().nullable(),
  state: CaptureStateSchema,
  generation: z.number().int().nonnegative(),
  started_at: z.string(),
  source_revision: z.number().int().nonnegative(),
});

export const CaptureStatisticsSchema = z.object({
  capture_fps: z.number().nullable(),
  processing_fps: z.number().nullable(),
  preview_fps: z.number().nullable(),
  dropped_frames: z.number().int().nonnegative(),
  invalid_frames: z.number().int().nonnegative(),
  capture_latency_ms: z.number().nullable(),
  processing_latency_ms: z.number().nullable(),
  frame_age_ms: z.number().int().nonnegative().nullable(),
  buffer_usage: z.number().int().nonnegative(),
  buffer_capacity: z.number().int().nonnegative(),
  allocated_memory_bytes: z.number().nonnegative(),
  session_uptime_ms: z.number().int().nonnegative(),
  reconfigurations: z.number().int().nonnegative(),
  window_ms: z.number().int().nonnegative(),
});

export const CaptureCapabilitiesSchema = z.object({
  supported: z.boolean(),
  platform: z.string(),
  reason: z.string().nullable(),
  wgc_available: z.boolean(),
  d3d11_available: z.boolean(),
  profiles: z.array(CaptureProfileSchema),
  max_buffers: z.number().int().nonnegative(),
});

export const CaptureStatusSchema = z.object({
  contract_version: CaptureContractVersionSchema,
  state: CaptureStateSchema,
  session: CaptureSessionInfoSchema.nullable(),
  config_requested: CaptureConfigSchema,
  config_effective: CaptureConfigSchema,
  resource_state: ResourcePressureSchema,
  manual_paused: z.boolean(),
  /** v0.8.2 — telemetria de recursos indisponível (modo degradado). */
  telemetry_unavailable: z.boolean(),
  revision: z.number().int().nonnegative(),
});

export const CaptureTransitionSchema = z.object({
  from: CaptureStateSchema.nullable(),
  to: CaptureStateSchema,
  reason: z.string(),
  at: z.string(),
  session_id: z.string().nullable(),
  revision: z.number().int().nonnegative(),
});

export const CaptureDiagnosticsSchema = z.object({
  contract_version: CaptureContractVersionSchema,
  status: CaptureStatusSchema,
  statistics: CaptureStatisticsSchema,
  event_history: z.array(CaptureTransitionSchema),
  recent_errors: z.array(z.string()),
  resource_state: ResourcePressureSchema,
});

export const CaptureEventKindSchema = z.enum([
  "state-changed",
  "statistics-updated",
  "configuration-changed",
  "source-lost",
  "error",
  "session-ended",
]);

export const CaptureEventPayloadSchema = z.object({
  event: CaptureEventKindSchema,
  revision: z.number().int().nonnegative(),
  session_id: z.string().nullable(),
  state: CaptureStateSchema.nullable(),
  statistics: CaptureStatisticsSchema.nullable(),
  config: CaptureConfigSchema.nullable(),
  reason: z.string().nullable(),
  at: z.string(),
});

/**
 * Fase 08.1 — metadados do cabeçalho JSON do transporte binário da prévia.
 *
 * É o objeto `metadata` de `[u32 little-endian metadata_len][metadata
 * JSON UTF-8][pixels BGRA8]`. Chaves desconhecidas são ignoradas (o
 * comportamento padrão do Zod), mas os campos listados são obrigatórios:
 * sem `sequence`, `session_id` e `config_generation` não há como ordenar
 * nem validar a prévia antes de desenhar.
 */
export const PreviewFrameMetadataSchema = z.object({
  sequence: z.number().int().nonnegative(),
  session_id: z.string().min(1),
  session_generation: z.number().int().nonnegative(),
  config_generation: z.number().int().nonnegative(),
  captured_at: z.string(),
  received_at: z.string(),
  processed_at: z.string().nullable(),
  presented_at: z.string().nullable(),
  dropped_frames: z.number().int().nonnegative(),
  invalid_frames: z.number().int().nonnegative(),
  capture_fps: z.number().nullable(),
  processing_fps: z.number().nullable(),
  capture_latency_ms: z.number().nullable(),
  processing_latency_ms: z.number().nullable(),
  allocated_memory_bytes: z.number().nonnegative(),
  transfer_latency_ms: z.number().nullable(),
  received_frames: z.number().int().nonnegative(),
  presented_frames: z.number().int().nonnegative(),
});

/**
 * Fase 08.1 — cabeçalho JSON completo do transporte binário da prévia:
 * `{ metadata, width, height, row_pitch }`. Os pixels seguem o cabeçalho
 * no mesmo corpo, sem JSON.
 */
export const PreviewFrameHeaderSchema = z.object({
  metadata: PreviewFrameMetadataSchema,
  width: z.number().int().nonnegative(),
  height: z.number().int().nonnegative(),
  row_pitch: z.number().int().nonnegative(),
});

export const PreviewFrameSchema = z.object({
  metadata: PreviewFrameMetadataSchema,
  width: z.number().int().nonnegative(),
  height: z.number().int().nonnegative(),
  row_pitch: z.number().int().nonnegative(),
  bytes: z.instanceof(Uint8Array),
});

export const CaptureConfigPairSchema = z.object({
  requested: CaptureConfigSchema,
  effective: CaptureConfigSchema,
});

/**
 * Fase 08.4 (item 7) — estimativa de custo de uma sessão, produzida pelo
 * Rust (`capture_estimate_session_cost`), que conhece as dimensões nativas
 * da origem, o frame pool e os recursos efetivamente utilizados. O comando
 * devolve SÓ estes dois campos; chaves extras do Rust são ignoradas (o
 * comportamento padrão do Zod), mas RAM e VRAM são obrigatórias: sem elas
 * não há negociação de orçamento.
 */
export const SessionCostEstimateSchema = z.object({
  ram_bytes: z.number().int().nonnegative(),
  vram_bytes: z.number().int().nonnegative(),
});

export type SessionCostEstimate = z.infer<typeof SessionCostEstimateSchema>;

/**
 * Fase 08.6 (item 6) — tentativa de admissão registrada no Rust
 * (`capture_request_admission` → `CaptureManager::request_admission`).
 * O Admission ID é cunhado pelo Rust e devolvido aqui, junto com a
 * janela vinculada, a configuração SOLICITADA registrada e o custo
 * estimado da captura nas dimensões nativas da origem (o dado de
 * entrada da negociação). O frontend nunca inventa o ID da tentativa
 * no caminho de produção: usa o devolvido por este comando.
 */
export const AdmissionInfoSchema = z.object({
  admission_id: z.string().min(1),
  window_id: z.string().min(1),
  requested: CaptureConfigSchema,
  ram_bytes: z.number().int().nonnegative(),
  vram_bytes: z.number().int().nonnegative(),
});

export type AdmissionInfo = z.infer<typeof AdmissionInfoSchema>;

/**
 * Fase 08.4 (item 13) — confirmação de prévia apresentada. Os quatro
 * campos são OBRIGATÓRIOS no caminho de produção: uma confirmação parcial
 * (sem identidade completa) é rejeitada no frontend antes do IPC — o
 * comando Rust (`capture_note_preview_presented`) também os exige.
 * A identidade vem do cabeçalho binário da prévia, nunca de estado local.
 */
export const PreviewConfirmationSchema = z.object({
  sequence: z.number().int().nonnegative(),
  session_id: z.string().min(1),
  session_generation: z.number().int().nonnegative(),
  config_generation: z.number().int().nonnegative(),
});

export type PreviewConfirmation = z.infer<typeof PreviewConfirmationSchema>;

/**
 * Fase 08.4 (item 7.2) — identidade de uma concessão de orçamento ao
 * aplicar `capture_set_resource_budget`. Todos os campos são opcionais no
 * comando Rust, mas quando presentes o Rust descarta concessões com
 * identidade divergente da sessão ativa ou revisão obsoleta:
 * - `session_id` / `session_generation`: a sessão beneficiada (ausentes
 *   na concessão pré-sessão, negociada antes de `capture_start`);
 * - `budget_revision`: revisão da concessão, cunhada pelo Resource
 *   Management Engine e devolvida na entrada do consumidor;
 * - `backend_session_id`: o motor que concedeu (instância do backend
 *   Python, `snapshot.instanceId`).
 * - `admission_id` (Fase 08.5, item 7): a tentativa única de admissão
 *   que originou a negociação pré-sessão. A concessão pré-sessão é
 *   vinculada a essa tentativa: criada a sessão, a reserva é transferida
 *   para ela; cancelado o início, a reserva é invalidada. O parâmetro é
 *   enviado ao comando Rust com a chave snake_case exata; comandos Rust
 *   que ainda não o declaram ignoram o campo (serde ignora chaves
 *   desconhecidas), então o envio é compatível com o Rust da v0.8.4.
 */
export const CaptureBudgetIdentitySchema = z.object({
  session_id: z
    .string()
    .min(1)
    .refine((s) => s.trim().length > 0, "session_id não pode estar em branco")
    .optional(),
  session_generation: z.number().int().nonnegative().optional(),
  budget_revision: z.number().int().nonnegative().optional(),
  backend_session_id: z
    .string()
    .min(1)
    .refine((s) => s.trim().length > 0, "backend_session_id não pode estar em branco")
    .nullable()
    .optional(),
  admission_id: z
    .string()
    .min(1)
    .refine((s) => s.trim().length > 0, "admission_id não pode estar em branco")
    .optional(),
});

export type CaptureBudgetIdentity = z.infer<typeof CaptureBudgetIdentitySchema>;

/**
 * Fase 08.5 (item 6) — resultado EXPLÍCITO de `capture_set_resource_budget`.
 * O Rust da v0.8.5 passa a diferenciar concessão aplicada, descartada e
 * rejeitada; o frontend SÓ registra aplicação quando o resultado é
 * `applied`. O schema aceita, de forma compatível, todos os formatos que
 * o comando pode devolver:
 * - NOVO (v0.8.5): `{ outcome: "applied" | "discarded" | "rejected",
 *   status?: CaptureStatus | null, reason?: string | null }` — também
 *   aceito com a chave `result` no lugar de `outcome`, e como string
 *   nua (`"applied"` / `"discarded"` / `"rejected"`);
 * - LEGADO (v0.8.4): `CaptureStatus` direto → `applied` com o status;
 * - LEGADO (comando Tauri real): `Ack { ok: true }` ou `null` → `applied`
 *   sem status (`{ ok: false }` → `rejected`).
 * No formato novo, um `status` fora do contrato (ex.: versão divergente)
 * não invalida o resultado: o `outcome` continua valendo e `status`
 * vira `null` — a decisão de aplicar ou não nunca depende do status.
 */
export const BudgetApplicationOutcomeSchema = z.enum(["applied", "discarded", "rejected"]);

function toBudgetApplicationResult(
  outcome: "applied" | "discarded" | "rejected",
  status: unknown,
  reason: string | null,
): BudgetApplicationResult {
  const parsedStatus = CaptureStatusSchema.safeParse(status);
  return {
    outcome,
    status: parsedStatus.success ? parsedStatus.data : null,
    reason,
  };
}

export const BudgetApplicationResultSchema = z.union([
  CaptureStatusSchema.transform((status) => toBudgetApplicationResult("applied", status, null)),
  z
    .object({ ok: z.boolean() })
    .transform(({ ok }) =>
      toBudgetApplicationResult(
        ok ? "applied" : "rejected",
        null,
        ok ? null : "orçamento recusado pelo Capture Manager",
      ),
    ),
  z.null().transform(() => toBudgetApplicationResult("applied", null, null)),
  z
    .object({
      outcome: BudgetApplicationOutcomeSchema,
      status: z.unknown().optional(),
      reason: z.string().nullable().optional(),
    })
    .transform(({ outcome, status, reason }) =>
      toBudgetApplicationResult(outcome, status ?? null, reason ?? null),
    ),
  z
    .object({
      result: BudgetApplicationOutcomeSchema,
      status: z.unknown().optional(),
      reason: z.string().nullable().optional(),
    })
    .transform(({ result, status, reason }) =>
      toBudgetApplicationResult(result, status ?? null, reason ?? null),
    ),
  BudgetApplicationOutcomeSchema.transform((outcome) =>
    toBudgetApplicationResult(outcome, null, null),
  ),
]);

export type BudgetApplicationResultValidated = z.infer<typeof BudgetApplicationResultSchema>;

export type CaptureFrameMetadataValidated = z.infer<typeof CaptureFrameMetadataSchema>;
export type CaptureConfigValidated = z.infer<typeof CaptureConfigSchema>;
export type CaptureSessionInfoValidated = z.infer<typeof CaptureSessionInfoSchema>;
export type CaptureStatisticsValidated = z.infer<typeof CaptureStatisticsSchema>;
export type CaptureCapabilitiesValidated = z.infer<typeof CaptureCapabilitiesSchema>;
export type CaptureStatusValidated = z.infer<typeof CaptureStatusSchema>;
export type CaptureTransitionValidated = z.infer<typeof CaptureTransitionSchema>;
export type CaptureDiagnosticsValidated = z.infer<typeof CaptureDiagnosticsSchema>;
export type CaptureEventPayloadValidated = z.infer<typeof CaptureEventPayloadSchema>;
export type PreviewFrameValidated = z.infer<typeof PreviewFrameSchema>;
export type PreviewFrameMetadataValidated = z.infer<typeof PreviewFrameMetadataSchema>;
export type PreviewFrameHeaderValidated = z.infer<typeof PreviewFrameHeaderSchema>;
export type CaptureConfigPairValidated = z.infer<typeof CaptureConfigPairSchema>;

// Garantia em tempo de compilação: os tipos inferidos dos schemas Zod devem
// ser atribuíveis às interfaces de src/types/capture.ts. Se um schema
// divergir do contrato Rust, o typecheck falha aqui.
type _AssertAssignable<T, U extends T> = true;
type _CheckFrame = _AssertAssignable<CaptureFrameMetadata, CaptureFrameMetadataValidated>;
type _CheckConfig = _AssertAssignable<CaptureConfig, CaptureConfigValidated>;
type _CheckSession = _AssertAssignable<CaptureSessionInfo, CaptureSessionInfoValidated>;
type _CheckStats = _AssertAssignable<CaptureStatistics, CaptureStatisticsValidated>;
type _CheckCapabilities = _AssertAssignable<CaptureCapabilities, CaptureCapabilitiesValidated>;
type _CheckStatus = _AssertAssignable<CaptureStatus, CaptureStatusValidated>;
type _CheckTransition = _AssertAssignable<CaptureTransition, CaptureTransitionValidated>;
type _CheckDiagnostics = _AssertAssignable<CaptureDiagnostics, CaptureDiagnosticsValidated>;
type _CheckEvent = _AssertAssignable<CaptureEventPayload, CaptureEventPayloadValidated>;
type _CheckPreview = _AssertAssignable<PreviewFrame, PreviewFrameValidated>;
type _CheckPreviewMeta = _AssertAssignable<PreviewFrameMetadata, PreviewFrameMetadataValidated>;
type _CheckPair = _AssertAssignable<CaptureConfigPair, CaptureConfigPairValidated>;
type _CheckBudgetResult = _AssertAssignable<
  BudgetApplicationResult,
  BudgetApplicationResultValidated
>;

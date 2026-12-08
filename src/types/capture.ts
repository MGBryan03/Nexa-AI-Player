// ---------------------------------------------------------------------------
// Tipos do Capture Manager — Fase 08.
//
// Espelham os contratos Rust de src-tauri/src/capture/capture_types.rs (fonte
// de verdade). Todos os campos usam snake_case, mesmo padrão dos contratos de
// janelas da Fase 07. Métricas indisponíveis são `number | null` — nunca zero
// como substituto de uma métrica indisponível (item 18).
// ---------------------------------------------------------------------------

export type CaptureState =
  | "IDLE"
  | "VALIDATING"
  | "INITIALIZING"
  | "CAPTURING"
  | "PAUSED"
  | "SUSPENDED"
  | "RECONFIGURING"
  | "STOPPING"
  | "STOPPED"
  | "ERROR";

export type CaptureProfile = "minimal" | "low" | "balanced" | "high" | "extreme" | "custom";

export type PixelFormat = "bgra8" | "rgba8" | "unknown";

export type FrameAvailability = "AVAILABLE" | "UNAVAILABLE";

export type ResourcePressure =
  | "NORMAL"
  | "CONSTRAINED"
  | "DEGRADED"
  | "CRITICAL"
  | "RECOVERING"
  // Fase 08.1 — estados do Resource Engine aceitos pelo Rust.
  | "INITIALIZING"
  | "PAUSED"
  | "ERROR";

export interface CaptureFrameMetadata {
  frame_id: number;
  session_id: string;
  sequence: number;
  window_id: string;
  captured_at: string;
  received_at: string;
  processed_at: string | null;
  presented_at: string | null;
  width: number;
  height: number;
  pixel_format: PixelFormat;
  /** Espaçamento REAL entre linhas — nunca presumido como largura × 4. */
  row_pitch: number;
  buffer_size: number;
  capture_latency_ms: number | null;
  geometry_revision: number;
  availability: FrameAvailability;
  /** Fase 08.1 — latência do transporte da prévia (nulo quando indisponível). */
  transfer_latency_ms: number | null;
  /** Fase 08.1 — quadros recebidos pelo transporte até este quadro. */
  received_frames: number;
  /** Fase 08.1 — quadros apresentados (desenhados) até este quadro. */
  presented_frames: number;
}

/**
 * Fase 08.1 — metadados do cabeçalho JSON do transporte binário da prévia.
 *
 * É o objeto `metadata` de `[u32 LE metadata_len][metadata JSON][pixels
 * BGRA8]` servido por `capture_get_preview_frame`. Ao contrário do
 * `CaptureFrameMetadata` completo, carrega só o necessário para validar e
 * ordenar a prévia: sequência, sessão, gerações e as métricas de
 * latência/contagem do transporte.
 */
export interface PreviewFrameMetadata {
  sequence: number;
  session_id: string;
  /** Geração da sessão ativa no Rust no momento da captura. */
  session_generation: number;
  /** Geração da configuração efetiva no momento da captura. */
  config_generation: number;
  captured_at: string;
  received_at: string;
  processed_at: string | null;
  presented_at: string | null;
  dropped_frames: number;
  invalid_frames: number;
  capture_fps: number | null;
  processing_fps: number | null;
  capture_latency_ms: number | null;
  processing_latency_ms: number | null;
  allocated_memory_bytes: number;
  /** Latência do transporte da prévia (nulo quando indisponível). */
  transfer_latency_ms: number | null;
  /** Quadros recebidos pelo transporte até este quadro. */
  received_frames: number;
  /** Quadros apresentados (desenhados) até este quadro. */
  presented_frames: number;
}

export interface CaptureConfig {
  profile: CaptureProfile;
  target_fps: number;
  max_width: number;
  max_height: number;
  max_buffers: number;
  preserve_aspect_ratio: boolean;
}

export interface CaptureSessionInfo {
  session_id: string;
  window_id: string;
  window_title: string | null;
  state: CaptureState;
  generation: number;
  started_at: string;
  source_revision: number;
}

export interface CaptureStatistics {
  capture_fps: number | null;
  processing_fps: number | null;
  preview_fps: number | null;
  dropped_frames: number;
  invalid_frames: number;
  capture_latency_ms: number | null;
  processing_latency_ms: number | null;
  frame_age_ms: number | null;
  buffer_usage: number;
  buffer_capacity: number;
  allocated_memory_bytes: number;
  session_uptime_ms: number;
  reconfigurations: number;
  window_ms: number;
}

export interface CaptureCapabilities {
  supported: boolean;
  platform: string;
  reason: string | null;
  wgc_available: boolean;
  d3d11_available: boolean;
  profiles: CaptureProfile[];
  max_buffers: number;
}

export interface CaptureStatus {
  contract_version: string;
  state: CaptureState;
  session: CaptureSessionInfo | null;
  config_requested: CaptureConfig;
  config_effective: CaptureConfig;
  resource_state: ResourcePressure;
  manual_paused: boolean;
  /** v0.8.2 — telemetria de recursos indisponível (modo degradado). */
  telemetry_unavailable: boolean;
  revision: number;
}

export interface CaptureTransition {
  from: CaptureState | null;
  to: CaptureState;
  reason: string;
  at: string;
  session_id: string | null;
  revision: number;
}

export interface CaptureDiagnostics {
  contract_version: string;
  status: CaptureStatus;
  statistics: CaptureStatistics;
  event_history: CaptureTransition[];
  recent_errors: string[];
  resource_state: ResourcePressure;
}

export type CaptureEventKind =
  | "state-changed"
  | "statistics-updated"
  | "configuration-changed"
  | "source-lost"
  | "error"
  | "session-ended";

export interface CaptureEventPayload {
  event: CaptureEventKind;
  revision: number;
  session_id: string | null;
  state: CaptureState | null;
  statistics: CaptureStatistics | null;
  config: CaptureConfig | null;
  reason: string | null;
  at: string;
}

export interface PreviewFrame {
  metadata: PreviewFrameMetadata;
  width: number;
  height: number;
  row_pitch: number;
  /** Bytes BGRA8 (`row_pitch = width × 4`, sem padding na prévia). */
  bytes: Uint8Array;
}

export interface CaptureConfigPair {
  requested: CaptureConfig;
  effective: CaptureConfig;
}

/**
 * Fase 08.5 (itens 6 e 7) — resultado EXPLÍCITO da aplicação de uma
 * concessão de orçamento pelo Rust (`capture_set_resource_budget`).
 * Antes, o comando devolvia sucesso (`Ack { ok: true }`) mesmo quando a
 * concessão era descartada como antiga, e o frontend lia "IPC concluiu"
 * como "orçamento aplicado". Agora só `applied` conta como aplicação:
 * `discarded` (identidade divergente ou revisão obsoleta) e `rejected`
 * (recusada) NUNCA atualizam o estado local de orçamento.
 * `status` é o `CaptureStatus` devolvido junto (quando o Rust o inclui);
 * no formato legado (`Ack` ou `CaptureStatus` direto) o resultado é
 * `applied` com o status quando houver.
 */
export type BudgetApplicationOutcome = "applied" | "discarded" | "rejected";

export interface BudgetApplicationResult {
  outcome: BudgetApplicationOutcome;
  status: CaptureStatus | null;
  reason: string | null;
}

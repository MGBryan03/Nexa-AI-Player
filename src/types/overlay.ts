// ---------------------------------------------------------------------------
// Tipos do Overlay Manager — Fase 09.
//
// Espelham os contratos Rust de src-tauri/src/overlay/overlay_types.rs
// (fonte de verdade; o backend Rust está sendo escrito em paralelo — os
// nomes de campos seguem as seções 19 e 20 do PDF da Fase 09 e as
// suposições estão registradas no relatório de entrega). Todos os campos
// usam snake_case, mesmo padrão dos contratos de captura da Fase 08.
// Métricas indisponíveis são `number | null` — nunca zero como substituto
// de uma métrica indisponível (seções 13 e 14.2).
//
// Regra dura da fase: o overlay consome apenas snapshots e metadados
// autorizados — nenhum acesso a pixels (`latest_frame_for_consumer`,
// Frame Buffer, Vision Manager). O Vision Manager permanece desabilitado.
// ---------------------------------------------------------------------------

import type { CaptureProfile, CaptureState, ResourcePressure } from "@/types/capture";

/** Seção 9 — máquina de estados independente do Overlay Manager. */
export type OverlayState =
  | "UNAVAILABLE"
  | "IDLE"
  | "VALIDATING"
  | "INITIALIZING"
  | "VISIBLE"
  | "INTERACTIVE"
  | "HIDDEN"
  | "SUSPENDED"
  | "REPOSITIONING"
  | "STOPPING"
  | "STOPPED"
  | "ERROR";

/** Seção 8 — modos de funcionamento da interface. */
export type OverlayMode = "Informative" | "Interactive" | "Compact";

/** Seção 15 — tema visual do overlay. */
export type OverlayTheme = "dark" | "light";

/** Seção 15 — animações: o padrão é mínimo. Fase 09.1: "none" é o
 * valor efetivo sob DEGRADED (efeitos reduzidos). */
export type OverlayAnimations = "minimal" | "full" | "none";

/**
 * Seção 11.2 — âncora 3×3 relativa à origem autorizada, mais a posição
 * personalizada (`custom`, com deslocamento explícito em
 * `OverlayPositionRequest`).
 */
export type OverlayAnchor =
  | "top-left"
  | "top-center"
  | "top-right"
  | "middle-left"
  | "center"
  | "middle-right"
  | "bottom-left"
  | "bottom-center"
  | "bottom-right"
  | "custom";

/** Seção 13 — disponibilidade da origem autorizada no snapshot. */
export type OverlaySourceStatus = "AVAILABLE" | "UNAVAILABLE" | "MINIMIZED" | "CLOSED";

/** Seção 14 — painéis que o overlay pode exibir. */
export interface OverlayPanels {
  /** Painel de captura — ativo por padrão. */
  capture: boolean;
  /** Painel de hardware — ativo por padrão. */
  hardware: boolean;
  /** Painel de recursos — ativo por padrão. */
  resources: boolean;
  /** Painel de diagnóstico — desativado por padrão. */
  diagnostics: boolean;
}

/**
 * Seção 15 — configuração do overlay, independente da configuração da
 * captura. Padrões do PDF: tema escuro, opacidade 90, margem 12 px
 * lógicos, escala visual 100%, modo informativo, painéis de
 * captura/hardware/recursos ativos, diagnóstico desativado, animações
 * mínimas, ativação automática no startup desabilitada.
 */
export interface OverlayConfig {
  theme: OverlayTheme;
  /** Opacidade dos painéis, 0–100. Padrão 90. */
  opacity: number;
  anchor: OverlayAnchor;
  /** Margem em pixels lógicos. Padrão 12. */
  margin_px: number;
  /** Escala visual em porcentagem, 50–200. Padrão 100. */
  visual_scale: number;
  mode: OverlayMode;
  panels: OverlayPanels;
  animations: OverlayAnimations;
  /** Ativação automática no startup — desabilitada por padrão. */
  auto_start: boolean;
}

/** Par solicitado/efetivo, mesmo padrão de `CaptureConfigPair`. */
export interface OverlayConfigPair {
  requested: OverlayConfig;
  effective: OverlayConfig;
}

/** Seção 15 — configuração padrão do overlay. */
export function defaultOverlayConfig(): OverlayConfig {
  return {
    theme: "dark",
    opacity: 90,
    anchor: "top-left",
    margin_px: 12,
    visual_scale: 100,
    mode: "Informative",
    panels: { capture: true, hardware: true, resources: true, diagnostics: false },
    animations: "minimal",
    auto_start: false,
  };
}

/** Seção 11 — retângulo em coordenadas lógicas. */
export interface OverlayRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * Seção 11/12 — geometria do overlay. O Rust é o responsável pela
 * geometria da janela nativa (conversões DPI incluídas); o frontend só
 * dispõe o conteúdo visual interno. Coordenadas negativas são válidas
 * (monitores à esquerda/acima do principal).
 */
export interface OverlayGeometry {
  /** Posição lógica (superior esquerda) do overlay. */
  x: number;
  y: number;
  width: number;
  height: number;
  /** Coordenadas físicas correspondentes (após escala DPI). */
  physical_x: number;
  physical_y: number;
  physical_width: number;
  physical_height: number;
  /** Escala DPI do monitor onde o overlay está. */
  scale_factor: number;
  monitor_id: string | null;
  monitor_name: string | null;
  /** Área útil do monitor (sem barra de tarefas etc.), em coords lógicas.
   * Fase 09.1 (§10.2): `null` sem monitor confiável. */
  work_area: OverlayRect | null;
  anchor: OverlayAnchor;
  margin_px: number;
  /** Revisão da geometria — ordena alterações de posicionamento. */
  revision: number;
  /** `false` quando a origem está fora da área útil (limites aplicados). */
  within_work_area: boolean;
}

/** Seção 11.2 — pedido de reposicionamento enviado ao Rust. */
export interface OverlayPositionRequest {
  anchor: OverlayAnchor;
  /** Margem em pixels lógicos (omitida = manter a atual). */
  margin_px?: number | undefined;
  /** Deslocamento personalizado — só usado com `anchor: "custom"`. */
  offset_x?: number | null | undefined;
  /** Deslocamento personalizado — só usado com `anchor: "custom"`. */
  offset_y?: number | null | undefined;
}

/**
 * Seção 10 — sessão do overlay. Identificação própria, associada à
 * origem autorizada; nunca transferida silenciosamente para outra origem.
 */
export interface OverlaySessionInfo {
  session_id: string;
  generation: number;
  /** Window ID da origem autorizada. */
  window_id: string;
  window_title: string | null;
  selection_generation: number;
  /** Fase 09.1 (§13.2): tipo da sessão — diagnóstico ou vinculada à
   * captura. */
  kind?: "diagnostic" | "capture_bound" | undefined;
  /** Fase 09.1 (§13.1): horário de criação do processo dono da origem
   * (FILETIME), parte da identidade. */
  process_start_time?: number | undefined;
  capture_session_id: string | null;
  capture_session_generation: number | null;
  geometry_revision: number;
  config_revision: number;
  created_at: string;
  state: OverlayState;
}

/** Seção 19 — capacidades do overlay consultadas ao Rust. */
export interface OverlayCapabilities {
  supported: boolean;
  /** Motivo da indisponibilidade, quando `supported` é `false`. */
  reason: string | null;
  multi_monitor: boolean;
  dpi_aware: boolean;
  transparent_window: boolean;
  /** Frequência máxima de atualização dos indicadores (Hz). */
  max_update_hz: number;
  /**
   * O Vision Manager permanece desabilitado nesta fase: o overlay não
   * consome quadros. `true` aqui seria uma violação da delimitação.
   */
  vision_manager_enabled: boolean;
}

/** Seção 13 — métricas de hardware do snapshot (todas anuláveis). */
export interface OverlayHardwareMetrics {
  cpu_name?: string | null;
  cpu_percent: number | null;
  gpu_name?: string | null;
  gpu_percent: number | null;
  ram_percent: number | null;
  ram_used_mb: number | null;
  ram_total_mb: number | null;
  vram_used_mb: number | null;
  vram_total_mb: number | null;
  cpu_temperature_celsius: number | null;
  gpu_temperature_celsius: number | null;
}

/** Seção 13 — métricas da captura do snapshot (todas anuláveis). */
export interface OverlayCaptureMetrics {
  capture_fps: number | null;
  processing_fps: number | null;
  preview_fps: number | null;
  capture_latency_ms: number | null;
  processing_latency_ms: number | null;
  frame_age_ms: number | null;
  buffer_usage: number | null;
  buffer_capacity: number | null;
}

/** Fase 09.1 (§17) — proveniência/idade/disponibilidade de UM
 * conjunto de métricas, independentes por conjunto. */
export interface OverlayMetricFreshness {
  source: string;
  available: boolean;
  stale: boolean;
  age_ms: number | null;
}

/**
 * Seção 13 — snapshot agregado de dados autorizados. Somente metadados
 * e indicadores — nunca pixels. `sequence` é monotônica dentro da
 * sessão/generation; `generation` invalida snapshots de sessões
 * anteriores.
 */
export interface OverlaySnapshot {
  overlay_session_id: string;
  generation: number;
  sequence: number;
  timestamp: string;
  source_status: OverlaySourceStatus;
  capture_state: CaptureState | null;
  resource_pressure: ResourcePressure;
  hardware: OverlayHardwareMetrics;
  capture: OverlayCaptureMetrics;
  /** Idade dos dados em milissegundos no momento da emissão. */
  data_age_ms: number;
  /** `true` quando a telemetria está defasada — vira indicador de indisponibilidade, nunca 0%. */
  telemetry_stale: boolean;
  telemetry_available: boolean;
  /** Fase 09.1 (§17): atualidade por conjunto de métricas. */
  freshness?:
    | {
        hardware: OverlayMetricFreshness;
        capture: OverlayMetricFreshness;
        resource: OverlayMetricFreshness;
      }
    | undefined;
  warnings: string[];
}

/** Seção 19 — status consultado ao Rust (fonte de verdade do ciclo de vida). */
export interface OverlayStatus {
  state: OverlayState;
  session: OverlaySessionInfo | null;
  config_requested: OverlayConfig;
  config_effective: OverlayConfig;
  geometry: OverlayGeometry | null;
  visible: boolean;
  mode: OverlayMode;
  resource_pressure: ResourcePressure;
  /** Telemetria indisponível/defasada — política conservadora, sem presumir normalidade. */
  telemetry_unavailable: boolean;
  /** Frequência efetiva de atualização dos indicadores (Hz), anulável quando indisponível. */
  effective_update_hz: number | null;
  state_reason: string;
  revision: number;
}

/** Seção 14.4 — monitor listado no diagnóstico. */
export interface OverlayMonitorInfo {
  monitor_id: string;
  name: string;
  scale_factor: number;
  is_primary: boolean;
  work_area: OverlayRect;
}

/** Seção 14.4 — diagnóstico operacional do overlay. */
export interface OverlayDiagnostics {
  state: OverlayState;
  session: {
    session_id: string;
    generation: number;
    window_id: string;
    window_title: string | null;
  } | null;
  telemetry_available: boolean;
  telemetry_stale: boolean;
  /** Idade do último snapshot em ms; `null` quando não há snapshot. */
  snapshot_age_ms: number | null;
  /** Eventos descartados por sessão/generation/sequência antiga. */
  events_discarded: number;
  /** Fase 09.1 (§11): última posição aplicada foi validada contra a
   * posição real da janela. */
  geometry_validated?: boolean | undefined;
  /** Fase 09.1 (§19): estado do encerramento — "running" | "stopping" |
   * "stopped" | "stop_timeout" | "stop_failed". */
  shutdown_state?: string | undefined;
  /** Fase 09.1 (§19): quantas vezes o join da thread de fundo atingiu
   * o timeout. */
  shutdown_timeouts?: number | undefined;
  /** Último erro resumido; detalhes completos ficam na janela principal. */
  last_error: string | null;
  monitors: OverlayMonitorInfo[];
  /** Escala DPI aplicada no monitor atual; `null` quando indisponível. */
  scale_factor: number | null;
  /** Frequência efetiva de atualização (Hz); `null` quando indisponível. */
  effective_update_hz: number | null;
  /** Fase 09.2 (§11): contadores reais do agendador/consulta. */
  snapshots_built?: number | undefined;
  snapshots_emitted?: number | undefined;
  snapshots_coalesced?: number | undefined;
  cache_hits?: number | undefined;
  native_hardware_reads?: number | undefined;
  rejected_snapshots?: number | undefined;
  authorization_checks?: number | undefined;
  /** Fase 09.2 (§11): taxa CONFIGURADA (teto efetivo) em Hz. */
  configured_update_hz?: number | null | undefined;
  /** Fase 09.2 (§11): taxa OBSERVADA (emitidos/tempo) em Hz. */
  observed_update_hz?: number | null | undefined;
  revision: number;
}

/**
 * Identidade de autorização VIGENTE do overlay — espelho do
 * `CaptureAuthorizationIdentity` da Fase 08.6 (item 7.2), sem pixels.
 * A store revalida a identidade carregada por cada evento contra esta
 * identidade antes de aceitá-lo. `null` (ou `authorized: false`) quando
 * não há sessão ativa ou a autorização vigente foi revogada — a ausência
 * já significa "não autorizado". Só leitura.
 *
 * O comando Rust correspondente é `overlay_get_authorization_identity`
 * (não listado no PDF §19; criado por analogia a
 * `vision_get_capture_identity` e implementado em `main.rs`).
 */
export interface OverlayAuthorizationIdentity {
  overlay_session_id: string;
  generation: number;
  window_id: string;
  selection_generation: number;
  /** Fase 09.1 (§13.2): tipo da sessão. */
  kind?: "diagnostic" | "capture_bound" | undefined;
  capture_session_id: string | null;
  capture_session_generation: number | null;
  authorized: boolean;
}

/** Seção 20 — payloads dos eventos `overlay://*` (união discriminada por `event`). */
export type OverlayEventPayload =
  | {
      event: "state-changed";
      session_id: string | null;
      generation: number;
      revision: number;
      state: OverlayState;
      reason: string;
      at: string;
    }
  | {
      event: "snapshot-updated";
      session_id: string | null;
      generation: number;
      revision: number;
      sequence: number;
      snapshot: OverlaySnapshot;
      at: string;
    }
  | {
      event: "geometry-changed";
      session_id: string | null;
      generation: number;
      revision: number;
      geometry: OverlayGeometry;
      at: string;
    }
  | {
      event: "configuration-changed";
      session_id: string | null;
      generation: number;
      revision: number;
      config: OverlayConfig;
      at: string;
    }
  | {
      event: "authorization-revoked";
      session_id: string | null;
      generation: number;
      revision: number;
      reason: string;
      at: string;
    }
  | {
      event: "resource-constrained";
      session_id: string | null;
      generation: number;
      revision: number;
      pressure: ResourcePressure;
      effective_update_hz: number | null;
      reason: string;
      at: string;
    }
  | {
      event: "session-ended";
      session_id: string | null;
      generation: number;
      revision: number;
      reason: string;
      at: string;
    }
  | {
      event: "error";
      session_id: string | null;
      generation: number;
      revision: number;
      reason: string;
      at: string;
    };

/** Nomes dos eventos Tauri do Overlay Manager (seção 20). */
export const OVERLAY_EVENT_NAMES = [
  "overlay://state-changed",
  "overlay://snapshot-updated",
  "overlay://geometry-changed",
  "overlay://configuration-changed",
  "overlay://authorization-revoked",
  "overlay://resource-constrained",
  "overlay://session-ended",
  "overlay://error",
] as const;

export type OverlayEventName = (typeof OVERLAY_EVENT_NAMES)[number];

/**
 * Seção 16 — frequências MÁXIMAS de atualização dos indicadores por
 * perfil de captura (não obrigatórias). Alterações de autorização,
 * ocultação, encerramento e geometria são tratadas por eventos,
 * independentemente desse agendamento.
 */
export const OVERLAY_UPDATE_HZ_BY_PROFILE: Record<CaptureProfile, number> = {
  minimal: 1,
  low: 2,
  balanced: 4,
  high: 5,
  extreme: 10,
  custom: 2,
};

/** Frequência máxima de atualização dos indicadores para um perfil. */
export function maxOverlayUpdateHz(profile: CaptureProfile): number {
  return OVERLAY_UPDATE_HZ_BY_PROFILE[profile];
}

/** Frequência dentro do orçamento do perfil (seção 16). */
export function isUpdateHzWithinBudget(profile: CaptureProfile, hz: number): boolean {
  return Number.isFinite(hz) && hz >= 0 && hz <= maxOverlayUpdateHz(profile);
}

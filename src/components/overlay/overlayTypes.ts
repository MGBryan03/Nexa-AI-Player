/**
 * Fase 09 — tipos de apresentação dos componentes do overlay.
 *
 * Estes tipos descrevem APENAS o que os componentes de `src/components/overlay`
 * precisam para renderizar. São tipos de vista (view models): as páginas
 * adaptam o estado do `useOverlayStore` (outro agente) para estas formas.
 * Nenhum componente do overlay importa o store, o serviço IPC ou os
 * contratos do core — isso mantém a janela flutuante leve e testável com
 * dados simulados, sem montar a estrutura da aplicação principal.
 *
 * Regra do PDF (seções 14.2 e 14.4): métrica indisponível é exibida como
 * "N/D" — nunca como 0% nem como zero. Valores de contagem (eventos
 * descartados) são zero de verdade e exibidos como 0.
 */

/** Modos de funcionamento da interface (PDF, seção 8). */
export type OverlayMode = "informative" | "interactive" | "compact";

export const OVERLAY_MODE_LABELS: Record<OverlayMode, string> = {
  informative: "Informativo",
  interactive: "Interativo",
  compact: "Compacto",
};

/** Estados da máquina de estados do Overlay (PDF, seção 9). */
export type OverlayStateValue =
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

export const OVERLAY_STATE_LABELS: Record<OverlayStateValue, string> = {
  UNAVAILABLE: "Indisponível",
  IDLE: "Inativo",
  VALIDATING: "Validando",
  INITIALIZING: "Inicializando",
  VISIBLE: "Visível",
  INTERACTIVE: "Interativo",
  HIDDEN: "Oculto",
  SUSPENDED: "Suspenso",
  REPOSITIONING: "Reposicionando",
  STOPPING: "Encerrando",
  STOPPED: "Encerrado",
  ERROR: "Erro",
};

/** Pressão operacional (PDF, seção 17.1). */
export type OverlayResourcePressure =
  | "NORMAL"
  | "CONSTRAINED"
  | "DEGRADED"
  | "CRITICAL"
  | "RECOVERING"
  | "PAUSED"
  | "INITIALIZING"
  | "ERROR"
  | "UNKNOWN";

export const OVERLAY_PRESSURE_LABELS: Record<OverlayResourcePressure, string> = {
  NORMAL: "Normal",
  CONSTRAINED: "Restrita",
  DEGRADED: "Degradada",
  CRITICAL: "Crítica",
  RECOVERING: "Recuperando",
  PAUSED: "Pausada",
  INITIALIZING: "Inicializando",
  ERROR: "Erro",
  UNKNOWN: "N/D",
};

/** Disponibilidade da telemetria de recursos. */
export type OverlayTelemetryState = "AVAILABLE" | "STALE" | "UNAVAILABLE";

export const OVERLAY_TELEMETRY_LABELS: Record<OverlayTelemetryState, string> = {
  AVAILABLE: "Disponível",
  STALE: "Defasada",
  UNAVAILABLE: "Indisponível",
};

export type OverlayTheme = "dark" | "light";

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

export const OVERLAY_ANCHOR_LABELS: Record<OverlayAnchor, string> = {
  "top-left": "Superior esquerda",
  "top-center": "Superior central",
  "top-right": "Superior direita",
  "middle-left": "Central esquerda",
  center: "Centro",
  "middle-right": "Central direita",
  "bottom-left": "Inferior esquerda",
  "bottom-center": "Inferior central",
  "bottom-right": "Inferior direita",
  custom: "Personalizada",
};

/** Métricas de hardware do snapshot (PDF, seção 14.2). */
export interface OverlayHardwareMetricsView {
  cpuModel: string | null;
  cpuPercent: number | null;
  gpuModel: string | null;
  gpuPercent: number | null;
  ramUsedMb: number | null;
  ramTotalMb: number | null;
  ramPercent: number | null;
  vramUsedMb: number | null;
  vramTotalMb: number | null;
  vramPercent: number | null;
}
export interface OverlayCaptureMetricsView {
  sourceTitle: string | null;
  sourceWindowId: string | null;
  requestedProfile: string | null;
  effectiveProfile: string | null;
  captureFps: number | null;
  processingFps: number | null;
  previewFps: number | null;
  latencyMs: number | null;
  frameAgeMs: number | null;
  bufferUsage: number | null;
  bufferCapacity: number | null;
}

/** Métricas de desempenho da própria interface (PDF, seção 18). */
export interface OverlayPerformanceView {
  /** Frequência efetiva de atualização dos indicadores do overlay. */
  effectiveRefreshHz: number | null;
  /** Latência de resposta da interface a comandos/eventos. */
  responseLatencyMs: number | null;
}

/** Painel de recursos (PDF, seção 14.3). */
export interface OverlayResourceView {
  requestedProfile: string | null;
  effectiveProfile: string | null;
  pressure: OverlayResourcePressure;
  overlayRefreshHz: number | null;
  telemetry: OverlayTelemetryState;
  captureState: string | null;
  /** Vision Engine permanece DISABLED nesta fase (PDF, seção 23). */
  visionEngine: "DISABLED";
  alert: string | null;
}

/** Sessão autorizada resumida (PDF, seção 10). */
export interface OverlaySessionView {
  sessionId: string | null;
  generation: number | null;
  windowId: string | null;
  windowTitle: string | null;
  captureSessionId: string | null;
  createdAt: string | null;
  state: OverlayStateValue | null;
}

/** Painel de diagnóstico (PDF, seção 14.4). */
export interface OverlayDiagnosticsView {
  state: OverlayStateValue | null;
  sessionSummary: string | null;
  telemetry: OverlayTelemetryState;
  /** Idade do snapshot mais recente, em milissegundos. */
  snapshotAgeMs: number | null;
  /** Eventos descartados (contador real — zero é um valor válido). */
  discardedEvents: number;
  /** Resumo do último erro; detalhes completos ficam na janela principal. */
  lastError: string | null;
  monitor: string | null;
  /** Escala DPI aplicada. */
  dpiScale: number | null;
  effectiveRefreshHz: number | null;
}

/** Preferências visuais do overlay (PDF, seção 15). */
export interface OverlayAppearance {
  theme: OverlayTheme;
  /** Opacidade dos painéis, 0,5–1 (padrão 0,9). */
  opacity: number;
  /** Escala visual, 0,75–1,5 (padrão 1). */
  scale: number;
  anchor: OverlayAnchor;
  /** Margem em pixels lógicos (padrão 12). */
  marginPx: number;
  panels: {
    capture: boolean;
    /** Painel de hardware (PDF, seção 14.2). */
    hardware: boolean;
    resources: boolean;
    diagnostics: boolean;
    /** Painel de sessão — resumo da sessão autorizada (PDF, seção 10). */
    session: boolean;
    /** Painel de desempenho da própria interface (PDF, seção 18). */
    performance: boolean;
  };
}

/** Padrões sugeridos pelo PDF (seção 15). */
export function defaultOverlayAppearance(): OverlayAppearance {
  return {
    theme: "dark",
    opacity: 0.9,
    scale: 1,
    anchor: "top-left",
    marginPx: 12,
    panels: {
      capture: true,
      hardware: true,
      resources: true,
      diagnostics: false,
      session: true,
      performance: true,
    },
  };
}

/** Formata um número ou "N/D" quando indisponível (nunca 0%). */
export function formatMetric(value: number | null | undefined, digits = 1, suffix = ""): string {
  if (value === null || value === undefined || Number.isNaN(value)) return "N/D";
  return `${value.toFixed(digits)}${suffix}`;
}

/** Formata FPS (uma casa decimal) ou "N/D". */
export function formatFps(value: number | null | undefined): string {
  return formatMetric(value, 1);
}

/** Formata milissegundos (uma casa decimal) ou "N/D". */
export function formatMs(value: number | null | undefined): string {
  return formatMetric(value, 1, " ms");
}

/** Formata hertz ou "N/D". */
export function formatHz(value: number | null | undefined): string {
  return formatMetric(value, 0, " Hz");
}

/** Formata porcentagem ou "N/D" — nunca 0% para métrica ausente. */
export function formatPercent(value: number | null | undefined): string {
  return formatMetric(value, 0, "%");
}

/** Formata texto ou "N/D" quando vazio. */
export function formatText(value: string | null | undefined): string {
  if (value === null || value === undefined || value.trim() === "") return "N/D";
  return value;
}

/** Formata um perfil (ex.: "balanced" → "Balanced") ou "N/D". */
export function formatProfile(value: string | null | undefined): string {
  if (value === null || value === undefined || value.trim() === "") return "N/D";
  return value.charAt(0).toUpperCase() + value.slice(1).toLowerCase();
}

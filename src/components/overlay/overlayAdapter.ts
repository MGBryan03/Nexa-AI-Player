/**
 * Fase 09 — adaptador entre os contratos do core do overlay
 * (`src/types/overlay.ts`, `src/stores/useOverlayStore.ts`) e os tipos de
 * vista dos componentes (`./overlayTypes.ts`).
 *
 * Os componentes do overlay são propositadamente agnósticos ao store: a
 * adaptação vive aqui, num só lugar, para que uma mudança de contrato
 * exija ajuste apenas neste arquivo e nas páginas.
 *
 * Modos: o core usa "Informative" | "Interactive" | "Compact"; a vista
 * usa minúsculas ("informative" | "interactive" | "compact").
 * Opacidade: o core usa 0–100; a vista usa 0,5–1.
 * Escala: o core usa porcentagem (100); a vista usa fração (1).
 * Painéis: `session` e `performance` são painéis só de vista (resumo da
 * sessão e desempenho da própria interface) — não existem no
 * `OverlayConfig` do core e não são enviados ao Rust; `hardware` e
 * `resources` mapeiam 1:1 para o core.
 */

import type {
  OverlayConfig,
  OverlayDiagnostics as CoreDiagnostics,
  OverlayMode as CoreMode,
  OverlaySessionInfo,
  OverlaySnapshot,
  OverlayStatus,
} from "@/types/overlay";
import {
  defaultOverlayAppearance,
  type OverlayAppearance,
  type OverlayCaptureMetricsView,
  type OverlayDiagnosticsView,
  type OverlayHardwareMetricsView,
  type OverlayMode as ViewMode,
  type OverlayPerformanceView,
  type OverlayResourcePressure,
  type OverlayResourceView,
  type OverlaySessionView,
  type OverlayStateValue,
  type OverlayTelemetryState,
} from "./overlayTypes";

export function coreModeToViewMode(mode: CoreMode): ViewMode {
  if (mode === "Interactive") return "interactive";
  if (mode === "Compact") return "compact";
  return "informative";
}

export function viewModeToCoreMode(mode: ViewMode): CoreMode {
  if (mode === "interactive") return "Interactive";
  if (mode === "compact") return "Compact";
  return "Informative";
}

/** Config do core → aparência de vista (opacidade 0–100 → 0–1, escala % → fração). */
export function coreConfigToAppearance(config: OverlayConfig): OverlayAppearance {
  return {
    theme: config.theme,
    opacity: Math.min(1, Math.max(0.5, config.opacity / 100)),
    scale: Math.min(1.5, Math.max(0.75, config.visual_scale / 100)),
    anchor: config.anchor,
    marginPx: config.margin_px,
    panels: {
      capture: config.panels.capture,
      hardware: config.panels.hardware,
      resources: config.panels.resources,
      diagnostics: config.panels.diagnostics,
      session: true,
      performance: true,
    },
  };
}

/**
 * Aparência de vista → config do core, preservando os campos que a vista
 * não edita (`animations`, `auto_start`, `mode` vem do modo vigente).
 * `session`/`performance` são só de vista e não vão para o Rust.
 */
export function appearanceToCoreConfig(
  appearance: OverlayAppearance,
  base: OverlayConfig,
): OverlayConfig {
  return {
    ...base,
    theme: appearance.theme,
    opacity: Math.round(appearance.opacity * 100),
    anchor: appearance.anchor,
    margin_px: appearance.marginPx,
    visual_scale: Math.round(appearance.scale * 100),
    mode: viewModeToCoreMode(
      // O modo é controlado separadamente (setMode); preserva o vigente.
      coreModeToViewMode(base.mode),
    ),
    panels: {
      capture: appearance.panels.capture,
      hardware: appearance.panels.hardware,
      resources: appearance.panels.resources,
      diagnostics: appearance.panels.diagnostics,
    },
  };
}

export function snapshotToCaptureView(
  snapshot: OverlaySnapshot | null,
  session: OverlaySessionInfo | null,
  profiles?: { requested: string | null; effective: string | null },
): OverlayCaptureMetricsView {
  return {
    sourceTitle: session?.window_title ?? null,
    sourceWindowId: session?.window_id ?? null,
    // O perfil solicitado/efetivo da captura não vem no snapshot do
    // overlay: na janela principal a página preenche a partir do
    // Capture Manager; na janela flutuante (contexto JS isolado, sem o
    // store de captura) fica N/D — nunca um valor presumido.
    requestedProfile: profiles?.requested ?? null,
    effectiveProfile: profiles?.effective ?? null,
    captureFps: snapshot?.capture.capture_fps ?? null,
    processingFps: snapshot?.capture.processing_fps ?? null,
    previewFps: snapshot?.capture.preview_fps ?? null,
    latencyMs: snapshot?.capture.capture_latency_ms ?? null,
    frameAgeMs: snapshot?.capture.frame_age_ms ?? null,
    bufferUsage: snapshot?.capture.buffer_usage ?? null,
    bufferCapacity: snapshot?.capture.buffer_capacity ?? null,
  };
}

export function snapshotToHardwareView(
  snapshot: OverlaySnapshot | null,
): OverlayHardwareMetricsView {
  const hw = snapshot?.hardware;
  return {
    // O snapshot carrega os nomes dos modelos de CPU/GPU quando a fonte
    // os conhece (leitura Win32 no Windows); sem eles, exibe N/D.
    cpuModel: hw?.cpu_name ?? null,
    cpuPercent: hw?.cpu_percent ?? null,
    gpuModel: hw?.gpu_name ?? null,
    gpuPercent: hw?.gpu_percent ?? null,
    ramUsedMb: hw?.ram_used_mb ?? null,
    ramTotalMb: hw?.ram_total_mb ?? null,
    ramPercent: hw?.ram_percent ?? null,
    vramUsedMb: hw?.vram_used_mb ?? null,
    vramTotalMb: hw?.vram_total_mb ?? null,
    vramPercent:
      hw?.vram_used_mb === null ||
      hw?.vram_used_mb === undefined ||
      hw?.vram_total_mb === null ||
      hw?.vram_total_mb === undefined ||
      hw.vram_total_mb === 0
        ? null
        : (hw.vram_used_mb / hw.vram_total_mb) * 100,
  };
}

export function snapshotToResourceView(
  snapshot: OverlaySnapshot | null,
  status: OverlayStatus | null,
  telemetryUnavailable: boolean,
  profiles?: { requested: string | null; effective: string | null },
): OverlayResourceView {
  const pressure: OverlayResourcePressure =
    (snapshot?.resource_pressure as OverlayResourcePressure | undefined) ??
    (status?.resource_pressure as OverlayResourcePressure | undefined) ??
    "UNKNOWN";
  const telemetry: OverlayTelemetryState = telemetryUnavailable
    ? "UNAVAILABLE"
    : snapshot?.telemetry_stale
      ? "STALE"
      : snapshot?.telemetry_available
        ? "AVAILABLE"
        : "UNAVAILABLE";
  const warnings = snapshot?.warnings ?? [];
  return {
    requestedProfile: profiles?.requested ?? null,
    effectiveProfile: profiles?.effective ?? null,
    pressure,
    overlayRefreshHz: status?.effective_update_hz ?? null,
    telemetry,
    captureState: snapshot?.capture_state ?? null,
    visionEngine: "DISABLED",
    alert:
      warnings[0] ??
      (pressure === "CONSTRAINED" || pressure === "DEGRADED"
        ? "Perfil reduzido para preservar recursos."
        : telemetry === "UNAVAILABLE"
          ? "Telemetria indisponível — limites conservadores ativos."
          : null),
  };
}

export function sessionToView(session: OverlaySessionInfo | null): OverlaySessionView {
  return {
    sessionId: session?.session_id ?? null,
    generation: session?.generation ?? null,
    windowId: session?.window_id ?? null,
    windowTitle: session?.window_title ?? null,
    captureSessionId: session?.capture_session_id ?? null,
    createdAt: session?.created_at ?? null,
    state: (session?.state as OverlayStateValue | undefined) ?? null,
  };
}

export function diagnosticsToView(
  diagnostics: CoreDiagnostics | null,
  state: OverlayStateValue | null,
  discardedEvents: number,
): OverlayDiagnosticsView {
  const currentMonitor = diagnostics?.monitors.find((m) => m.is_primary) ?? null;
  const diagSession = diagnostics?.session ?? null;
  return {
    state,
    sessionSummary:
      diagSession === null
        ? null
        : `${diagSession.session_id.slice(0, 8)}… · gen ${diagSession.generation}`,
    telemetry: !diagnostics
      ? "UNAVAILABLE"
      : !diagnostics.telemetry_available
        ? "UNAVAILABLE"
        : diagnostics.telemetry_stale
          ? "STALE"
          : "AVAILABLE",
    snapshotAgeMs: diagnostics?.snapshot_age_ms ?? null,
    discardedEvents,
    lastError: diagnostics?.last_error ?? null,
    monitor: currentMonitor ? `${currentMonitor.name} (principal)` : null,
    dpiScale: diagnostics?.scale_factor ?? null,
    effectiveRefreshHz: diagnostics?.effective_update_hz ?? null,
  };
}

export function statusToPerformanceView(status: OverlayStatus | null): OverlayPerformanceView {
  return {
    effectiveRefreshHz: status?.effective_update_hz ?? null,
    // Latência de resposta da interface: sem medição dedicada no status
    // — N/D até o Rust expor a métrica (ver relatório, limitações).
    responseLatencyMs: null,
  };
}

/** Aparência inicial da página: config vigente do store ou padrão do PDF. */
export function initialAppearance(config: OverlayConfig | null): OverlayAppearance {
  return config ? coreConfigToAppearance(config) : defaultOverlayAppearance();
}

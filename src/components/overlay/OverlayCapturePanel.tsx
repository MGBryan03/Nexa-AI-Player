import { MetricList, MetricRow, OverlayPanelShell } from "./overlayShared";
import { formatFps, formatMs, formatProfile, formatText } from "./overlayTypes";
import type { OverlayCaptureMetricsView } from "./overlayTypes";

/**
 * Fase 09 — painel de captura do overlay (PDF, seção 14.1).
 *
 * Origem, perfil solicitado, perfil efetivo, FPS de captura, FPS de
 * processamento, FPS de prévia, latência, idade do quadro e uso de
 * buffers. Métrica indisponível → "N/D" (nunca 0%).
 */
export function OverlayCapturePanel({
  metrics,
  opacity,
}: {
  metrics: OverlayCaptureMetricsView;
  opacity?: number;
}) {
  const buffer =
    metrics.bufferUsage === null || metrics.bufferCapacity === null
      ? "N/D"
      : `${metrics.bufferUsage}/${metrics.bufferCapacity}`;
  return (
    <OverlayPanelShell title="Capture Monitor" opacity={opacity}>
      <MetricList>
        <MetricRow label="Source" value={formatText(metrics.sourceTitle)} />
        <MetricRow label="Requested Profile" value={formatProfile(metrics.requestedProfile)} />
        <MetricRow label="Effective Profile" value={formatProfile(metrics.effectiveProfile)} />
        <MetricRow label="Capture FPS" value={formatFps(metrics.captureFps)} />
        <MetricRow label="Processing FPS" value={formatFps(metrics.processingFps)} />
        <MetricRow label="Preview FPS" value={formatFps(metrics.previewFps)} />
        <MetricRow label="Latency" value={formatMs(metrics.latencyMs)} />
        <MetricRow label="Frame Age" value={formatMs(metrics.frameAgeMs)} />
        <MetricRow label="Buffer Usage" value={buffer} />
      </MetricList>
    </OverlayPanelShell>
  );
}

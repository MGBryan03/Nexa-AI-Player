import { MetricList, MetricRow, OverlayPanelShell } from "./overlayShared";
import { formatHz, formatMs } from "./overlayTypes";
import type { OverlayPerformanceView } from "./overlayTypes";

/**
 * Fase 09 — painel de desempenho da própria interface (PDF, seção 18).
 *
 * Frequência efetiva do overlay e latência de resposta. A frequência de
 * atualização dos indicadores NÃO é o FPS de captura: são
 * responsabilidades diferentes (PDF, seção 16).
 */
export function OverlayPerformancePanel({
  performance,
  opacity,
}: {
  performance: OverlayPerformanceView;
  opacity?: number;
}) {
  return (
    <OverlayPanelShell title="Overlay Performance" opacity={opacity}>
      <MetricList>
        <MetricRow label="Effective Refresh" value={formatHz(performance.effectiveRefreshHz)} />
        <MetricRow label="Response Latency" value={formatMs(performance.responseLatencyMs)} />
      </MetricList>
      <p className="mt-1.5 text-[11px] leading-relaxed text-slate-400">
        Atualizações suspensas enquanto o overlay estiver oculto.
      </p>
    </OverlayPanelShell>
  );
}

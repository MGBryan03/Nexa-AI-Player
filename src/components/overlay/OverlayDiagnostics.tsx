import { MetricList, MetricRow, OverlayPanelShell } from "./overlayShared";
import {
  OVERLAY_STATE_LABELS,
  OVERLAY_TELEMETRY_LABELS,
  formatHz,
  formatMs,
  formatText,
} from "./overlayTypes";
import type { OverlayDiagnosticsView } from "./overlayTypes";

/**
 * Fase 09 — painel de diagnóstico do overlay (PDF, seção 14.4).
 *
 * Estado do overlay, sessão resumida, telemetria disponível/defasada,
 * idade do snapshot, eventos descartados, último erro resumido, monitores,
 * DPI e frequência efetiva. Detalhes completos dos erros ficam na janela
 * principal — aqui só o resumo.
 */
export function OverlayDiagnostics({
  diagnostics,
  opacity,
}: {
  diagnostics: OverlayDiagnosticsView;
  opacity?: number;
}) {
  return (
    <OverlayPanelShell title="Overlay Diagnostics" opacity={opacity}>
      <MetricList>
        <MetricRow
          label="Overlay State"
          value={diagnostics.state === null ? "N/D" : OVERLAY_STATE_LABELS[diagnostics.state]}
        />
        <MetricRow label="Authorized Session" value={formatText(diagnostics.sessionSummary)} />
        <MetricRow label="Telemetry" value={OVERLAY_TELEMETRY_LABELS[diagnostics.telemetry]} />
        <MetricRow label="Snapshot Age" value={formatMs(diagnostics.snapshotAgeMs)} />
        <MetricRow label="Discarded Events" value={String(diagnostics.discardedEvents)} />
        <MetricRow label="Last Error" value={formatText(diagnostics.lastError)} />
        <MetricRow label="Monitor" value={formatText(diagnostics.monitor)} />
        <MetricRow
          label="DPI Scale"
          value={diagnostics.dpiScale === null ? "N/D" : `${diagnostics.dpiScale.toFixed(2)}×`}
        />
        <MetricRow label="Effective Refresh" value={formatHz(diagnostics.effectiveRefreshHz)} />
      </MetricList>
      <p className="mt-1.5 text-[11px] leading-relaxed text-slate-400">
        Detalhes completos dos erros ficam na janela principal.
      </p>
    </OverlayPanelShell>
  );
}

import { MetricList, MetricRow, OverlayPanelShell } from "./overlayShared";
import {
  OVERLAY_PRESSURE_LABELS,
  OVERLAY_TELEMETRY_LABELS,
  formatHz,
  formatProfile,
  formatText,
} from "./overlayTypes";
import type { OverlayResourceView } from "./overlayTypes";

/**
 * Fase 09 — painel de recursos do overlay (PDF, seção 14.3).
 *
 * Perfil solicitado/efetivo, pressão de recursos, frequência do overlay,
 * telemetria, captura e Vision Engine DISABLED. Quando a telemetria está
 * indisponível, nada aqui presume normalidade: os limites conservadores
 * valem e o painel mostra "Indisponível".
 */
export function OverlayResourcePanel({
  resource,
  opacity,
}: {
  resource: OverlayResourceView;
  opacity?: number;
}) {
  return (
    <OverlayPanelShell
      title="Resource Management"
      opacity={opacity}
      action={
        <span className="rounded-full border border-slate-600/80 bg-slate-800/90 px-2 py-0.5 text-[10px] font-semibold tracking-wide text-slate-200">
          {OVERLAY_PRESSURE_LABELS[resource.pressure]}
        </span>
      }
    >
      <MetricList>
        <MetricRow label="Requested Profile" value={formatProfile(resource.requestedProfile)} />
        <MetricRow label="Effective Profile" value={formatProfile(resource.effectiveProfile)} />
        <MetricRow label="Resource Pressure" value={OVERLAY_PRESSURE_LABELS[resource.pressure]} />
        <MetricRow label="Overlay Refresh" value={formatHz(resource.overlayRefreshHz)} />
        <MetricRow label="Telemetry" value={OVERLAY_TELEMETRY_LABELS[resource.telemetry]} />
        <MetricRow label="Capture" value={formatText(resource.captureState)} />
        <MetricRow label="Vision Engine" value={resource.visionEngine} />
      </MetricList>
      {resource.alert && (
        <p className="mt-1.5 text-[11px] leading-relaxed text-amber-300">{resource.alert}</p>
      )}
    </OverlayPanelShell>
  );
}

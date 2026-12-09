import { MetricList, MetricRow, OverlayPanelShell } from "./overlayShared";
import { formatPercent, formatText } from "./overlayTypes";
import type { OverlayHardwareMetricsView } from "./overlayTypes";

/**
 * Fase 09 — painel de hardware do overlay (PDF, seção 14.2).
 *
 * CPU, GPU, RAM e VRAM do snapshot agregado. Quando uma métrica está
 * indisponível, apresenta N/D — não transforma ausência de informação
 * em utilização de 0%. Os valores do protótipo do PDF são fictícios e
 * servem só como referência de layout.
 */
export function OverlayHardwarePanel({
  hardware,
  opacity,
}: {
  hardware: OverlayHardwareMetricsView;
  opacity?: number;
}) {
  const ram =
    hardware.ramUsedMb === null || hardware.ramTotalMb === null
      ? "N/D"
      : `${(hardware.ramUsedMb / 1024).toFixed(1)} / ${(hardware.ramTotalMb / 1024).toFixed(1)} GB`;
  const vram =
    hardware.vramUsedMb === null || hardware.vramTotalMb === null
      ? "N/D"
      : `${(hardware.vramUsedMb / 1024).toFixed(1)} / ${(hardware.vramTotalMb / 1024).toFixed(1)} GB`;
  return (
    <OverlayPanelShell title="Hardware Monitor" opacity={opacity}>
      <MetricList>
        <MetricRow label="CPU" value={formatText(hardware.cpuModel)} />
        <MetricRow label="CPU Usage" value={formatPercent(hardware.cpuPercent)} />
        <MetricRow label="GPU" value={formatText(hardware.gpuModel)} />
        <MetricRow label="GPU Usage" value={formatPercent(hardware.gpuPercent)} />
        <MetricRow label="RAM" value={ram} />
        <MetricRow label="RAM Usage" value={formatPercent(hardware.ramPercent)} />
        <MetricRow label="VRAM" value={vram} />
        <MetricRow label="VRAM Usage" value={formatPercent(hardware.vramPercent)} />
      </MetricList>
    </OverlayPanelShell>
  );
}

import { MetricList, MetricRow, OverlayPanelShell } from "./overlayShared";
import { OVERLAY_STATE_LABELS, formatText } from "./overlayTypes";
import type { OverlaySessionView } from "./overlayTypes";

/**
 * Fase 09 — painel da sessão autorizada resumida (PDF, seção 10).
 *
 * Identificação própria da sessão de overlay associada à origem
 * autorizada. Nenhum detalhe de autorização é persistido como
 * preferência permanente.
 */
export function OverlaySessionPanel({
  session,
  opacity,
}: {
  session: OverlaySessionView;
  opacity?: number;
}) {
  const shortId =
    session.sessionId === null
      ? "N/D"
      : session.sessionId.length > 12
        ? `${session.sessionId.slice(0, 8)}…`
        : session.sessionId;
  return (
    <OverlayPanelShell title="Authorized Session" opacity={opacity}>
      <MetricList>
        <MetricRow label="Session ID" value={shortId} />
        <MetricRow
          label="Generation"
          value={session.generation === null ? "N/D" : String(session.generation)}
        />
        <MetricRow label="Window" value={formatText(session.windowTitle ?? session.windowId)} />
        <MetricRow label="Capture Session" value={formatText(session.captureSessionId)} />
        <MetricRow label="Created At" value={formatText(session.createdAt)} />
        <MetricRow
          label="State"
          value={session.state === null ? "N/D" : OVERLAY_STATE_LABELS[session.state]}
        />
      </MetricList>
    </OverlayPanelShell>
  );
}

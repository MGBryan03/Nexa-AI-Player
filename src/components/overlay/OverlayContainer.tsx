import { OverlayHeader } from "./OverlayHeader";
import { OverlayCapturePanel } from "./OverlayCapturePanel";
import { OverlayHardwarePanel } from "./OverlayHardwarePanel";
import { OverlayPerformancePanel } from "./OverlayPerformancePanel";
import { OverlayResourcePanel } from "./OverlayResourcePanel";
import { OverlaySessionPanel } from "./OverlaySessionPanel";
import { OverlayDiagnostics } from "./OverlayDiagnostics";
import { formatFps, formatProfile, formatText } from "./overlayTypes";
import type {
  OverlayAppearance,
  OverlayCaptureMetricsView,
  OverlayDiagnosticsView,
  OverlayHardwareMetricsView,
  OverlayMode,
  OverlayPerformanceView,
  OverlayResourceView,
  OverlaySessionView,
  OverlayStateValue,
} from "./overlayTypes";

/**
 * Fase 09 — container leve da janela flutuante (PDF, seções 7 e 18).
 *
 * Monta SOMENTE a rota e os componentes necessários à interface
 * flutuante: cabeçalho e painéis. Não monta o app shell, a sidebar, o
 * topbar nem nenhuma outra estrutura da aplicação principal. Sem
 * gráficos complexos, animações contínuas, blur, partículas ou sombras
 * excessivas; sem cópias dos buffers de captura e sem acesso a pixels.
 *
 * Modos (PDF, seção 8):
 * - Informativo (padrão): somente leitura, sem capturar foco.
 * - Interativo: ativado explicitamente; permite reorganizar painéis,
 *   ajustar configurações e reposicionar dentro dos limites.
 * - Compacto: só estado da sessão, perfil efetivo, FPS processados e
 *   alertas essenciais.
 */
export function OverlayContainer({
  mode,
  appearance,
  state,
  capture,
  hardware,
  performance,
  resource,
  session,
  diagnostics,
}: {
  mode: OverlayMode;
  appearance: OverlayAppearance;
  state: OverlayStateValue | null;
  capture: OverlayCaptureMetricsView;
  hardware: OverlayHardwareMetricsView;
  performance: OverlayPerformanceView;
  resource: OverlayResourceView;
  session: OverlaySessionView;
  diagnostics: OverlayDiagnosticsView;
}) {
  const { panels, opacity } = appearance;

  if (mode === "compact") {
    return (
      <div
        className="flex min-h-screen flex-col gap-2 bg-transparent p-2 text-slate-100"
        style={{ transform: `scale(${appearance.scale})`, transformOrigin: "top left" }}
        data-overlay-mode="compact"
      >
        <OverlayHeader state={state} mode={mode} sessionShortId={session.sessionId} />
        <section
          className="rounded-lg border border-slate-700/60 bg-slate-950/85 px-3 py-2"
          style={{ opacity }}
          aria-label="Resumo compacto"
        >
          <dl className="space-y-1 text-xs">
            <div className="flex items-baseline justify-between gap-2">
              <dt className="text-slate-400">Effective Profile</dt>
              <dd className="font-mono text-slate-100">
                {formatProfile(resource.effectiveProfile)}
              </dd>
            </div>
            <div className="flex items-baseline justify-between gap-2">
              <dt className="text-slate-400">Processing FPS</dt>
              <dd className="font-mono text-slate-100">{formatFps(capture.processingFps)}</dd>
            </div>
          </dl>
          {resource.alert && (
            <p className="mt-1.5 text-[11px] leading-relaxed text-amber-300">{resource.alert}</p>
          )}
          {diagnostics.lastError && (
            <p className="mt-1 text-[11px] leading-relaxed text-rose-300">
              {formatText(diagnostics.lastError)}
            </p>
          )}
        </section>
      </div>
    );
  }

  return (
    <div
      className="flex min-h-screen flex-col gap-2 bg-transparent p-2 text-slate-100"
      style={{ transform: `scale(${appearance.scale})`, transformOrigin: "top left" }}
      data-overlay-mode={mode}
    >
      <OverlayHeader state={state} mode={mode} sessionShortId={session.sessionId} />
      {mode === "interactive" && (
        <p className="rounded-lg border border-cyan-500/45 bg-cyan-500/10 px-3 py-1.5 text-[11px] leading-relaxed text-cyan-200">
          Modo interativo: reorganize os painéis, ajuste as configurações e reposicione a interface
          dentro dos limites permitidos. O modo interativo é desativado quando a janela autorizada
          deixa de estar disponível.
        </p>
      )}
      {panels.capture && <OverlayCapturePanel metrics={capture} opacity={opacity} />}
      {panels.hardware && <OverlayHardwarePanel hardware={hardware} opacity={opacity} />}
      {panels.performance && (
        <OverlayPerformancePanel performance={performance} opacity={opacity} />
      )}
      {panels.resources && <OverlayResourcePanel resource={resource} opacity={opacity} />}
      {panels.session && <OverlaySessionPanel session={session} opacity={opacity} />}
      {panels.diagnostics && <OverlayDiagnostics diagnostics={diagnostics} opacity={opacity} />}
    </div>
  );
}

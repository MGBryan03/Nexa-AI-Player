import { useEffect } from "react";
import { useOverlayManager } from "@/hooks/useOverlayManager";
import { useOverlayStore } from "@/stores/useOverlayStore";
import { isTauriRuntime } from "@/shared/backendBridge";
import { OverlayContainer } from "@/components/overlay/OverlayContainer";
import {
  coreConfigToAppearance,
  coreModeToViewMode,
  diagnosticsToView,
  snapshotToCaptureView,
  snapshotToHardwareView,
  snapshotToResourceView,
  sessionToView,
  statusToPerformanceView,
} from "@/components/overlay/overlayAdapter";

/**
 * Fase 09 — página da janela flutuante (PDF, seções 7 e 18).
 *
 * Monta SOMENTE os componentes do overlay (container leve): cabeçalho e
 * painéis, a partir dos snapshots autorizados. Não monta o app shell, a
 * sidebar, o topbar nem nenhuma outra estrutura da aplicação principal
 * (o `__root.tsx` não envolve esta rota no AppShell).
 *
 * As duas janelas Tauri possuem contextos JavaScript distintos: o Rust é
 * a fonte de verdade do ciclo de vida — esta janela consome somente
 * snapshots e eventos, sem acessar pixels, Frame Buffer ou Vision Manager.
 *
 * Os perfis de captura não vêm no snapshot do overlay e o store de
 * captura não é assinado nesta janela: eles ficam N/D na vista — nunca
 * um valor presumido. Na janela principal, a OverlayPage preenche os
 * perfis a partir do Capture Manager.
 *
 * No navegador, informa que o overlay nativo está indisponível — nunca
 * simula uma sessão operacional.
 */
export function FloatingOverlayPage() {
  const manager = useOverlayManager();
  const isDesktop = isTauriRuntime();

  const session = useOverlayStore((s) => s.session);
  const overlayState = useOverlayStore((s) => s.overlayState);
  const configRequested = useOverlayStore((s) => s.configRequested);
  const latestSnapshot = useOverlayStore((s) => s.latestSnapshot);
  const interactionMode = useOverlayStore((s) => s.interactionMode);
  const diagnostics = useOverlayStore((s) => s.diagnostics);
  const discardedEvents = useOverlayStore((s) => s.discardedEvents);
  const telemetryUnavailable = useOverlayStore((s) => s.telemetryUnavailable);
  const status = useOverlayStore((s) => s.status);

  // Carrega o estado vigente ao abrir a janela flutuante (o Rust é a
  // fonte de verdade; eventos posteriores chegam pela assinatura do hook).
    useEffect(() => {
    void manager.refresh();
    const t1 = window.setTimeout(() => void manager.refresh(), 250);
    const t2 = window.setTimeout(() => void manager.refresh(), 800);
    const iv = window.setInterval(() => void manager.refresh(), 1000);
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(t2);
      window.clearInterval(iv);
    };
  }, [manager]);

  if (!isDesktop) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-transparent p-4 text-slate-100">
        <p className="max-w-sm text-center text-sm leading-relaxed text-slate-300">
          O overlay nativo está indisponível neste ambiente (navegador). A janela flutuante exige o
          aplicativo desktop no Windows.
        </p>
      </div>
    );
  }

  return (
    <OverlayContainer
      mode={coreModeToViewMode(interactionMode)}
      appearance={coreConfigToAppearance(configRequested)}
      state={overlayState}
      capture={snapshotToCaptureView(latestSnapshot, session)}
      hardware={snapshotToHardwareView(latestSnapshot)}
      performance={statusToPerformanceView(status)}
      resource={snapshotToResourceView(latestSnapshot, status, telemetryUnavailable)}
      session={sessionToView(session)}
      diagnostics={diagnosticsToView(diagnostics, overlayState, discardedEvents)}
    />
  );
}

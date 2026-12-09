import { OverlayCapturePanel } from "./OverlayCapturePanel";
import { OverlayHardwarePanel } from "./OverlayHardwarePanel";
import { OverlayPerformancePanel } from "./OverlayPerformancePanel";
import { OverlayResourcePanel } from "./OverlayResourcePanel";
import { OverlaySessionPanel } from "./OverlaySessionPanel";
import { OverlayHeader } from "./OverlayHeader";
import type { OverlayAppearance } from "./overlayTypes";

/**
 * Fase 09 — prévia do layout do overlay antes da ativação (PDF, seção 22).
 *
 * Monta os painéis com os valores ILUSTRATIVOS do protótipo do PDF
 * (seções 14 e 15) — marcados explicitamente como ilustrativos. Não é
 * telemetria real e nunca deve ser confundida com uma sessão operacional.
 */
const ILLUSTRATIVE_CAPTURE = {
  sourceTitle: "Nexa Test Window",
  sourceWindowId: "janela-de-teste",
  requestedProfile: "balanced",
  effectiveProfile: "low",
  captureFps: 30,
  processingFps: 15,
  previewFps: 10,
  latencyMs: 2.3,
  frameAgeMs: 34,
  bufferUsage: 1,
  bufferCapacity: 3,
};

const ILLUSTRATIVE_HARDWARE = {
  cpuModel: "Intel Core i7-11800H",
  cpuPercent: 18,
  gpuModel: "NVIDIA GTX 1650",
  gpuPercent: 24,
  ramUsedMb: 6554,
  ramTotalMb: 8192,
  ramPercent: 80,
  vramUsedMb: 1229,
  vramTotalMb: 4096,
  vramPercent: 30,
};

const ILLUSTRATIVE_RESOURCE = {
  requestedProfile: "balanced",
  effectiveProfile: "low",
  pressure: "CONSTRAINED" as const,
  overlayRefreshHz: 2,
  telemetry: "AVAILABLE" as const,
  captureState: "ACTIVE",
  visionEngine: "DISABLED" as const,
  alert: "Perfil reduzido para preservar recursos.",
};

const ILLUSTRATIVE_SESSION = {
  sessionId: "overlay-demo",
  generation: 1,
  windowId: "janela-de-teste",
  windowTitle: "Nexa Test Window",
  captureSessionId: "capture-demo",
  createdAt: null,
  state: "VISIBLE" as const,
};

export function OverlayPreview({ appearance }: { appearance: OverlayAppearance }) {
  const { panels, opacity } = appearance;
  return (
    <div className="space-y-2 rounded-lg border border-border bg-background/60 p-3">
      <div className="flex items-center justify-between gap-2">
        <p className="text-xs font-medium text-foreground">Prévia do layout proposto</p>
        <span className="rounded-full border border-amber-500/45 bg-amber-500/15 px-2 py-0.5 text-[10px] font-semibold tracking-wide text-amber-300">
          VALORES ILUSTRATIVOS
        </span>
      </div>
      <div
        className="space-y-2"
        style={{ transform: `scale(${appearance.scale})`, transformOrigin: "top left" }}
      >
        <OverlayHeader state="VISIBLE" mode="informative" sessionShortId="overlay-demo" />
        {panels.capture && <OverlayCapturePanel metrics={ILLUSTRATIVE_CAPTURE} opacity={opacity} />}
        {panels.hardware && (
          <OverlayHardwarePanel hardware={ILLUSTRATIVE_HARDWARE} opacity={opacity} />
        )}
        {panels.resources && (
          <OverlayResourcePanel resource={ILLUSTRATIVE_RESOURCE} opacity={opacity} />
        )}
        {panels.session && <OverlaySessionPanel session={ILLUSTRATIVE_SESSION} opacity={opacity} />}
        {panels.performance && (
          <OverlayPerformancePanel
            performance={{ effectiveRefreshHz: 2, responseLatencyMs: null }}
            opacity={opacity}
          />
        )}
      </div>
      <p className="text-[11px] leading-relaxed text-muted-foreground">
        Protótipo visual com dados fictícios, conforme o PDF da Fase 09 (seções 14 e 15). Serve como
        referência de layout — não é telemetria real.
      </p>
    </div>
  );
}

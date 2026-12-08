import { useState } from "react";
import { Pause, Play, Square } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { useCaptureStore } from "@/stores/useCaptureStore";
import { useWindowStore } from "@/stores/useWindowStore";
import type { CaptureProfile } from "@/types/capture";

const PROFILE_OPTIONS: {
  value: CaptureProfile;
  shortLabel: string;
  detail: string;
  target_fps: number;
  max_width: number;
  max_height: number;
}[] = [
  { value: "minimal", shortLabel: "Minimal", detail: "10 FPS · 320×320", target_fps: 10, max_width: 320, max_height: 320 },
  { value: "low", shortLabel: "Low", detail: "15 FPS · 416×416", target_fps: 15, max_width: 416, max_height: 416 },
  { value: "balanced", shortLabel: "Balanced", detail: "30 FPS · 640×640", target_fps: 30, max_width: 640, max_height: 640 },
  { value: "high", shortLabel: "High", detail: "45 FPS · 640×640", target_fps: 45, max_width: 640, max_height: 640 },
  { value: "extreme", shortLabel: "Extreme", detail: "60 FPS · 960×960", target_fps: 60, max_width: 960, max_height: 960 },
];

const ACTIVE_STATES = ["VALIDATING", "INITIALIZING", "CAPTURING", "PAUSED", "SUSPENDED", "RECONFIGURING"] as const;

export function CaptureControls() {
  const captureState = useCaptureStore((s) => s.captureState);
  const configRequested = useCaptureStore((s) => s.configRequested);
  const configEffective = useCaptureStore((s) => s.configEffective);
  const actionBusy = useCaptureStore((s) => s.actionBusy);
  const available = useCaptureStore((s) => s.available);
  const selected = useWindowStore((s) => s.selected);
  const win = selected?.window ?? null;
  const [authorized, setAuthorized] = useState(false);

  const isActive = (ACTIVE_STATES as readonly string[]).includes(captureState);
  const canStart = available && win !== null && authorized && !isActive && captureState !== "STOPPING";
  const canPause = captureState === "CAPTURING" || captureState === "RECONFIGURING";
  const canResume = captureState === "PAUSED";
  const canStop = isActive || captureState === "ERROR";

  const applyProfile = (profile: CaptureProfile) => {
    const preset = PROFILE_OPTIONS.find((p) => p.value === profile);
    const next = preset
      ? { target_fps: preset.target_fps, max_width: preset.max_width, max_height: preset.max_height }
      : { target_fps: configRequested.target_fps, max_width: configRequested.max_width, max_height: configRequested.max_height };
    void useCaptureStore.getState().updateConfig({
      ...configRequested,
      profile,
      ...next,
      preserve_aspect_ratio: true,
    });
  };

  const start = () => {
    if (!win || !authorized) return;
    void useCaptureStore.getState().startCapture(win.window_id, configRequested, true);
  };

  return (
    <div className="space-y-4">
      <div className="text-xs space-y-1">
        <p className="text-muted-foreground">Janela selecionada</p>
        <p className="font-medium">
          {win
            ? `${win.title || "(sem título)"} · ${win.process_name ?? "processo desconhecido"}`
            : "Nenhuma janela selecionada — selecione uma janela na página Janelas."}
        </p>
        {win && (
          <p className="text-muted-foreground font-mono">
            {win.window_id} · {win.window_bounds.width}×{win.window_bounds.height}
          </p>
        )}
      </div>

      <div className="space-y-2">
        <p className="text-xs font-medium text-foreground">Perfil de captura</p>
        <div className="grid grid-cols-1 gap-1.5" role="radiogroup" aria-label="Perfil de captura">
          {PROFILE_OPTIONS.map((opt) => {
            const active = configRequested.profile === opt.value;
            return (
              <button
                key={opt.value}
                type="button"
                role="radio"
                aria-checked={active}
                disabled={actionBusy}
                onClick={() => applyProfile(opt.value)}
                className={`flex items-center justify-between rounded-md border px-3 py-2 text-left text-xs transition ${
                  active
                    ? "border-primary bg-primary/15 text-foreground font-medium"
                    : "border-border bg-background/60 text-muted-foreground hover:bg-muted/50 hover:text-foreground"
                }`}
              >
                <span>{opt.shortLabel}</span>
                <span className="font-mono text-[11px] opacity-85">{opt.detail}</span>
              </button>
            );
          })}
        </div>
      </div>

      <p className="text-xs text-muted-foreground">
        Configuração efetiva: <strong className="text-foreground">{configEffective.profile}</strong> ·{" "}
        {configEffective.target_fps} FPS · até {configEffective.max_width}×
        {configEffective.max_height} · {configEffective.max_buffers} buffer(s).
      </p>

      <label className="flex items-start gap-3 text-xs text-muted-foreground leading-relaxed">
        <Checkbox
          checked={authorized}
          onCheckedChange={(v) => setAuthorized(v === true)}
          aria-label="Autorizar captura da janela selecionada"
        />
        <span>
          Autorizo a captura da janela selecionada nesta sessão. A autorização é explícíta e não
          inicia nenhuma captura por si só.
        </span>
      </label>

      <div className="flex gap-2">
        <Button size="sm" className="flex-1" disabled={!canStart || actionBusy} onClick={start}>
          <Play /> Iniciar captura
        </Button>
        <Button variant="outline" size="sm" disabled={!canPause || actionBusy} onClick={() => void useCaptureStore.getState().pauseCapture().catch(() => undefined)}>
          <Pause />
        </Button>
        <Button variant="outline" size="sm" disabled={!canResume || actionBusy} onClick={() => void useCaptureStore.getState().resumeCapture().catch(() => undefined)}>
          <Play />
        </Button>
        <Button variant="outline" size="sm" disabled={!canStop || actionBusy} onClick={() => void useCaptureStore.getState().stopCapture().catch(() => undefined)}>
          <Square />
        </Button>
      </div>
    </div>
  );
}

import { useState } from "react";
import { Pause, Play, Square } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Field, Choice } from "@/components/nexa/form-fields";
import { useCaptureStore } from "@/stores/useCaptureStore";
import { useWindowStore } from "@/stores/useWindowStore";
import type { CaptureProfile } from "@/types/capture";

const PROFILE_OPTIONS = [
  { value: "minimal", label: "Minimal · 10 FPS · até 320×320" },
  { value: "low", label: "Low · 15 FPS · até 416×416" },
  { value: "balanced", label: "Balanced · 30 FPS · até 640×640" },
  { value: "high", label: "High · 45 FPS · até 640×640" },
  { value: "extreme", label: "Extreme · 60 FPS · até 960×960" },
];

const ACTIVE_STATES = [
  "VALIDATING",
  "INITIALIZING",
  "CAPTURING",
  "PAUSED",
  "SUSPENDED",
  "RECONFIGURING",
] as const;

/**
 * Fase 08 — controles da captura (itens 10 e 22).
 *
 * A seleção de uma janela para acompanhamento NÃO inicia a captura:
 * o início exige autorização explícita (checkbox) e o clique em
 * "Iniciar captura". A captura nunca migra para outra janela: se a
 * seleção for substituída, o Capture Manager encerra a sessão.
 */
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
  const canStart =
    available && win !== null && authorized && !isActive && captureState !== "STOPPING";
  const canPause = captureState === "CAPTURING" || captureState === "RECONFIGURING";
  const canResume = captureState === "PAUSED";
  const canStop = isActive || captureState === "ERROR";

  const applyProfile = (profile: CaptureProfile) => {
    const limits: Record<
      CaptureProfile,
      { target_fps: number; max_width: number; max_height: number }
    > = {
      minimal: { target_fps: 10, max_width: 320, max_height: 320 },
      low: { target_fps: 15, max_width: 416, max_height: 416 },
      balanced: { target_fps: 30, max_width: 640, max_height: 640 },
      high: { target_fps: 45, max_width: 640, max_height: 640 },
      extreme: { target_fps: 60, max_width: 960, max_height: 960 },
      custom: {
        target_fps: configRequested.target_fps,
        max_width: configRequested.max_width,
        max_height: configRequested.max_height,
      },
    };
    const next = limits[profile];
    void useCaptureStore
      .getState()
      .updateConfig({ ...configRequested, profile, ...next })
      .catch(() => undefined);
  };

  const start = () => {
    if (!win || !authorized) return;
    void useCaptureStore
      .getState()
      .startCapture(win.window_id, configRequested, true)
      .catch(() => undefined);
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

      <Field id="capture-profile" label="Perfil de captura">
        <Choice
          id="capture-profile"
          value={configRequested.profile}
          onChange={(v) => applyProfile(v as CaptureProfile)}
          options={PROFILE_OPTIONS}
        />
      </Field>
      <p className="text-xs text-muted-foreground">
        Configuração efetiva: {configEffective.profile} · {configEffective.target_fps} FPS · até{" "}
        {configEffective.max_width}×{configEffective.max_height} · {configEffective.max_buffers}{" "}
        buffer(s). As resoluções são limites da saída processada, não garantia de captura nativa.
      </p>

      <label className="flex items-start gap-3 text-xs text-muted-foreground leading-relaxed">
        <Checkbox
          checked={authorized}
          onCheckedChange={(v) => setAuthorized(v === true)}
          aria-label="Autorizar captura da janela selecionada"
        />
        <span>
          Autorizo a captura da janela selecionada nesta sessão. A autorização é explícita e não
          inicia nenhuma captura por si só.
        </span>
      </label>

      <div className="flex gap-2">
        <Button
          size="sm"
          className="flex-1"
          disabled={!canStart || actionBusy}
          onClick={start}
          title={
            !available
              ? "Captura nativa indisponível neste ambiente"
              : !win
                ? "Selecione uma janela na página Janelas"
                : !authorized
                  ? "Autorize a captura para iniciar"
                  : "Iniciar captura da janela selecionada"
          }
        >
          <Play /> Iniciar captura
        </Button>
        <Button
          variant="outline"
          size="sm"
          disabled={!canPause || actionBusy}
          onClick={() =>
            void useCaptureStore
              .getState()
              .pauseCapture()
              .catch(() => undefined)
          }
          title="Pausar captura (a pausa manual nunca é anulada automaticamente)"
        >
          <Pause />
        </Button>
        <Button
          variant="outline"
          size="sm"
          disabled={!canResume || actionBusy}
          onClick={() =>
            void useCaptureStore
              .getState()
              .resumeCapture()
              .catch(() => undefined)
          }
          title="Retomar captura"
        >
          <Play />
        </Button>
        <Button
          variant="outline"
          size="sm"
          disabled={!canStop || actionBusy}
          onClick={() =>
            void useCaptureStore
              .getState()
              .stopCapture()
              .catch(() => undefined)
          }
          title="Encerrar captura"
        >
          <Square />
        </Button>
      </div>
      <p className="text-xs text-muted-foreground">
        A captura só observa a janela autorizada: sem gravação automática em disco, sem envio de
        imagens para servidores externos e sem migração silenciosa para outra janela.
      </p>
    </div>
  );
}

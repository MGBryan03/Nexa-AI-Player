import { Eye, EyeOff, LayoutGrid, Play, Square } from "lucide-react";
import { Button } from "@/components/ui/button";
import { OVERLAY_MODE_LABELS } from "./overlayTypes";
import type { OverlayMode, OverlayStateValue } from "./overlayTypes";

/**
 * Fase 09 — controles do overlay (PDF, seções 8 e 22).
 *
 * Iniciar, ocultar, encerrar e alternar o modo. A ativação é explícita:
 * iniciar exige origem autorizada (a validação acontece no Rust; aqui
 * o botão só fica habilitado quando a página informa que há origem).
 * O modo interativo é ativado explicitamente e cai quando a janela
 * autorizada deixa de estar disponível.
 */
export function OverlayControls({
  state,
  mode,
  canStart,
  busy,
  onStart,
  onShow,
  onHide,
  onStop,
  onModeChange,
}: {
  state: OverlayStateValue | null;
  mode: OverlayMode;
  /** Há origem autorizada e nenhuma sessão ativa. */
  canStart: boolean;
  busy: boolean;
  onStart: () => void;
  onShow?: () => void;
  onHide: () => void;
  onStop: () => void;
  onModeChange: (mode: OverlayMode) => void;
}) {
  const isVisible = state === "VISIBLE" || state === "INTERACTIVE";
  const isHiddenOrSuspended = state === "HIDDEN" || state === "SUSPENDED";
  const isActive =
    state !== null &&
    state !== "IDLE" &&
    state !== "STOPPED" &&
    state !== "UNAVAILABLE" &&
    state !== "ERROR";
  const nextMode: OverlayMode = mode === "interactive" ? "informative" : "interactive";

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap gap-2">
        <Button size="sm" disabled={!canStart || busy} onClick={onStart}>
          <Play /> Iniciar overlay
        </Button>
        <Button
          variant="outline"
          size="sm"
          disabled={!isHiddenOrSuspended || busy || !onShow}
          onClick={onShow}
        >
          <Eye /> Exibir
        </Button>
        <Button variant="outline" size="sm" disabled={!isVisible || busy} onClick={onHide}>
          <EyeOff /> Ocultar
        </Button>
        <Button variant="outline" size="sm" disabled={!isActive || busy} onClick={onStop}>
          <Square /> Encerrar
        </Button>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant="outline"
          size="sm"
          disabled={!isVisible || busy}
          onClick={() => onModeChange(nextMode)}
        >
          <LayoutGrid />
          {mode === "interactive" ? "Sair do modo interativo" : "Ativar modo interativo"}
        </Button>
        <span className="text-xs text-muted-foreground">
          Modo atual: <strong className="text-foreground">{OVERLAY_MODE_LABELS[mode]}</strong>
        </span>
      </div>
      <p className="text-xs leading-relaxed text-muted-foreground">
        O overlay só é iniciado com origem autorizada e validação do Rust. Ocultar suspende as
        atualizações; encerrar invalida a sessão e libera a janela.
      </p>
    </div>
  );
}

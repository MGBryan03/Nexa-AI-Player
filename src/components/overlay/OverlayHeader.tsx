import { OVERLAY_MODE_LABELS, OVERLAY_STATE_LABELS } from "./overlayTypes";
import type { OverlayMode, OverlayStateValue } from "./overlayTypes";
import { cn } from "@/lib/utils";

/**
 * Fase 09 — cabeçalho do overlay (PDF, seção 14).
 *
 * Identificação clara "NEXA", estado da sessão e modo. Somente
 * apresentação: nenhuma ação de captura acontece aqui.
 */
export function OverlayHeader({
  state,
  mode,
  sessionShortId,
}: {
  state: OverlayStateValue | null;
  mode: OverlayMode;
  sessionShortId: string | null;
}) {
  const active = state === "VISIBLE" || state === "INTERACTIVE";
  return (
    <header className="flex items-center justify-between gap-2 rounded-lg border border-slate-700/60 bg-slate-950/85 px-3 py-2">
      <div className="flex items-center gap-2">
        <span className="text-sm font-bold tracking-wide text-slate-100">
          NEXA<span className="text-cyan-400">.</span>
        </span>
        <span className="text-[10px] tracking-wider text-slate-400 uppercase">
          AI Player · Overlay
        </span>
      </div>
      <div className="flex items-center gap-2 text-[11px]">
        <span
          className={cn(
            "rounded-full border px-2 py-0.5 font-semibold tracking-wide",
            active
              ? "border-emerald-500/45 bg-emerald-500/15 text-emerald-300"
              : state === "ERROR"
                ? "border-rose-500/45 bg-rose-500/15 text-rose-300"
                : "border-slate-600/80 bg-slate-800/90 text-slate-200",
          )}
        >
          {state === null ? "N/D" : OVERLAY_STATE_LABELS[state]}
        </span>
        <span className="rounded-full border border-slate-600/80 bg-slate-800/90 px-2 py-0.5 font-semibold tracking-wide text-slate-200">
          {OVERLAY_MODE_LABELS[mode]}
        </span>
        {sessionShortId && (
          <span className="hidden font-mono text-slate-400 sm:inline" title="Sessão do overlay">
            {sessionShortId}
          </span>
        )}
      </div>
    </header>
  );
}

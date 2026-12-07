import React from "react";
import type { WindowInfo, WindowTrackingState } from "@/types/windows";

const STATE_BADGE: Record<string, string> = {
  AVAILABLE: "bg-emerald-500/20 text-emerald-300 border-emerald-500/40",
  MINIMIZED: "bg-amber-500/20 text-amber-300 border-amber-500/40",
  HIDDEN: "bg-slate-500/20 text-slate-300 border-slate-500/40",
  CLOAKED: "bg-violet-500/20 text-violet-300 border-violet-500/40",
  UNAVAILABLE: "bg-rose-500/20 text-rose-300 border-rose-500/40",
  LOST: "bg-red-600/20 text-red-300 border-red-600/40",
};

interface WindowListProps {
  windows: WindowInfo[];
  selectedWindowId: string | null;
  trackingState: WindowTrackingState;
  busy: boolean;
  onSelect: (windowId: string) => void;
}

export const WindowList: React.FC<WindowListProps> = ({
  windows,
  selectedWindowId,
  trackingState,
  busy,
  onSelect,
}) => {
  if (windows.length === 0) {
    return (
      <div className="p-4 rounded-lg bg-slate-900/60 border border-slate-800 text-sm text-slate-400">
        Nenhuma janela externa encontrada com os filtros atuais.
      </div>
    );
  }
  return (
    <ul className="divide-y divide-slate-800 rounded-lg bg-slate-900/60 border border-slate-800 overflow-hidden">
      {windows.map((win) => {
        const isSelected = win.window_id === selectedWindowId;
        return (
          <li key={win.window_id}>
            <button
              type="button"
              disabled={busy}
              onClick={() => onSelect(win.window_id)}
              className={`w-full text-left px-4 py-3 flex flex-wrap items-center gap-3 transition disabled:opacity-50 ${
                isSelected ? "bg-indigo-950/50" : "hover:bg-slate-800/60"
              }`}
            >
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-medium truncate">
                    {win.title.trim() ? win.title : "(sem título)"}
                  </span>
                  <span
                    className={`px-2 py-0.5 rounded-full text-[11px] font-medium border ${
                      STATE_BADGE[win.availability] ?? STATE_BADGE["UNAVAILABLE"]
                    }`}
                  >
                    {win.availability}
                  </span>
                  {win.focused && (
                    <span className="px-2 py-0.5 rounded-full text-[11px] font-medium border bg-sky-500/20 text-sky-300 border-sky-500/40">
                      em foco
                    </span>
                  )}
                </div>
                <div className="text-xs text-slate-400 mt-1 truncate">
                  {win.process_name ?? "processo desconhecido"} · PID {win.pid} · {win.class_name} ·{" "}
                  {win.window_bounds.width}×{win.window_bounds.height} px · {win.dpi} DPI (
                  {Math.round(win.scale_factor * 100)}%)
                  {win.monitor_id ? ` · monitor ${win.monitor_id}` : ""}
                </div>
              </div>
              <span className="text-xs text-slate-400">
                {isSelected ? `Acompanhando (${trackingState})` : "Selecionar"}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
};

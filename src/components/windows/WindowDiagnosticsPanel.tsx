import React from "react";
import type { MonitorInfo, WindowDiagnostics } from "@/types/windows";

interface WindowDiagnosticsPanelProps {
  diagnostics: WindowDiagnostics | null;
  monitors: MonitorInfo[];
}

export const WindowDiagnosticsPanel: React.FC<WindowDiagnosticsPanelProps> = ({
  diagnostics,
  monitors,
}) => {
  const status = diagnostics?.status;
  return (
    <div className="space-y-4">
      <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
        {[
          ["Provedor", status?.provider ?? "—"],
          ["Janelas no inventário", String(status?.inventory_count ?? 0)],
          ["Monitores", String(status?.monitors_count ?? monitors.length)],
          ["Hook nativo", status?.hook_active ? "ativo" : "inativo"],
          ["Intervalo de reconciliação", `${status?.reconciliation_interval_ms ?? 0} ms`],
          ["Descoberta opcional", status?.optional_discovery_suspended ? "suspensa" : "ativa"],
          ["Perfil de recursos", diagnostics?.resource_profile ?? "—"],
          ["Revisão", String(status?.revision ?? 0)],
        ].map(([label, value]) => (
          <div key={label} className="p-3 rounded-lg bg-slate-900/60 border border-slate-800">
            <div className="text-xs text-slate-400">{label}</div>
            <div className="text-sm font-medium mt-1 break-words">{value}</div>
          </div>
        ))}
      </div>

      {status?.last_error && (
        <div className="p-3 rounded-lg bg-rose-950/60 border border-rose-700 text-rose-200 text-sm">
          Último erro: {status.last_error}
        </div>
      )}

      <div className="p-4 rounded-lg bg-slate-900/60 border border-slate-800">
        <h3 className="font-medium mb-2">Monitores</h3>
        {monitors.length === 0 ? (
          <p className="text-sm text-slate-400">Nenhum monitor detectado.</p>
        ) : (
          <ul className="space-y-2 text-sm">
            {monitors.map((m) => (
              <li key={m.monitor_id} className="flex flex-wrap gap-x-4 gap-y-1">
                <span className="font-medium">
                  {m.monitor_id}
                  {m.is_primary ? " (principal)" : ""}
                </span>
                <span className="text-slate-400">
                  {m.width}×{m.height} px em ({m.x}, {m.y}) · área útil {m.work_width}×
                  {m.work_height} em ({m.work_x}, {m.work_y}) · {m.dpi} DPI (
                  {Math.round(m.scale_factor * 100)}%)
                  {m.orientation ? ` · ${m.orientation}` : ""}
                  {m.refresh_rate_hz ? ` · ${m.refresh_rate_hz} Hz` : ""}
                </span>
              </li>
            ))}
          </ul>
        )}
      </div>

      <div className="p-4 rounded-lg bg-slate-900/60 border border-slate-800">
        <h3 className="font-medium mb-2">Histórico de estados (até 200 registros)</h3>
        {!diagnostics || diagnostics.event_history.length === 0 ? (
          <p className="text-sm text-slate-400">Nenhuma transição registrada.</p>
        ) : (
          <ul className="space-y-1 text-sm max-h-64 overflow-y-auto">
            {[...diagnostics.event_history].reverse().map((t, i) => (
              <li key={`${t.at}-${i}`} className="text-slate-300">
                <span className="text-slate-500">{t.at}</span> · {t.from ?? "—"} →{" "}
                <span className="font-medium">{t.to}</span> · {t.reason}
                {t.window_id ? ` (${t.window_id})` : ""}
              </li>
            ))}
          </ul>
        )}
      </div>

      {diagnostics && diagnostics.recent_errors.length > 0 && (
        <div className="p-4 rounded-lg bg-slate-900/60 border border-slate-800">
          <h3 className="font-medium mb-2">Erros recentes</h3>
          <ul className="space-y-1 text-sm text-rose-200">
            {diagnostics.recent_errors.map((e, i) => (
              <li key={i}>{e}</li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
};

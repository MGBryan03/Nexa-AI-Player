import React from "react";
import type { SelectedWindowInfo, WindowGeometryResponse } from "@/types/windows";

interface SelectedWindowPanelProps {
  selected: SelectedWindowInfo;
  geometry: WindowGeometryResponse | null;
  busy: boolean;
  onDeselect: () => void;
}

export const SelectedWindowPanel: React.FC<SelectedWindowPanelProps> = ({
  selected,
  geometry,
  busy,
  onDeselect,
}) => {
  const win = selected.window;
  const bounds = geometry?.window_bounds ?? win.window_bounds;
  const client = geometry?.client_bounds ?? win.client_bounds;
  return (
    <div className="p-4 rounded-lg bg-slate-900/60 border border-slate-800 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold">{win.title.trim() ? win.title : "(sem título)"}</h2>
          <p className="text-xs text-slate-400">
            {win.process_name ?? "processo desconhecido"} · PID {win.pid} · classe {win.class_name}{" "}
            · HWND {win.hwnd}
          </p>
        </div>
        <button
          type="button"
          disabled={busy}
          onClick={onDeselect}
          className="px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 border border-slate-700 disabled:opacity-50"
        >
          Parar de acompanhar
        </button>
      </div>

      <dl className="grid grid-cols-2 sm:grid-cols-4 gap-3 text-sm">
        <div>
          <dt className="text-xs text-slate-400">Estado</dt>
          <dd className="font-medium">{selected.state}</dd>
        </div>
        <div>
          <dt className="text-xs text-slate-400">Disponibilidade</dt>
          <dd className="font-medium">{win.availability}</dd>
        </div>
        <div>
          <dt className="text-xs text-slate-400">Monitor</dt>
          <dd className="font-medium">{win.monitor_id ?? "—"}</dd>
        </div>
        <div>
          <dt className="text-xs text-slate-400">DPI / escala</dt>
          <dd className="font-medium">
            {win.dpi} DPI ({Math.round(win.scale_factor * 100)}%)
          </dd>
        </div>
        <div>
          <dt className="text-xs text-slate-400">Limites externos</dt>
          <dd className="font-medium">
            {bounds.x}, {bounds.y} · {bounds.width}×{bounds.height} px (
            {bounds.unit === "physical_px" ? "físicos" : "lógicos"}, {bounds.coordinate_system})
          </dd>
        </div>
        <div>
          <dt className="text-xs text-slate-400">Área cliente</dt>
          <dd className="font-medium">
            {client.x}, {client.y} · {client.width}×{client.height} px
          </dd>
        </div>
        <div>
          <dt className="text-xs text-slate-400">Validada em</dt>
          <dd className="font-medium text-xs break-all">{selected.selection.validated_at}</dd>
        </div>
        <div>
          <dt className="text-xs text-slate-400">Revisão</dt>
          <dd className="font-medium">{selected.selection.revision}</dd>
        </div>
      </dl>

      <p className="text-xs text-slate-400">
        Captura ainda não implementada nesta fase — o acompanhamento registra geometria, estado e
        monitor da janela selecionada, sem captura de tela ou controle do aplicativo externo.
      </p>
    </div>
  );
};

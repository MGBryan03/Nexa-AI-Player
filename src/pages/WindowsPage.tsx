import React, { useState } from "react";
import { isTauriRuntime } from "@/shared/backendBridge";
import { useWindowManager } from "@/hooks/useWindowManager";
import { useWindowStore } from "@/stores/useWindowStore";
import { WindowList } from "@/components/windows/WindowList";
import { SelectedWindowPanel } from "@/components/windows/SelectedWindowPanel";
import { WindowDiagnosticsPanel } from "@/components/windows/WindowDiagnosticsPanel";
import type { WindowVisibilityFilter } from "@/types/windows";

type WindowsTab = "inventory" | "selected" | "diagnostics";

const TRACKING_BADGE: Record<string, string> = {
  UNSELECTED: "bg-slate-500/20 text-slate-300 border-slate-500/40",
  VALIDATING: "bg-sky-500/20 text-sky-300 border-sky-500/40",
  TRACKING: "bg-emerald-500/20 text-emerald-300 border-emerald-500/40",
  MINIMIZED: "bg-amber-500/20 text-amber-300 border-amber-500/40",
  HIDDEN: "bg-slate-500/20 text-slate-300 border-slate-500/40",
  UNAVAILABLE: "bg-rose-500/20 text-rose-300 border-rose-500/40",
  LOST: "bg-red-600/20 text-red-300 border-red-600/40",
  ERROR: "bg-red-600/20 text-red-300 border-red-600/40",
};

/**
 * Fase 07 — a página não mantém estado operacional próprio nem polling.
 * Inventário, seleção, geometria, monitores e diagnósticos vivem na store
 * Zustand (`useWindowStore`) e chegam pelos eventos `windows://*`; a carga
 * inicial é única (lista + monitores + diagnósticos + seleção). Com os
 * eventos indisponíveis, a última amostra válida é exibida como
 * desatualizada — nenhum mecanismo de coleta paralelo é criado.
 */
export const WindowsPage: React.FC = () => {
  useWindowManager();
  const [activeTab, setActiveTab] = useState<WindowsTab>("inventory");
  const [query, setQuery] = useState("");
  const [visibility, setVisibility] = useState<WindowVisibilityFilter>("all");
  const [includeUntitled, setIncludeUntitled] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);

  const inventory = useWindowStore((state) => state.inventory);
  const inventoryTotal = useWindowStore((state) => state.inventoryTotal);
  const inventoryTruncated = useWindowStore((state) => state.inventoryTruncated);
  const inventoryRevision = useWindowStore((state) => state.inventoryRevision);
  const selected = useWindowStore((state) => state.selected);
  const geometry = useWindowStore((state) => state.geometry);
  const monitors = useWindowStore((state) => state.monitors);
  const status = useWindowStore((state) => state.status);
  const diagnostics = useWindowStore((state) => state.diagnostics);
  const trackingState = useWindowStore((state) => state.trackingState);
  const loading = useWindowStore((state) => state.loading);
  const actionBusy = useWindowStore((state) => state.actionBusy);
  const loadError = useWindowStore((state) => state.error);
  const isStale = useWindowStore((state) => state.isInventoryStale());
  const selectWindow = useWindowStore((state) => state.selectWindow);
  const deselectWindow = useWindowStore((state) => state.deselectWindow);
  const setFilter = useWindowStore((state) => state.setFilter);
  const refreshInventory = useWindowStore((state) => state.refreshInventory);

  const isDesktop = isTauriRuntime();
  const error = actionError ?? loadError;

  const handleSelect = async (windowId: string) => {
    setActionError(null);
    try {
      await selectWindow(windowId);
      setActiveTab("selected");
    } catch (err) {
      const msg =
        typeof err === "string"
          ? err
          : err instanceof Error
            ? err.message
          : typeof err === "object" && err !== null && "message" in err && typeof (err as { message?: unknown }).message === "string"
            ? (err as { message: string }).message
            : "Erro ao selecionar janela.";
      setActionError(msg);
    }
  };

  const handleDeselect = async () => {
    setActionError(null);
    try {
      await deselectWindow();
    } catch (err) {
      const msg =
        typeof err === "string"
          ? err
          : err instanceof Error
            ? err.message
          : typeof err === "object" && err !== null && "message" in err && typeof (err as { message?: unknown }).message === "string"
            ? (err as { message: string }).message
            : "Erro ao desselecionar janela.";
      setActionError(msg);
    }
  };

  const applyFilter = () => {
    setFilter({
      query: query.trim() ? query.trim() : null,
      visibility,
      include_untitled: includeUntitled,
    });
  };

  if (!isDesktop) {
    return (
      <div className="p-6 space-y-6 text-slate-100">
        <div className="border-b border-slate-800 pb-4">
          <h1 className="text-2xl font-semibold tracking-tight">Gerenciamento de Janelas</h1>
          <p className="text-sm text-slate-400">
            Identificação, seleção e acompanhamento de janelas externas no Windows.
          </p>
        </div>
        <div className="p-4 rounded-lg bg-amber-950/60 border border-amber-700 text-amber-200 text-sm">
          Operações nativas indisponíveis neste ambiente (navegador). O gerenciamento de janelas
          externas exige o aplicativo desktop no Windows. A captura visual está disponível na página
          Central de captura, no aplicativo desktop.
        </div>
      </div>
    );
  }

  if (loading && inventory.length === 0) {
    return <div className="p-6 text-slate-300">Carregando inventário de janelas...</div>;
  }

  return (
    <div className="p-6 space-y-6 text-slate-100">
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-slate-800 pb-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Gerenciamento de Janelas</h1>
          <p className="text-sm text-slate-400">
            Inventário de janelas externas, seleção e acompanhamento em tempo real. A captura visual
            da janela selecionada está na página Central de captura.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <span
            className={`px-3 py-1 rounded-full text-xs font-medium border ${
              TRACKING_BADGE[trackingState] ?? TRACKING_BADGE["UNSELECTED"]
            }`}
          >
            Estado: {trackingState}
          </span>
          <span className="px-3 py-1 rounded-full text-xs font-medium border bg-slate-800 text-slate-300 border-slate-700">
            Revisão {inventoryRevision}
          </span>
          <button
            type="button"
            disabled={loading || actionBusy}
            onClick={() => void refreshInventory()}
            className="px-3 py-1.5 rounded-lg text-xs font-medium bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50"
          >
            Atualizar inventário
          </button>
        </div>
      </div>

      {error && (
        <div className="p-3 rounded-lg bg-rose-950/60 border border-rose-700 text-rose-200 text-sm">
          {error}
        </div>
      )}

      {isStale && inventory.length > 0 && (
        <div className="p-3 rounded-lg bg-amber-950/60 border border-amber-700 text-amber-200 text-sm">
          Dados desatualizados — exibindo o último inventário válido. Os eventos nativos estão
          indisponíveis no momento; nenhum polling paralelo é usado para compensar a desconexão.
        </div>
      )}

      {status?.optional_discovery_suspended && (
        <div className="p-3 rounded-lg bg-amber-950/60 border border-amber-700 text-amber-200 text-sm">
          Descoberta opcional suspensa (estado de recursos crítico): só a validação essencial da
          janela acompanhada está ativa.
        </div>
      )}

      <div className="flex flex-wrap gap-2 border-b border-slate-800 pb-2">
        {(
          [
            ["inventory", "Inventário"],
            ["selected", "Janela selecionada"],
            ["diagnostics", "Diagnósticos"],
          ] as [WindowsTab, string][]
        ).map(([tabKey, label]) => (
          <button
            key={tabKey}
            type="button"
            onClick={() => setActiveTab(tabKey)}
            className={`px-3 py-1.5 rounded-lg text-xs font-medium transition ${
              activeTab === tabKey
                ? "bg-slate-800 text-white border border-slate-600"
                : "bg-transparent text-slate-400 border border-transparent hover:bg-slate-800/60"
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {activeTab === "inventory" && (
        <div className="space-y-4">
          <div className="flex flex-wrap items-end gap-3">
            <label className="flex flex-col gap-1 text-xs text-slate-400">
              Buscar (título ou processo)
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") applyFilter();
                }}
                placeholder="ex.: notepad"
                className="px-3 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-sm text-slate-100 w-64"
              />
            </label>
            <label className="flex flex-col gap-1 text-xs text-slate-400">
              Visibilidade
              <select
                value={visibility}
                onChange={(e) => setVisibility(e.target.value as WindowVisibilityFilter)}
                className="px-3 py-1.5 rounded-lg bg-slate-900 border border-slate-700 text-sm text-slate-100"
              >
                <option value="all">Todas</option>
                <option value="visible">Visíveis</option>
                <option value="minimized">Minimizadas</option>
              </select>
            </label>
            <label className="flex items-center gap-2 text-xs text-slate-400 pb-2">
              <input
                type="checkbox"
                checked={includeUntitled}
                onChange={(e) => setIncludeUntitled(e.target.checked)}
              />
              Incluir janelas sem título
            </label>
            <button
              type="button"
              onClick={applyFilter}
              className="px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 border border-slate-700"
            >
              Aplicar filtros
            </button>
            <span className="text-xs text-slate-400 pb-2">
              {inventoryTotal} janela(s) no inventário
              {inventoryTruncated ? " (lista truncada em 500)" : ""}
            </span>
          </div>
          <WindowList
            windows={inventory}
            selectedWindowId={selected?.window.window_id ?? null}
            trackingState={trackingState}
            busy={actionBusy}
            onSelect={(id) => void handleSelect(id)}
          />
        </div>
      )}

      {activeTab === "selected" &&
        (selected ? (
          <SelectedWindowPanel
            selected={selected}
            geometry={geometry}
            busy={actionBusy}
            onDeselect={() => void handleDeselect()}
          />
        ) : (
          <div className="p-4 rounded-lg bg-slate-900/60 border border-slate-800 text-sm text-slate-400">
            Nenhuma janela selecionada. Escolha uma janela na aba Inventário para acompanhar
            movimento, redimensionamento, minimização, troca de monitor e encerramento.
          </div>
        ))}

      {activeTab === "diagnostics" && (
        <WindowDiagnosticsPanel diagnostics={diagnostics} monitors={monitors} />
      )}
    </div>
  );
};

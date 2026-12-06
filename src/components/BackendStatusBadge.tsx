import React from "react";
import { Activity, AlertTriangle, Loader2, PowerOff, RefreshCw } from "lucide-react";
import type { BackendBridgeSnapshot, ConnectionState } from "../shared/backendBridge";

interface BackendStatusBadgeProps {
  snapshot: BackendBridgeSnapshot;
  isStale: boolean;
  isDesktopRuntime: boolean;
  onOpenDiagnostics: () => void;
}

const STATE_META: Record<
  ConnectionState,
  { label: string; badgeClass: string; dotClass: string; Icon: React.ComponentType<{ className?: string }> }
> = {
  CONNECTED: {
    label: "Backend Conectado",
    badgeClass: "border-emerald-500/35 bg-emerald-500/10 text-emerald-300 hover:bg-emerald-500/20",
    dotClass: "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]",
    Icon: Activity,
  },
  STARTING: {
    label: "Iniciando Backend...",
    badgeClass: "border-sky-500/35 bg-sky-500/10 text-sky-300 hover:bg-sky-500/20",
    dotClass: "bg-sky-400 animate-pulse",
    Icon: Loader2,
  },
  CONNECTING: {
    label: "Autenticando IPC...",
    badgeClass: "border-sky-500/35 bg-sky-500/10 text-sky-300 hover:bg-sky-500/20",
    dotClass: "bg-sky-400 animate-pulse",
    Icon: Loader2,
  },
  RECONNECTING: {
    label: "Reconectando...",
    badgeClass: "border-amber-500/40 bg-amber-500/10 text-amber-300 hover:bg-amber-500/20",
    dotClass: "bg-amber-400 animate-ping",
    Icon: RefreshCw,
  },
  ERROR: {
    label: "Falha no Backend",
    badgeClass: "border-rose-500/45 bg-rose-500/15 text-rose-300 hover:bg-rose-500/25",
    dotClass: "bg-rose-400 shadow-[0_0_8px_rgba(251,113,133,0.75)]",
    Icon: AlertTriangle,
  },
  STOPPING: {
    label: "Encerrando...",
    badgeClass: "border-zinc-500/40 bg-zinc-500/10 text-zinc-300 hover:bg-zinc-500/20",
    dotClass: "bg-zinc-400 animate-pulse",
    Icon: Loader2,
  },
  DISCONNECTED: {
    label: "Backend Offline",
    badgeClass: "border-zinc-700/80 bg-zinc-900/70 text-zinc-400 hover:bg-zinc-800/80",
    dotClass: "bg-zinc-500",
    Icon: PowerOff,
  },
};

export const BackendStatusBadge: React.FC<BackendStatusBadgeProps> = ({
  snapshot,
  isStale,
  isDesktopRuntime,
  onOpenDiagnostics,
}) => {
  const effectiveState: ConnectionState = !isDesktopRuntime ? "DISCONNECTED" : snapshot.state;
  const meta = STATE_META[effectiveState];
  const Icon = meta.Icon;

  const spinning =
    effectiveState === "STARTING" ||
    effectiveState === "CONNECTING" ||
    effectiveState === "STOPPING" ||
    effectiveState === "RECONNECTING";

  return (
    <button
      type="button"
      onClick={onOpenDiagnostics}
      data-testid="backend-status-badge"
      title="Abrir Central de Diagnóstico e Telemetria"
      className={`inline-flex items-center gap-2 rounded-full border px-3 py-1 text-xs font-medium transition-all ${meta.badgeClass}`}
    >
      <span className={`h-2 w-2 rounded-full ${meta.dotClass}`} />
      <Icon className={`h-3.5 w-3.5 ${spinning ? "animate-spin" : ""}`} />
      <span>{!isDesktopRuntime ? "Modo Preview Web" : meta.label}</span>
      {effectiveState === "CONNECTED" && snapshot.httpLatencyMs !== null && (
        <span className="rounded bg-black/30 px-1.5 py-0.5 font-mono text-[10px] text-emerald-200">
          {snapshot.httpLatencyMs}ms
        </span>
      )}
      {effectiveState === "CONNECTED" && isStale && (
        <span className="rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] text-amber-200">
          Amostra atrasada
        </span>
      )}
    </button>
  );
};

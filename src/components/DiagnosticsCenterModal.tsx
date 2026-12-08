import React, { useMemo, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  ClipboardCheck,
  Copy,
  Cpu,
  HardDrive,
  Layers,
  Play,
  RefreshCw,
  Server,
  Square,
  Terminal,
  X,
} from "lucide-react";
import type {
  BackendBridgeSnapshot,
  BackendLogEntry,
  HardwareMetricsSnapshot,
  ServiceDescriptor,
  SystemInfoPayload,
} from "../shared/backendBridge";
import type { TelemetrySamplePoint } from "../hooks/useBackendTelemetry";

interface DiagnosticsCenterModalProps {
  open: boolean;
  onClose: () => void;
  snapshot: BackendBridgeSnapshot;
  metrics: HardwareMetricsSnapshot | null;
  history: TelemetrySamplePoint[];
  systemInfo: SystemInfoPayload | null;
  services: ServiceDescriptor[];
  logs: BackendLogEntry[];
  isTelemetryStale: boolean;
  actionBusy: boolean;
  isDesktopRuntime: boolean;
  uptimeSeconds: number | null;
  onStart: () => Promise<void>;
  onStop: () => Promise<void>;
  onRestart: () => Promise<void>;
  onRefreshLogs: () => Promise<void>;
  onBuildReportJson: () => string;
}

function formatUptime(sec: number | null): string {
  if (sec === null || sec < 0) return "--";
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = Math.floor(sec % 60);
  if (h > 0) return `${h}h ${m}m ${s}s`;
  if (m > 0) return `${m}m ${s}s`;
  return `${s}s`;
}

export const DiagnosticsCenterModal: React.FC<DiagnosticsCenterModalProps> = ({
  open,
  onClose,
  snapshot,
  metrics,
  history,
  systemInfo,
  services,
  logs,
  isTelemetryStale,
  actionBusy,
  isDesktopRuntime,
  uptimeSeconds,
  onStart,
  onStop,
  onRestart,
  onRefreshLogs,
  onBuildReportJson,
}) => {
  const [logLevelFilter, setLogLevelFilter] = useState<"ALL" | "INFO" | "WARN" | "ERROR">("ALL");
  const [copied, setCopied] = useState(false);

  const filteredLogs = useMemo(() => {
    if (logLevelFilter === "ALL") return logs;
    return logs.filter((entry) => entry.level.toUpperCase().includes(logLevelFilter));
  }, [logLevelFilter, logs]);

  if (!open) return null;

  const isConnected = snapshot.state === "CONNECTED";
  const isDisconnected = snapshot.state === "DISCONNECTED" || snapshot.state === "ERROR";

  const handleCopyReport = async () => {
    try {
      await navigator.clipboard.writeText(onBuildReportJson());
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2200);
    } catch {
      // Ignora falha de clipboard em ambiente restrito
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label="Central de Diagnóstico e Telemetria"
      data-testid="diagnostics-center-modal"
    >
      <div className="flex max-h-[90vh] w-full max-w-5xl flex-col overflow-hidden rounded-2xl border border-zinc-800 bg-zinc-950 text-zinc-100 shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-zinc-800/90 bg-zinc-900/60 px-6 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 items-center justify-center rounded-xl border border-indigo-500/30 bg-indigo-500/10 text-indigo-400">
              <Server className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-base font-semibold tracking-tight text-white">
                Central de Diagnóstico &amp; Telemetria Local
              </h2>
              <p className="text-xs text-zinc-400">
                Orquestração Rust ↔ Backend Python ({snapshot.host}:{snapshot.port}) • Versão esperada v{snapshot.expectedVersion}
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={handleCopyReport}
              data-testid="copy-diagnostics-report"
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-800/80 px-3 py-1.5 text-xs font-medium text-zinc-200 transition hover:bg-zinc-700"
            >
              {copied ? <ClipboardCheck className="h-3.5 w-3.5 text-emerald-400" /> : <Copy className="h-3.5 w-3.5" />}
              <span>{copied ? "Relatório Copiado!" : "Copiar Relatório Sanitizado"}</span>
            </button>

            <button
              type="button"
              onClick={onClose}
              aria-label="Fechar diagnóstico"
              className="rounded-lg border border-zinc-800 p-1.5 text-zinc-400 transition hover:bg-zinc-800 hover:text-white"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 space-y-5 overflow-y-auto p-6">
          {!isDesktopRuntime && (
            <div className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-4 text-xs text-amber-200">
              Você está executando o frontend em <strong>modo preview web (browser)</strong>. Inicie o aplicativo desktop com{" "}
              <code className="rounded bg-black/40 px-1.5 py-0.5 font-mono">bun run desktop:dev</code> para habilitar o runtime nativo Rust e a telemetria real do Python.
            </div>
          )}

          {snapshot.lastError && (
            <div
              data-testid="backend-diagnostic-error"
              className="rounded-xl border border-rose-500/45 bg-rose-500/10 p-4"
            >
              <div className="flex items-start gap-3">
                <AlertTriangle className="mt-0.5 h-5 w-5 shrink-0 text-rose-400" />
                <div className="space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="rounded bg-rose-500/20 px-2 py-0.5 font-mono text-[11px] font-semibold text-rose-300">
                      {snapshot.lastError.code}
                    </span>
                    <h3 className="text-sm font-semibold text-rose-200">{snapshot.lastError.title}</h3>
                  </div>
                  <p className="text-xs text-rose-200/90">{snapshot.lastError.detail}</p>
                  <p className="text-xs font-medium text-amber-200/95">
                    Ação recomendada: {snapshot.lastError.actionHint}
                  </p>
                </div>
              </div>
            </div>
          )}
          {/* Controles + Camadas da Arquitetura */}
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
            <div className="rounded-xl border border-zinc-800 bg-zinc-900/50 p-4">
              <div className="mb-3 flex items-center justify-between">
                <span className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
                  Controle do Processo Python
                </span>
                <span className="rounded bg-zinc-800 px-2 py-0.5 font-mono text-[11px] text-zinc-300">
                  PID: {snapshot.managedPid ?? "N/A"}
                </span>
              </div>

              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  disabled={!isDesktopRuntime || actionBusy || !isDisconnected}
                  onClick={() => void onStart()}
                  data-testid="btn-backend-start"
                  className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-emerald-500 disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <Play className="h-3.5 w-3.5" />
                  <span>Iniciar</span>
                </button>

                <button
                  type="button"
                  disabled={!isDesktopRuntime || actionBusy}
                  onClick={() => void onRestart()}
                  data-testid="btn-backend-restart"
                  className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-indigo-500 disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${actionBusy ? "animate-spin" : ""}`} />
                  <span>Reiniciar</span>
                </button>

                <button
                  type="button"
                  disabled={!isDesktopRuntime || actionBusy || isDisconnected}
                  onClick={() => void onStop()}
                  data-testid="btn-backend-stop"
                  className="inline-flex items-center gap-1.5 rounded-lg border border-rose-500/40 bg-rose-500/15 px-3 py-1.5 text-xs font-semibold text-rose-200 transition hover:bg-rose-500/25 disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <Square className="h-3.5 w-3.5" />
                  <span>Encerrar</span>
                </button>
              </div>
            </div>

            <div className="rounded-xl border border-zinc-800 bg-zinc-900/50 p-4 lg:col-span-2">
              <div className="mb-3 text-xs font-semibold uppercase tracking-wider text-zinc-400">
                Saúde por Camada da Arquitetura
              </div>
              <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
                <div className="rounded-lg border border-zinc-800/80 bg-zinc-950/80 p-2.5">
                  <div className="text-[11px] text-zinc-400">Estado IPC</div>
                  <div className="mt-1 font-mono text-xs font-semibold text-white">{snapshot.state}</div>
                </div>
                <div className="rounded-lg border border-zinc-800/80 bg-zinc-950/80 p-2.5">
                  <div className="text-[11px] text-zinc-400">Canal WebSocket</div>
                  <div className={`mt-1 font-mono text-xs font-semibold ${snapshot.wsConnected ? "text-emerald-400" : "text-zinc-400"}`}>
                    {snapshot.wsConnected ? "STREAM ATIVO" : "INATIVO"}
                  </div>
                </div>
                <div className="rounded-lg border border-zinc-800/80 bg-zinc-950/80 p-2.5">
                  <div className="text-[11px] text-zinc-400">Latência Local</div>
                  <div className="mt-1 font-mono text-xs font-semibold text-sky-300">
                    {snapshot.httpLatencyMs !== null ? `${snapshot.httpLatencyMs} ms` : "--"}
                  </div>
                </div>
                <div className="rounded-lg border border-zinc-800/80 bg-zinc-950/80 p-2.5">
                  <div className="text-[11px] text-zinc-400">Versão / Uptime</div>
                  <div className="mt-1 font-mono text-xs font-semibold text-zinc-200">
                    v{snapshot.backendVersion ?? "--"} • {formatUptime(uptimeSeconds)}
                  </div>
                </div>
              </div>
            </div>
          </div>

          {/* Telemetria de Hardware em Tempo Real */}
          <div className="rounded-xl border border-zinc-800 bg-zinc-900/40 p-4">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Activity className="h-4 w-4 text-emerald-400" />
                <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-300">
                  Telemetria Real do Sistema (Sem Dados Fictícios)
                </h3>
              </div>
              <div className="flex items-center gap-2 text-[11px] text-zinc-400">
                {systemInfo && (
                  <span>
                    {systemInfo.os} {systemInfo.os_release} ({systemInfo.architecture}) • Python {systemInfo.python_version}
                  </span>
                )}
                {isConnected && (
                  <span
                    className={`rounded px-2 py-0.5 font-medium ${
                      isTelemetryStale ? "bg-amber-500/20 text-amber-300" : "bg-emerald-500/15 text-emerald-300"
                    }`}
                  >
                    {isTelemetryStale ? "Amostra Obsoleta" : "Ao Vivo"}
                  </span>
                )}
              </div>
            </div>

            {!metrics ? (
              <div className="rounded-lg border border-dashed border-zinc-800 py-8 text-center text-xs text-zinc-500">
                Métricas reais indisponíveis enquanto o backend Python não estiver conectado.
              </div>
            ) : (
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
                <div className="rounded-lg border border-zinc-800 bg-zinc-950/90 p-3">
                  <div className="flex items-center justify-between text-xs text-zinc-400">
                    <span>Uso de CPU</span>
                    <Cpu className="h-3.5 w-3.5 text-indigo-400" />
                  </div>
                  <div className="mt-1.5 font-mono text-xl font-bold text-white">
                    {(metrics.cpu_percent ?? 0).toFixed(1)}%
                  </div>
                  <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-zinc-800">
                    <div
                      className="h-full bg-indigo-500 transition-all duration-300"
                      style={{ width: `${Math.min(100, Math.max(0, metrics.cpu_percent))}%` }}
                    />
                  </div>
                  <div className="mt-1.5 text-[11px] text-zinc-500">
                    {systemInfo ? `${systemInfo.cpu_logical_cores} threads lógicas` : `${history.length} amostras`}
                  </div>
                </div>

                <div className="rounded-lg border border-zinc-800 bg-zinc-950/90 p-3">
                  <div className="flex items-center justify-between text-xs text-zinc-400">
                    <span>Memória RAM</span>
                    <Layers className="h-3.5 w-3.5 text-emerald-400" />
                  </div>
                  <div className="mt-1.5 font-mono text-xl font-bold text-white">
                    {(metrics.ram_percent ?? 0).toFixed(1)}%
                  </div>
                  <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-zinc-800">
                    <div
                      className="h-full bg-emerald-500 transition-all duration-300"
                      style={{ width: `${Math.min(100, Math.max(0, metrics.ram_percent))}%` }}
                    />
                  </div>
                  <div className="mt-1.5 text-[11px] text-zinc-500">
                    {((metrics.ram_used_mb ?? 0) / 1024).toFixed(1)} GB / {((metrics.ram_total_mb ?? 0) / 1024).toFixed(1)} GB
                  </div>
                </div>

                <div className="rounded-lg border border-zinc-800 bg-zinc-950/90 p-3">
                  <div className="flex items-center justify-between text-xs text-zinc-400">
                    <span>Armazenamento</span>
                    <HardDrive className="h-3.5 w-3.5 text-sky-400" />
                  </div>
                  <div className="mt-1.5 font-mono text-xl font-bold text-white">
                    {(metrics.disk_percent ?? 0).toFixed(1)}%
                  </div>
                  <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-zinc-800">
                    <div
                      className="h-full bg-sky-500 transition-all duration-300"
                      style={{ width: `${Math.min(100, Math.max(0, metrics.disk_percent))}%` }}
                    />
                  </div>
                  <div className="mt-1.5 text-[11px] text-zinc-500">
                    {(metrics.disk_used_gb ?? 0).toFixed(1)} GB / {(metrics.disk_total_gb ?? 0).toFixed(1)} GB
                  </div>
                </div>

                <div className="rounded-lg border border-zinc-800 bg-zinc-950/90 p-3">
                  <div className="flex items-center justify-between text-xs text-zinc-400">
                    <span>Telemetria de GPU</span>
                    <CheckCircle2 className="h-3.5 w-3.5 text-zinc-500" />
                  </div>
                  <div className="mt-1.5 font-mono text-sm font-semibold text-zinc-300">
                    {metrics.gpu.status}
                  </div>
                  <div className="mt-1.5 text-[11px] text-zinc-500">
                    {metrics.gpu.reason ?? "Monitoramento de GPU não habilitado nesta fase."}
                  </div>
                </div>
              </div>
            )}
          </div>

          {/* Registro de Serviços & Logs Sanitizados */}
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-5">
            <div className="rounded-xl border border-zinc-800 bg-zinc-900/40 p-4 lg:col-span-2">
              <h3 className="mb-3 text-xs font-semibold uppercase tracking-wider text-zinc-300">
                Serviços Internos Registrados
              </h3>
              {services.length === 0 ? (
                <p className="text-xs text-zinc-500">Conecte o backend para listar o registro de serviços.</p>
              ) : (
                <div className="space-y-2">
                  {services.map((svc) => (
                    <div
                      key={svc.name}
                      className="flex items-center justify-between rounded-lg border border-zinc-800/80 bg-zinc-950/80 px-3 py-2"
                    >
                      <div>
                        <div className="font-mono text-xs font-medium text-zinc-200">{svc.name}</div>
                        <div className="text-[11px] text-zinc-500">{svc.description}</div>
                      </div>
                      <span
                        className={`rounded px-2 py-0.5 font-mono text-[10px] font-semibold ${
                          svc.status === "RUNNING"
                            ? "bg-emerald-500/15 text-emerald-300"
                            : "bg-zinc-800 text-zinc-400"
                        }`}
                      >
                        {svc.status}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>

            <div className="flex flex-col rounded-xl border border-zinc-800 bg-zinc-900/40 p-4 lg:col-span-3">
              <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Terminal className="h-4 w-4 text-zinc-400" />
                  <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-300">
                    Logs Sanitizados ({filteredLogs.length})
                  </h3>
                </div>

                <div className="flex items-center gap-1.5">
                  {(["ALL", "INFO", "WARN", "ERROR"] as const).map((lvl) => (
                    <button
                      key={lvl}
                      type="button"
                      onClick={() => setLogLevelFilter(lvl)}
                      className={`rounded px-2 py-0.5 font-mono text-[10px] font-semibold transition ${
                        logLevelFilter === lvl
                          ? "bg-indigo-600 text-white"
                          : "bg-zinc-800 text-zinc-400 hover:bg-zinc-700"
                      }`}
                    >
                      {lvl}
                    </button>
                  ))}
                  <button
                    type="button"
                    onClick={() => void onRefreshLogs()}
                    title="Atualizar logs"
                    className="ml-1 rounded bg-zinc-800 p-1 text-zinc-300 hover:bg-zinc-700"
                  >
                    <RefreshCw className="h-3 w-3" />
                  </button>
                </div>
              </div>

              <div className="h-56 overflow-y-auto rounded-lg border border-zinc-800 bg-black/70 p-2.5 font-mono text-[11px] leading-relaxed">
                {filteredLogs.length === 0 ? (
                  <div className="py-12 text-center text-zinc-500">Nenhum evento registrado para este filtro.</div>
                ) : (
                  filteredLogs.map((entry) => (
                    <div key={entry.id} className="border-b border-zinc-900/90 py-1 last:border-b-0">
                      <span className="text-zinc-500">
                        {new Date(entry.timestampMs).toLocaleTimeString()}
                      </span>{" "}
                      <span
                        className={
                          entry.level.includes("ERR")
                            ? "text-rose-400"
                            : entry.level.includes("WARN")
                              ? "text-amber-300"
                              : "text-sky-400"
                        }
                      >
                        [{entry.level}]
                      </span>{" "}
                      <span className="text-zinc-400">({entry.source})</span>{" "}
                      <span className="text-zinc-200">{entry.message}</span>
                    </div>
                  ))
                )}
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};

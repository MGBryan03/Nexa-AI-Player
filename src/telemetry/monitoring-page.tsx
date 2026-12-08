import { useMemo, useState } from "react";
import {
  Activity,
  Cpu,
  Download,
  Filter,
  HardDrive,
  Play,
  RefreshCw,
  Server,
  Square,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useAppStore } from "@/stores/app-store";
import { downloadJson } from "@/services/local-storage";
import { Panel, PageHeading, EmptyState, Status } from "@/components/nexa/shared";
import { PerformanceChart } from "@/components/nexa/performance-chart";
import { useBackendTelemetry } from "@/hooks/useBackendTelemetry";
import { HardwareTelemetryPanel } from "@/components/HardwareTelemetryPanel";

function fmtFixed(val: unknown, digits = 1): string {
  return typeof val === "number" && Number.isFinite(val) ? val.toFixed(digits) : "0.0";
}

function fmtRound(val: unknown): number {
  return typeof val === "number" && Number.isFinite(val) ? Math.round(val) : 0;
}

export function MonitoringPage() {
  const uiLogs = useAppStore((s) => s.logs);
  const backend = useBackendTelemetry();
  const [level, setLevel] = useState("ALL");
  const [query, setQuery] = useState("");

  const mergedLogs = useMemo(() => {
    const mappedUi = uiLogs.map((l) => ({
      id: `ui-${l.id}`,
      time: l.time,
      level: l.level.toUpperCase(),
      source: l.source,
      message: l.message,
    }));
    const mappedBackend = backend.logs.map((l) => ({
      id: `be-${l.id}`,
      time: new Date(l.timestampMs).toLocaleTimeString(),
      level: l.level.toUpperCase(),
      source: l.source,
      message: l.message,
    }));
    return [...mappedUi, ...mappedBackend];
  }, [backend.logs, uiLogs]);

  const filtered = useMemo(() => {
    const q = query.toLowerCase();
    return mergedLogs.filter(
      (l) =>
        (level === "ALL" || l.level.includes(level)) &&
        `${l.message} ${l.source}`.toLowerCase().includes(q),
    );
  }, [level, mergedLogs, query]);

  const isConnected = backend.snapshot.state === "CONNECTED";
  const isOffline = backend.snapshot.state === "DISCONNECTED" || backend.snapshot.state === "ERROR";

  const httpTone = isConnected
    ? "success"
    : backend.snapshot.state === "ERROR"
      ? "destructive"
      : "warning";

  const httpLabel = isConnected
    ? `Conectado · v${backend.snapshot.backendVersion ?? "0.7.1"}${
        backend.snapshot.httpLatencyMs !== null ? ` (${backend.snapshot.httpLatencyMs}ms)` : ""
      }`
    : backend.snapshot.state;

  const lastCommLabel = backend.telemetry?.timestamp
    ? new Date(backend.telemetry.timestamp).toLocaleTimeString()
    : "Nenhuma";

  return (
    <>
      <PageHeading
        title="Monitoramento"
        description="Telemetria de hardware em tempo real, estado do IPC e eventos sanitizados."
      >
        <div className="flex flex-wrap items-center gap-2">
          {backend.isDesktopRuntime && (
            <>
              <Button
                variant="outline"
                size="sm"
                disabled={backend.actionBusy || !isOffline}
                onClick={() => void backend.startBackend()}
              >
                <Play className="h-3.5 w-3.5" /> Iniciar
              </Button>
              <Button
                variant="outline"
                size="sm"
                disabled={backend.actionBusy}
                onClick={() => void backend.restartBackend()}
              >
                <RefreshCw className={`h-3.5 w-3.5 ${backend.actionBusy ? "animate-spin" : ""}`} />{" "}
                Reiniciar
              </Button>
              <Button
                variant="outline"
                size="sm"
                disabled={backend.actionBusy || isOffline}
                onClick={() => void backend.stopBackend()}
              >
                <Square className="h-3.5 w-3.5" /> Encerrar
              </Button>
            </>
          )}
          <Button
            variant="outline"
            size="sm"
            onClick={() =>
              downloadJson("nexa-diagnostico-sanitizado.json", {
                diagnostics: JSON.parse(backend.buildReportJson()),
                events: filtered,
              })
            }
          >
            <Download /> Exportar diagnóstico
          </Button>
        </div>
      </PageHeading>
      <div className="bottom-grid mt-0 mb-5">
        <Panel title="Recursos do sistema (telemetria real)" icon={Activity}>
          <div className="panel-body space-y-4">
            {backend.metrics ? (
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                <div className="rounded-lg border border-border/60 bg-background/40 p-3">
                  <div className="flex items-center justify-between text-xs text-muted-foreground">
                    <span>CPU</span>
                    <Cpu className="h-3.5 w-3.5 text-primary" />
                  </div>
                  <div className="mt-1 font-mono text-lg font-semibold">
                    {fmtFixed(backend.metrics.cpu_percent, 1)}%
                  </div>
                  <div className="text-[11px] text-muted-foreground">
                    {backend.systemInfo
                      ? `${backend.systemInfo.cpu_logical_cores} threads`
                      : "Amostra real"}
                  </div>
                </div>

                <div className="rounded-lg border border-border/60 bg-background/40 p-3">
                  <div className="flex items-center justify-between text-xs text-muted-foreground">
                    <span>Memória RAM</span>
                    <Activity className="h-3.5 w-3.5 text-success" />
                  </div>
                  <div className="mt-1 font-mono text-lg font-semibold">
                    {fmtFixed(backend.metrics.ram_percent, 1)}%
                  </div>
                  <div className="text-[11px] text-muted-foreground">
                    {fmtRound(backend.metrics.ram_used_mb)} /{" "}
                    {fmtRound(backend.metrics.ram_total_mb)} MB
                  </div>
                </div>

                <div className="rounded-lg border border-border/60 bg-background/40 p-3">
                  <div className="flex items-center justify-between text-xs text-muted-foreground">
                    <span>Armazenamento</span>
                    <HardDrive className="h-3.5 w-3.5 text-sky-400" />
                  </div>
                  <div className="mt-1 font-mono text-lg font-semibold">
                    {fmtFixed(backend.metrics.disk_percent, 1)}%
                  </div>
                  <div className="text-[11px] text-muted-foreground">
                    {fmtFixed(backend.metrics.disk_used_gb, 1)} /{" "}
                    {fmtFixed(backend.metrics.disk_total_gb, 1)} GB
                  </div>
                </div>
              </div>
            ) : (
              <p className="text-xs text-muted-foreground">
                Aguardando conexão com o backend Python para exibir amostras reais de CPU, RAM e
                Disco.
              </p>
            )}
            <PerformanceChart />
          </div>
        </Panel>

        <Panel title="Diagnóstico de comunicação" icon={Server}>
          <div className="panel-body">
            <div className="service-row">
              <span>Backend HTTP</span>
              <Status tone={httpTone}>{httpLabel}</Status>
            </div>
            <div className="service-row">
              <span>WebSocket de telemetria</span>
              <Status tone={backend.snapshot.wsConnected ? "success" : "warning"}>
                {backend.snapshot.wsConnected ? "Stream ativo" : "Inativo"}
              </Status>
            </div>
            <div className="detail-row">
              <span>RAM / GPU</span>
              <strong>
                {backend.metrics
                  ? `${fmtRound(backend.metrics.ram_used_mb)} MB / GPU: ${backend.metrics.gpu.status}`
                  : "— / —"}
              </strong>
            </div>
            <div className="detail-row">
              <span>Processo Python (PID)</span>
              <strong>{backend.snapshot.managedPid ?? "Não iniciado"}</strong>
            </div>
            <div className="detail-row">
              <span>Última comunicação</span>
              <strong>
                {lastCommLabel}
                {isConnected && backend.isTelemetryStale ? " (amostra atrasada)" : ""}
              </strong>
            </div>
            {backend.snapshot.lastError && (
              <div className="mt-3 rounded-lg border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive-foreground">
                <strong>[{backend.snapshot.lastError.code}]</strong>{" "}
                {backend.snapshot.lastError.title} — {backend.snapshot.lastError.actionHint}
              </div>
            )}
          </div>
        </Panel>
      </div>

      <Panel
        title="Logs estruturados · sessão atual"
        icon={Filter}
        action={<span className="code-label">{filtered.length} evento(s)</span>}
      >
        <div className="panel-body">
          <div className="flex justify-between gap-3 flex-wrap">
            <div className="filter-tabs">
              {[
                { v: "ALL", l: "Todos" },
                { v: "INFO", l: "Informações" },
                { v: "WARN", l: "Alertas" },
                { v: "ERROR", l: "Erros" },
              ].map(({ v, l }) => (
                <Button
                  variant={level === v ? "selected" : "ghost"}
                  size="sm"
                  key={v}
                  onClick={() => setLevel(v)}
                >
                  {l}
                </Button>
              ))}
            </div>
            <Input
              className="max-w-64 text-xs"
              value={query}
              placeholder="Buscar evento ou origem…"
              aria-label="Buscar eventos"
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          {filtered.length ? (
            <table className="info-table">
              <thead>
                <tr>
                  <th>Hora</th>
                  <th>Nível</th>
                  <th>Origem</th>
                  <th>Evento</th>
                </tr>
              </thead>
              <tbody>
                {filtered
                  .slice()
                  .reverse()
                  .map((l, i) => (
                    <tr key={`${l.id}-${i}`}>
                      <td className="mono">{l.time}</td>
                      <td>
                        <span className={`event-level ${l.level}`}>{l.level}</span>
                      </td>
                      <td className="code-label">{l.source}</td>
                      <td>{l.message}</td>
                    </tr>
                  ))}
              </tbody>
            </table>
          ) : (
            <EmptyState
              icon={Filter}
              title="Nenhum evento encontrado"
              description="Não há eventos correspondentes aos filtros desta sessão."
            />
          )}
        </div>
      </Panel>
      <div className="mt-5">
        <HardwareTelemetryPanel backendConnected={isConnected} />
      </div>
    </>
  );
}

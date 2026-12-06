import { useState } from "react";
import { Activity, Download, Filter, Server } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useAppStore } from "@/stores/app-store";
import { downloadJson } from "@/services/local-storage";
import { Panel, PageHeading, EmptyState, Status, Notice } from "@/components/nexa/shared";
import { PerformanceChart } from "@/components/nexa/performance-chart";
export function MonitoringPage() {
  const logs = useAppStore((s) => s.logs);
  const [level, setLevel] = useState("ALL");
  const [query, setQuery] = useState("");
  const filtered = logs.filter(
    (l) =>
      (level === "ALL" || l.level === level) &&
      `${l.message} ${l.source}`.toLowerCase().includes(query.toLowerCase()),
  );
  return (
    <>
      <PageHeading
        title="Monitoramento"
        description="Eventos da interface e diagnóstico dos serviços locais."
      >
        <Button
          variant="outline"
          size="sm"
          onClick={() => downloadJson("nexa-eventos.json", { version: 1, events: filtered })}
        >
          <Download /> Exportar eventos
        </Button>
      </PageHeading>
      <div className="bottom-grid mt-0 mb-5">
        <Panel title="Recursos do sistema" icon={Activity}>
          <div className="panel-body">
            <PerformanceChart />
          </div>
        </Panel>
        <Panel title="Diagnóstico de comunicação" icon={Server}>
          <div className="panel-body">
            <div className="service-row">
              <span>Backend HTTP</span>
              <Status tone="warning">Desconectado</Status>
            </div>
            <div className="service-row">
              <span>WebSocket de telemetria</span>
              <Status>Não implementado</Status>
            </div>
            <div className="detail-row">
              <span>RAM / VRAM utilizadas</span>
              <strong>— / — MB</strong>
            </div>
            <div className="detail-row">
              <span>Frames na fila / descartados</span>
              <strong>— / —</strong>
            </div>
            <div className="detail-row">
              <span>Última comunicação</span>
              <strong>Nenhuma</strong>
            </div>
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
    </>
  );
}

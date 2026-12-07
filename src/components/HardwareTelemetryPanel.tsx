import { Cpu, Flame, Gauge, Gpu, Layers, RefreshCw, ShieldAlert, Zap } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Panel, Status } from "@/components/nexa/shared";
import { useHardwareTelemetry } from "@/hooks/useHardwareTelemetry";
import { CapabilityState } from "@/services/hardwareTypes";

function mapStateTone(state: CapabilityState): "success" | "warning" | "destructive" | "muted" {
  switch (state) {
    case "AVAILABLE":
      return "success";
    case "DEGRADED":
    case "STALE":
      return "warning";
    case "ERROR":
      return "destructive";
    case "UNAVAILABLE":
    case "UNSUPPORTED":
    case "NOT_IMPLEMENTED":
    case "DISABLED":
    default:
      return "muted";
  }
}

export function HardwareTelemetryPanel({ backendConnected }: { backendConnected: boolean }) {
  const { info, metrics, capabilities, loading, refreshing, error, reloadAll } = useHardwareTelemetry(
    backendConnected,
    2000,
  );

  if (!backendConnected) {
    return (
      <Panel title="Telemetria Avançada de Hardware (GPUs, CUDA & Sensores)" icon={Gpu}>
        <div className="panel-body text-xs text-muted-foreground">
          Conecte o backend local para visualizar inventário de GPUs, runtime CUDA, sensores térmicos e matriz de capacidades.
        </div>
      </Panel>
    );
  }

  return (
    <Panel title="Telemetria Avançada de Hardware (GPUs, CUDA & Sensores)" icon={Gpu}>
      <div className="panel-body space-y-4 overflow-x-hidden">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-muted-foreground">
            Contrato v{info?.contract_version ?? "0.5.2"}
            {info ? ` · Inv. rev #${info.revision}` : ""}
            {metrics ? ` · Amostra #${metrics.sample_sequence}` : ""}
            {metrics?.is_stale || info?.is_stale ? " · Inventário/Amostra defasada" : ""}
          </div>
          <Button variant="outline" size="sm" disabled={refreshing} onClick={() => void reloadAll()}>
            <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? "animate-spin" : ""}`} />
            {refreshing ? "Atualizando..." : "Atualizar inventário"}
          </Button>
        </div>

        {(info?.is_stale || capabilities?.is_stale) && (
          <div className="rounded-lg border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-200 flex items-start gap-2">
            <ShieldAlert className="h-4 w-4 shrink-0 text-amber-400 mt-0.5" />
            <div className="min-w-0 break-words">
              Inventário anterior preservado em modo degradado:{" "}
              {info?.stale_reason ?? capabilities?.stale_reason ?? "falha temporária na sondagem."}
            </div>
          </div>
        )}

        {error && (
          <div className="rounded-lg border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-rose-200 break-words">
            {error}
          </div>
        )}

        {loading && !info ? (
          <p className="text-xs text-muted-foreground">Coletando inventário físico e capacidades de hardware...</p>
        ) : null}

        {info && (
          <div className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-semibold min-w-0">
                <Gauge className="h-4 w-4 shrink-0 text-primary" />
                <span className="truncate">Perfil Preliminar: {info.profile.tier}</span>
              </div>
              <Status tone={mapStateTone(info.cuda.state)}>
                CUDA: {info.cuda.state}
                {info.cuda.compute_capability ? ` (SM ${info.cuda.compute_capability})` : ""}
              </Status>
            </div>
            <p className="text-xs text-muted-foreground leading-relaxed break-words">{info.profile.guidance}</p>
            <div className="text-[11px] text-muted-foreground leading-relaxed break-words">
              {info.cuda.validation_note}
            </div>
          </div>
        )}

        {info && info.gpus.length > 0 && (
          <div className="space-y-2">
            <div className="text-xs font-semibold flex items-center gap-1.5">
              <Cpu className="h-3.5 w-3.5 text-primary" />
              <span>Adaptadores Gráficos ({info.gpus.length})</span>
            </div>
            <div className="grid grid-cols-1 gap-2.5 md:grid-cols-2">
              {info.gpus.map((gpu) => {
                const gm = metrics?.gpus.find((m) => m.adapter_id === gpu.adapter_id);
                return (
                  <div key={gpu.adapter_id} className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-1.5 min-w-0">
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="text-xs font-semibold truncate" title={gpu.name}>{gpu.name}</div>
                        <div className="text-[11px] text-muted-foreground">
                          {gpu.vendor} · {gpu.adapter_type} · {gpu.provider}
                        </div>
                      </div>
                      <Status tone={mapStateTone(gpu.state)}>{gpu.state}</Status>
                    </div>
                    {gm && gm.state === "AVAILABLE" ? (
                      <div className="grid grid-cols-2 gap-1.5 pt-1 text-[11px] font-mono text-muted-foreground">
                        <span>Uso GPU: {gm.gpu_utilization_percent ?? "N/D"}%</span>
                        <span>
                          VRAM: {gm.vram_used_mb !== null ? Math.round(gm.vram_used_mb) : "?"} /{" "}
                          {gm.vram_total_mb !== null ? Math.round(gm.vram_total_mb) : "?"} MB
                        </span>
                        <span>Temp: {gm.temperature_celsius !== null ? `${gm.temperature_celsius} °C` : "N/D"}</span>
                        <span>Energia: {gm.power_watts !== null ? `${gm.power_watts} W` : "N/D"}</span>
                        <span className="col-span-2">
                          Throttling (NVML):{" "}
                          {gm.throttling === null
                            ? "Não suportado"
                            : gm.throttling
                              ? `Ativo (${(gm.throttle_reasons ?? []).join(", ") || "hardware"})`
                              : "Inativo"}
                        </span>
                      </div>
                    ) : (
                      <div className="text-[11px] text-muted-foreground break-words">
                        {gpu.state_reason ?? "Métricas dinâmicas não expostas pelo driver deste adaptador."}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {metrics && (
          <div className="grid grid-cols-1 gap-2.5 md:grid-cols-2">
            <div className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-1.5 min-w-0">
              <div className="flex items-center gap-1.5 text-xs font-semibold">
                <Flame className="h-3.5 w-3.5 text-amber-400" />
                <span>Sensores Térmicos & Energia</span>
              </div>
              {metrics.thermal.sensors.length > 0 ? (
                <div className="space-y-1.5 text-[11px]">
                  {metrics.thermal.sensors.map((s) => (
                    <div key={s.sensor_id} className="flex items-center justify-between gap-2">
                      <span className="text-muted-foreground truncate" title={s.reason ?? s.label}>
                        {s.label}
                      </span>
                      {s.temperature_celsius !== null ? (
                        <span className="font-mono text-foreground shrink-0">{s.temperature_celsius} °C</span>
                      ) : (
                        <Status tone={mapStateTone(s.state)}>
                          {s.state === "UNAVAILABLE" ? "Indisponível (driver OEM)" : s.state}
                        </Status>
                      )}
                    </div>
                  ))}
                </div>
              ) : (
                <div className="text-[11px] text-muted-foreground">Nenhum sensor térmico ativo reportado.</div>
              )}
              <div className="pt-1 flex items-center gap-1.5 text-[11px] text-muted-foreground">
                <Zap className="h-3 w-3 shrink-0 text-sky-400" />
                <span>
                  Energia: {metrics.power.on_ac_power === null ? "N/D" : metrics.power.on_ac_power ? "Rede Elétrica (AC)" : "Bateria"}
                  {metrics.power.battery_percent !== null ? ` (${metrics.power.battery_percent}%)` : ""}
                </span>
              </div>
            </div>

            <div className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-1.5 min-w-0">
              <div className="flex items-center gap-1.5 text-xs font-semibold">
                <Layers className="h-3.5 w-3.5 text-emerald-400" />
                <span>Consumo de Memória Nexa (RSS)</span>
              </div>
              <div className="space-y-1 text-[11px] text-muted-foreground font-mono">
                <div className="flex justify-between gap-2">
                  <span>Total Agregado Nexa:</span>
                  <span className="text-foreground">{metrics.ram.nexa_processes.nexa_aggregate_rss_mb.toFixed(1)} MB</span>
                </div>
                <div className="flex justify-between gap-2">
                  <span>Backend Python:</span>
                  <span className="text-foreground">{metrics.ram.nexa_processes.python_backend_rss_mb.toFixed(1)} MB</span>
                </div>
                <div className="flex justify-between gap-2">
                  <span>Host Rust:</span>
                  <span className="text-foreground">
                    {metrics.ram.nexa_processes.rust_host_rss_mb !== null
                      ? `${metrics.ram.nexa_processes.rust_host_rss_mb.toFixed(1)} MB`
                      : "N/D"}
                  </span>
                </div>
              </div>
            </div>
          </div>
        )}

        {capabilities && capabilities.capabilities.length > 0 && (
          <div className="space-y-2">
            <div className="text-xs font-semibold">
              Matriz de Capacidades ({capabilities.capabilities.length})
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
              {capabilities.capabilities.map((cap) => (
                <div key={cap.capability_id} className="rounded-lg border border-border/60 bg-background/40 p-2.5 space-y-1 min-w-0">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-semibold truncate" title={cap.display_name}>{cap.display_name}</span>
                    <Status tone={mapStateTone(cap.state)}>{cap.state}</Status>
                  </div>
                  <div className="text-[10px] text-muted-foreground">Provedor: {cap.provider}</div>
                  {cap.reason && (
                    <div className="text-[10px] text-muted-foreground/90 leading-snug break-words">{cap.reason}</div>
                  )}
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    </Panel>
  );
}

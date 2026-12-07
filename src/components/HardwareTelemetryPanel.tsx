import { Cpu, Flame, Gauge, Gpu, Layers, RefreshCw, Zap } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Panel, Status } from "@/components/nexa/shared";
import { useHardwareTelemetry } from "@/hooks/useHardwareTelemetry";
import { CapabilityState } from "@/services/hardwareTypes";

function mapStateTone(state: CapabilityState): "success" | "warning" | "danger" | "neutral" {
  switch (state) {
    case "AVAILABLE":
      return "success";
    case "DEGRADED":
    case "STALE":
      return "warning";
    case "ERROR":
    case "UNAVAILABLE":
      return "danger";
    default:
      return "neutral";
  }
}

export function HardwareTelemetryPanel({ backendConnected }: { backendConnected: boolean }) {
  const { info, metrics, capabilities, loading, refreshing, error, reloadAll } = useHardwareTelemetry(
    backendConnected,
    2000,
  );

  if (!backendConnected) {
    return (
      <Panel title="Telemetria Avancada de Hardware (GPUs, CUDA & Sensores)" icon={Gpu}>
        <div className="panel-body text-xs text-muted-foreground">
          Conecte o backend local para visualizar inventario de GPUs, runtime CUDA, sensores termicos e matriz de capacidades.
        </div>
      </Panel>
    );
  }

  return (
    <Panel title="Telemetria Avancada de Hardware (GPUs, CUDA & Sensores)" icon={Gpu}>
      <div className="panel-body space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-muted-foreground">
            Contrato v{info?.contract_version ?? "0.5.0"}
            {metrics ? ` · Amostra #${metrics.sample_sequence}` : ""}
            {metrics?.is_stale ? " · Amostra defasada" : ""}
          </div>
          <Button variant="outline" size="sm" disabled={refreshing} onClick={() => void reloadAll()}>
            <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? "animate-spin" : ""}`} />
            {refreshing ? "Atualizando..." : "Atualizar inventario"}
          </Button>
        </div>

        {error && (
          <div className="rounded-lg border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive-foreground">
            {error}
          </div>
        )}

        {loading && !info ? (
          <p className="text-xs text-muted-foreground">Coletando inventario fisico e capacidades de hardware...</p>
        ) : null}

        {info && (
          <div className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-1.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-semibold">
                <Gauge className="h-4 w-4 text-primary" />
                <span>Perfil de Capacidade: {info.profile.tier}</span>
              </div>
              <Status tone={mapStateTone(info.cuda.state)}>
                CUDA: {info.cuda.state}
                {info.cuda.compute_capability ? ` (SM ${info.cuda.compute_capability})` : ""}
              </Status>
            </div>
            <p className="text-xs text-muted-foreground">{info.profile.guidance}</p>
            <div className="text-[11px] text-muted-foreground">
              {info.cuda.validation_note}
            </div>
          </div>
        )}

        {info && info.gpus.length > 0 && (
          <div className="space-y-2">
            <div className="text-xs font-semibold flex items-center gap-1.5">
              <Cpu className="h-3.5 w-3.5 text-primary" />
              <span>Adaptadores Graficos ({info.gpus.length})</span>
            </div>
            <div className="grid grid-cols-1 gap-2.5 md:grid-cols-2">
              {info.gpus.map((gpu) => {
                const gm = metrics?.gpus.find((m) => m.adapter_id === gpu.adapter_id);
                return (
                  <div key={gpu.adapter_id} className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-1.5">
                    <div className="flex items-start justify-between gap-2">
                      <div>
                        <div className="text-xs font-semibold">{gpu.name}</div>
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
                          VRAM: {gm.vram_used_mb ? Math.round(gm.vram_used_mb) : "?"} /{" "}
                          {gm.vram_total_mb ? Math.round(gm.vram_total_mb) : "?"} MB
                        </span>
                        <span>Temp: {gm.temperature_celsius !== null ? `${gm.temperature_celsius} C` : "N/D"}</span>
                        <span>Energia: {gm.power_watts !== null ? `${gm.power_watts} W` : "N/D"}</span>
                      </div>
                    ) : (
                      <div className="text-[11px] text-muted-foreground">
                        {gpu.state_reason ?? "Metricas dinamicas nao expostas pelo driver deste adaptador."}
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
            <div className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-semibold">
                <Flame className="h-3.5 w-3.5 text-amber-400" />
                <span>Sensores Termicos & Energia</span>
              </div>
              {metrics.thermal.sensors.length > 0 ? (
                <div className="space-y-1 text-[11px] text-muted-foreground">
                  {metrics.thermal.sensors.map((s) => (
                    <div key={s.sensor_id} className="flex justify-between">
                      <span>{s.label}</span>
                      <span className="font-mono">
                        {s.temperature_celsius !== null ? `${s.temperature_celsius} C` : s.state}
                      </span>
                    </div>
                  ))}
                </div>
              ) : (
                <div className="text-[11px] text-muted-foreground">Nenhum sensor termico ativo reportado.</div>
              )}
              <div className="pt-1 flex items-center gap-1.5 text-[11px] text-muted-foreground">
                <Zap className="h-3 w-3 text-sky-400" />
                <span>
                  Energia: {metrics.power.on_ac_power === null ? "N/D" : metrics.power.on_ac_power ? "Rede Eletrica (AC)" : "Bateria"}
                  {metrics.power.battery_percent !== null ? ` (${metrics.power.battery_percent}%)` : ""}
                </span>
              </div>
            </div>

            <div className="rounded-lg border border-border/60 bg-background/40 p-3 space-y-1">
              <div className="flex items-center gap-1.5 text-xs font-semibold">
                <Layers className="h-3.5 w-3.5 text-emerald-400" />
                <span>Consumo de Memoria Nexa (RSS)</span>
              </div>
              <div className="space-y-1 text-[11px] text-muted-foreground font-mono">
                <div className="flex justify-between">
                  <span>Total Agregado Nexa:</span>
                  <span>{metrics.ram.nexa_processes.nexa_aggregate_rss_mb.toFixed(1)} MB</span>
                </div>
                <div className="flex justify-between">
                  <span>Backend Python:</span>
                  <span>{metrics.ram.nexa_processes.python_backend_rss_mb.toFixed(1)} MB</span>
                </div>
                <div className="flex justify-between">
                  <span>Host Rust:</span>
                  <span>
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
                <div key={cap.capability_id} className="rounded-lg border border-border/60 bg-background/40 p-2.5 space-y-1">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-semibold">{cap.display_name}</span>
                    <Status tone={mapStateTone(cap.state)}>{cap.state}</Status>
                  </div>
                  <div className="text-[10px] text-muted-foreground line-clamp-2">
                    {cap.reason ?? `Provedor: ${cap.provider}`}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    </Panel>
  );
}

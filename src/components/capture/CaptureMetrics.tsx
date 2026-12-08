import { useCaptureStore } from "@/stores/useCaptureStore";

/**
 * Fase 08 — métricas reais da captura (item 18).
 *
 * Métricas indisponíveis são exibidas como "—": nunca zero como
 * substituto de uma métrica indisponível. Valores de contagem
 * (quadros descartados/inválidos) são zero de verdade e exibidos como 0.
 */
function metric(value: number | null, suffix = ""): string {
  if (value === null || value === undefined) return "—";
  return `${value}${suffix}`;
}

export function CaptureMetrics() {
  const statistics = useCaptureStore((s) => s.statistics);
  const captureState = useCaptureStore((s) => s.captureState);

  const rows: [string, string][] = [
    ["FPS de captura", metric(statistics?.capture_fps ?? null)],
    ["FPS de processamento", metric(statistics?.processing_fps ?? null)],
    ["FPS de prévia", metric(statistics?.preview_fps ?? null)],
    ["Quadros descartados", String(statistics?.dropped_frames ?? 0)],
    ["Quadros inválidos", String(statistics?.invalid_frames ?? 0)],
    ["Latência de captura", metric(statistics?.capture_latency_ms ?? null, " ms")],
    ["Latência de processamento", metric(statistics?.processing_latency_ms ?? null, " ms")],
    ["Idade do quadro", metric(statistics?.frame_age_ms ?? null, " ms")],
    [
      "Uso do buffer",
      statistics ? `${statistics.buffer_usage}/${statistics.buffer_capacity}` : "—",
    ],
    [
      "Memória alocada",
      statistics ? `${(statistics.allocated_memory_bytes / 1048576).toFixed(2)} MiB` : "—",
    ],
    ["Tempo de sessão", statistics ? `${Math.floor(statistics.session_uptime_ms / 1000)} s` : "—"],
    ["Reconfigurações", String(statistics?.reconfigurations ?? 0)],
  ];

  return (
    <div className="space-y-1 text-xs">
      <p className="text-muted-foreground">
        Estado: <span className="text-foreground font-medium">{captureState}</span>
        {statistics === null && " · sem métricas para esta sessão"}
      </p>
      <dl className="grid grid-cols-2 gap-x-4 gap-y-1">
        {rows.map(([label, value]) => (
          <div key={label} className="flex items-baseline justify-between gap-2">
            <dt className="text-muted-foreground">{label}</dt>
            <dd className="font-mono text-foreground">{value}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

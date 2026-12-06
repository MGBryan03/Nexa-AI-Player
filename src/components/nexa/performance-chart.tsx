import { DemoBadge } from "./shared";
export function PerformanceChart({ demo = false }: { demo?: boolean }) {
  return (
    <>
      <div className="chart">
        <svg
          viewBox="0 0 500 150"
          preserveAspectRatio="none"
          role="img"
          aria-label={
            demo
              ? "Gráfico ilustrativo de demonstração"
              : "Gráfico sem medições: telemetria indisponível"
          }
        >
          {[20, 55, 90, 125].map((y, i) => (
            <g key={y}>
              <path d={`M35 ${y}H490`} className="chart-grid" />
              <text x="0" y={y + 3} className="chart-text">
                {[100, 66, 33, 0][i]}%
              </text>
            </g>
          ))}
          {["−60s", "−45s", "−30s", "−15s", "agora"].map((s, i) => (
            <text key={s} x={35 + i * 106} y="146" className="chart-text">
              {s}
            </text>
          ))}
          {demo && (
            <>
              <path
                d="M35 104L48 103 60 95 74 99 89 94 103 98 119 83 135 87 149 94 166 81 180 86 195 76 209 83 225 65 240 76 255 72 270 79 285 53 300 69 315 58 329 65 344 54 360 65 374 72 390 59 404 70 419 62 434 67 449 57 466 64 490 60"
                className="chart-line"
              />
              <path
                d="M35 119L60 116 85 120 110 109 135 116 160 104 185 109 210 101 235 107 260 96 285 101 310 91 335 98 360 95 385 88 410 92 435 83 460 94 490 87"
                className="chart-line second"
              />
            </>
          )}
        </svg>
        {!demo && <div className="chart-empty">Aguardando telemetria do backend local</div>}
      </div>
      <div className="flex items-center justify-between mt-2">
        <div className="legend">
          <span>
            <i /> CPU
          </span>
          <span>
            <i className="second" /> GPU
          </span>
        </div>
        {demo ? <DemoBadge /> : <span className="code-label">Sem medições</span>}
      </div>
    </>
  );
}

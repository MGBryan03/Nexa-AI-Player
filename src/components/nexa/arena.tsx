import { Crosshair } from "lucide-react";
export function Arena({ boxes = true }: { boxes?: boolean }) {
  const stones = [
    [115, 92, 103, 34],
    [115, 125, 34, 58],
    [540, 92, 103, 34],
    [609, 125, 34, 58],
    [285, 76, 75, 32],
    [398, 280, 75, 32],
    [115, 277, 103, 34],
    [540, 277, 103, 34],
    [325, 173, 32, 62],
    [402, 173, 32, 62],
  ];
  const grass = [
    [50, 43, 74, 51],
    [625, 43, 74, 51],
    [195, 196, 80, 56],
    [485, 196, 80, 56],
    [47, 312, 77, 45],
    [630, 312, 77, 45],
    [318, 329, 121, 37],
  ];
  return (
    <div className="arena-frame">
      <svg
        className="arena-image"
        viewBox="0 0 760 400"
        preserveAspectRatio="xMidYMid slice"
        role="img"
        aria-label="Arena ilustrativa de demonstração, com obstáculos e marcações de detecção fictícias"
      >
        <defs>
          <pattern id="arenaGrid" width="26" height="26" patternUnits="userSpaceOnUse">
            <path d="M26 0H0V26" className="arena-grid" strokeWidth=".35" />
          </pattern>
          <pattern id="grassLines" width="12" height="12" patternUnits="userSpaceOnUse">
            <path d="M3 9L5 3M8 10L10 5" className="arena-grass-light" />
          </pattern>
        </defs>
        <rect width="760" height="400" className="arena-ground" />
        <rect width="760" height="400" fill="url(#arenaGrid)" />
        <path d="M0 170H294V135H465V170H760V226H462V260H296V226H0Z" className="arena-path" />
        <path d="M352 0H407V400H352Z" className="arena-path" />
        <rect x="20" y="125" width="61" height="153" rx="10" className="arena-water" />
        <rect x="681" y="125" width="61" height="153" rx="10" className="arena-water" />
        {[145, 170, 195, 220, 245].map((y) => (
          <g key={y}>
            <path
              d={`M30 ${y}q14 -7 24 0t18 0M691 ${y}q14 -7 24 0t18 0`}
              className="arena-water-line"
              strokeWidth="1"
              opacity=".5"
            />
          </g>
        ))}
        {grass.map(([x = 0, y = 0, w = 0, h = 0], i) => (
          <g key={i}>
            <rect x={x} y={y + 4} width={w} height={h} rx="3" className="arena-shadow" />
            <rect x={x} y={y} width={w} height={h} rx="3" className="arena-grass" />
            <rect x={x} y={y} width={w} height={h} fill="url(#grassLines)" />
          </g>
        ))}
        {stones.map(([x = 0, y = 0, w = 0, h = 0], i) => (
          <g key={i}>
            <rect x={x + 4} y={y + 9} width={w} height={h} rx="3" className="arena-shadow" />
            <rect x={x} y={y} width={w} height={h} rx="3" className="arena-stone" />
            <rect
              x={x + 3}
              y={y + 3}
              width={w - 6}
              height={h - 11}
              rx="2"
              className="arena-stone-top"
            />
            <path d={`M${x + 15} ${y + 4}v${h - 13}`} className="arena-grid" strokeWidth="1" />
          </g>
        ))}
        <circle cx="377" cy="205" r="58" className="arena-ring" />
        <g transform="translate(377 235)">
          <ellipse cy="12" rx="15" ry="7" className="arena-shadow" />
          <circle r="12" className="arena-agent" />
          <rect x="-13" y="-11" width="26" height="8" rx="3" className="arena-stone-top" />
          <circle cx="5" cy="-1" r="3" className="arena-highlight" />
          <path d="M-18 -24H18" className="arena-water-line" strokeWidth="3" />
        </g>
        {[
          { x: 262, y: 161 },
          { x: 510, y: 258 },
        ].map(({ x, y }) => (
          <g key={x} transform={`translate(${x} ${y})`}>
            <ellipse cy="13" rx="14" ry="6" className="arena-shadow" />
            <circle r="12" className="arena-enemy" />
            <rect x="-13" y="-10" width="26" height="7" rx="3" className="arena-stone" />
            <circle cx="-4" cy="0" r="3" className="arena-highlight" />
          </g>
        ))}
        {[
          { x: 379, y: 143 },
          { x: 380, y: 186 },
          { x: 436, y: 144 },
        ].map(({ x, y }) => (
          <path key={y + x} d={`M${x} ${y - 8}l7 8 -7 9 -7 -9z`} className="arena-gem" />
        ))}
        {boxes && (
          <g>
            <rect x="355" y="210" width="46" height="49" className="detection-box" />
            <rect x="355" y="198" width="83" height="12" className="detection-label-bg" />
            <text x="359" y="207" className="detection-label">
              agente · 0.98
            </text>
            <rect x="239" y="138" width="46" height="46" className="detection-box enemy" />
            <rect x="239" y="126" width="89" height="12" className="detection-label-bg enemy" />
            <text x="243" y="135" className="detection-label">
              oponente · 0.94
            </text>
            <rect x="487" y="235" width="46" height="46" className="detection-box enemy" />
            <rect x="487" y="223" width="89" height="12" className="detection-label-bg enemy" />
            <text x="491" y="232" className="detection-label">
              oponente · 0.91
            </text>
            <rect x="365" y="129" width="27" height="28" className="detection-box" />
          </g>
        )}
      </svg>
      <div className="arena-caption">
        <Crosshair size={12} /> Arena sandbox · referência visual, não é captura
      </div>
    </div>
  );
}

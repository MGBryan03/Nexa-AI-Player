import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * Fase 09 — invólucro visual compartilhado dos painéis do overlay.
 *
 * Leve por decisão (PDF, seção 18): sem blur, sem partículas, sem
 * animações contínuas e sem sombras excessivas. Apenas borda e fundo
 * semi-opaco; a opacidade vem da configuração do usuário.
 */
export function OverlayPanelShell({
  title,
  action,
  children,
  opacity,
  className,
}: {
  title: string;
  action?: ReactNode | undefined;
  children: ReactNode;
  opacity?: number | undefined;
  className?: string | undefined;
}) {
  return (
    <section
      className={cn("rounded-lg border border-slate-700/60 bg-slate-950/85 px-3 py-2", className)}
      style={opacity !== undefined ? { opacity } : undefined}
      aria-label={title}
    >
      <div className="mb-1.5 flex items-center justify-between gap-2">
        <h2 className="text-[11px] font-semibold tracking-wider text-slate-300 uppercase">
          {title}
        </h2>
        {action}
      </div>
      {children}
    </section>
  );
}

export function MetricRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-2">
      <dt className="text-slate-400">{label}</dt>
      <dd className="font-mono text-slate-100">{value}</dd>
    </div>
  );
}

export function MetricList({ children }: { children: ReactNode }) {
  return <dl className="space-y-1 text-xs">{children}</dl>;
}

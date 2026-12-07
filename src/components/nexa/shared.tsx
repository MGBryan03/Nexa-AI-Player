import type { ReactNode, ComponentType } from "react";
import { AlertTriangle, CircleHelp } from "lucide-react";
import { cn } from "@/lib/utils";
export function Status({
  children,
  tone = "muted",
}: {
  children: ReactNode;
  tone?: "muted" | "neutral" | "warning" | "success" | "primary" | "destructive" | "danger";
}) {
  const normalized =
    tone === "danger" ? "destructive" : tone === "neutral" ? "muted" : tone;
  return (
    <span
      className={cn(
        "status-pill inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[10px] font-semibold tracking-wide",
        {
          "border-slate-600/80 bg-slate-800/90 text-slate-200": normalized === "muted",
          "border-amber-500/45 bg-amber-500/15 text-amber-300": normalized === "warning",
          "border-emerald-500/45 bg-emerald-500/15 text-emerald-300": normalized === "success",
          "border-cyan-500/45 bg-cyan-500/15 text-cyan-300": normalized === "primary",
          "border-rose-500/45 bg-rose-500/15 text-rose-300": normalized === "destructive",
        },
      )}
    >
      <i className="status-dot" />
      {children}
    </span>
  );
}
export function PageHeading({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children?: ReactNode;
}) {
  return (
    <div className="page-heading">
      <div>
        <h1>{title}</h1>
        <p>{description}</p>
      </div>
      <div className="heading-actions">{children}</div>
    </div>
  );
}
export function Panel({
  title,
  icon: Icon,
  action,
  children,
  className,
}: {
  title: string;
  icon?: ComponentType<{ className?: string }>;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={cn("panel", className)}>
      <div className="panel-title">
        <h2>
          {Icon && <Icon />}
          {title}
        </h2>
        {action}
      </div>
      {children}
    </section>
  );
}
export function Notice({ children }: { children: ReactNode }) {
  return (
    <div className="notice">
      <AlertTriangle />
      <div>{children}</div>
    </div>
  );
}
export function EmptyState({
  title,
  description,
  icon: Icon = CircleHelp,
  children,
}: {
  title: string;
  description: string;
  icon?: ComponentType<{ className?: string }>;
  children?: ReactNode;
}) {
  return (
    <div className="empty-state">
      <Icon />
      <h3>{title}</h3>
      <p>{description}</p>
      {children}
    </div>
  );
}
export function DemoBadge() {
  return <span className="demo-badge">DEMONSTRAÇÃO</span>;
}

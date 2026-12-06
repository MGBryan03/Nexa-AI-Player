import type { ReactNode, ComponentType } from "react";
import { AlertTriangle, CircleHelp } from "lucide-react";
import { cn } from "@/lib/utils";
export function Status({
  children,
  tone = "muted",
}: {
  children: ReactNode;
  tone?: "muted" | "warning" | "success" | "primary" | "destructive";
}) {
  return (
    <span
      className={cn("status-pill", {
        "text-muted-foreground": tone === "muted",
        "text-warning": tone === "warning",
        "text-success": tone === "success",
        "text-primary": tone === "primary",
        "text-destructive": tone === "destructive",
      })}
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

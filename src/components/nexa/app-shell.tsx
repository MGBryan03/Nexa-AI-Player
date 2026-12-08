import { useEffect, useState, type ReactNode } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import {
  ChevronRight,
  PanelLeftClose,
  PanelLeftOpen,
  ShieldCheck,
  Square,
  Globe,
  Cpu,
  Bell,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle, DialogDescription } from "@/components/ui/dialog";
import { useAppStore } from "@/stores/app-store";
import { navigation } from "@/shared/navigation";
import { initializeDesktop } from "@/desktop/lifecycle";
import { handleError } from "@/shared/errors";
import { detectEnvironment } from "@/desktop/environment";
import { BackendStatusBadge } from "@/components/BackendStatusBadge";
import { DiagnosticsCenterModal } from "@/components/DiagnosticsCenterModal";
import { useBackendTelemetry } from "@/hooks/useBackendTelemetry";
import { useWindowResourceSync } from "@/hooks/useWindowResourceSync";
import { useCaptureResourceSync } from "@/hooks/useCaptureResourceSync";
import { useVisionResourceSync } from "@/hooks/useVisionResourceSync";
import { cn } from "@/lib/utils";

export function AppShell({ children }: { children: ReactNode }) {
  const pathname = useLocation({ select: (l) => l.pathname });
  const {
    collapsed,
    toggleSidebar,
    hydrate,
    emergency,
    emergencyStop,
    resetEmergency,
    config,
    logs,
  } = useAppStore();
  const [environment, setEnvironment] = useState("Web");
  const [notifications, setNotifications] = useState(false);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);
  const backend = useBackendTelemetry();
  // Fase 07.1 (item 10): o Window Manager é um consumidor de recursos
  // durante todo o ciclo de vida do app — a sincronização do perfil não
  // depende da página Windows estar aberta.
  useWindowResourceSync();
  // Fase 08 (item 16): o Capture Manager também é um consumidor de
  // recursos durante todo o ciclo de vida do app — a sincronização do
  // perfil não depende da página de captura estar aberta.
  useCaptureResourceSync();
  useVisionResourceSync();
  useEffect(() => {
    setEnvironment(detectEnvironment().environment === "tauri" ? "Tauri" : "Web");
    void initializeDesktop()
      .then(hydrate)
      .catch((e: unknown) => handleError(e, "desktop"));
  }, [hydrate]);
  const current = navigation.find((item) => item.to === pathname) ?? navigation[0];
  return (
    <div
      className={cn(
        "app-shell",
        collapsed && "is-collapsed",
        config.reducedEffects && "reduced-effects",
      )}
    >
      <aside className={cn("sidebar", collapsed && "collapsed")}>
        <Link to="/" className="brand" aria-label="Nexa AI Player — Dashboard">
          <div className="brand-symbol">
            <svg viewBox="0 0 30 34" fill="none" aria-hidden="true">
              <path
                d="M3 29V6L9 3l18 25V5M3 6l24 22M3 29l6 2V15"
                stroke="currentColor"
                strokeWidth="2.6"
                strokeLinejoin="round"
              />
            </svg>
          </div>
          {!collapsed && (
            <div className="brand-text">
              <div className="brand-name">
                NEXA<span className="text-primary">.</span>
              </div>
              <div className="brand-subtitle">AI PLAYER</div>
            </div>
          )}
        </Link>
        <nav aria-label="Navegação principal">
          {!collapsed && <div className="nav-caption">WORKSPACE</div>}
          {navigation.slice(0, 6).map(({ to, label, icon: Icon }) => (
            <Link
              key={to}
              to={to}
              title={label}
              className={cn("nav-link", pathname === to && "active")}
            >
              <Icon />
              {!collapsed && <span className="nav-label">{label}</span>}
            </Link>
          ))}
          <div className="nav-secondary">
            {!collapsed && <div className="nav-caption">SISTEMA</div>}
            {navigation.slice(6).map(({ to, label, icon: Icon }) => (
              <Link
                key={to}
                to={to}
                title={label}
                className={cn("nav-link", pathname === to && "active")}
              >
                <Icon />
                {!collapsed && <span className="nav-label">{label}</span>}
              </Link>
            ))}
          </div>
        </nav>
        <div className="sidebar-bottom">
          {!collapsed && (
            <div className="device-summary">
              <div className="flex items-center gap-2 text-primary mb-3">
                <Cpu size={14} />
                <span>Hardware de referência</span>
              </div>
              <div className="text-muted-foreground space-y-2">
                <p>Intel Core i7-11800H</p>
                <p>
                  GTX 1650 <span className="mx-1">/</span> 8 GB RAM
                </p>
              </div>
              <div className="mt-4 flex items-center gap-2">
                <ShieldCheck size={12} className="text-success" />
                <span className="text-muted-foreground">Autonomia restrita ao simulador</span>
              </div>
            </div>
          )}
          <div className="flex justify-between items-center mt-5">
            <span className="sidebar-version code-label">
              v0.8.6 <span className="text-primary">NATIVE</span>
            </span>
            <Button
              variant="ghost"
              size="icon"
              onClick={toggleSidebar}
              title={collapsed ? "Expandir menu" : "Recolher menu"}
              aria-label={collapsed ? "Expandir menu" : "Recolher menu"}
            >
              {collapsed ? <PanelLeftOpen /> : <PanelLeftClose />}
            </Button>
          </div>
        </div>
      </aside>
      <div className="app-content">
        <header className="topbar">
          <div className="topbar-path">
            <span>Nexa AI Player</span>
            <ChevronRight size={12} />
            <span className="text-foreground">{current.label}</span>
          </div>
          <div className="topbar-actions">
            <span className="environment-label flex items-center gap-1.5 text-muted-foreground">
              <Globe size={12} /> Ambiente {environment}
            </span>
            <BackendStatusBadge
              snapshot={backend.snapshot}
              isStale={backend.isTelemetryStale}
              isDesktopRuntime={backend.isDesktopRuntime}
              onOpenDiagnostics={() => setDiagnosticsOpen(true)}
            />
            <Button
              variant="ghost"
              size="icon"
              title="Notificações"
              aria-label="Notificações"
              onClick={() => setNotifications(true)}
            >
              <Bell />
            </Button>
          </div>
        </header>
        {emergency && (
          <div className="emergency-banner">
            <span>PARADA DE EMERGÊNCIA · Todos os agentes bloqueados</span>
            <Button variant="outline" size="sm" onClick={resetEmergency}>
              <ShieldCheck /> Liberar bloqueio
            </Button>
          </div>
        )}
        <main className="workspace">
          {children}
          <footer className="footer">
            <span>
              NEXA AI PLAYER <span className="mx-2">/</span> DESKTOP NATIVO · FASE 02
            </span>
            <span className="flex gap-4">
              <span>
                <span className="text-success">●</span> Interface pronta
              </span>
              <span>Processamento local</span>
            </span>
          </footer>
        </main>
      </div>
      <Dialog open={notifications} onOpenChange={setNotifications}>
        <DialogContent>
          <DialogTitle>Notificações do sistema</DialogTitle>
          <DialogDescription>Eventos reais desta sessão da interface.</DialogDescription>
          {logs.length ? (
            logs
              .slice(-8)
              .reverse()
              .map((l) => (
                <div key={l.id} className="event-row">
                  <span className="event-time">{l.time}</span>
                  <span className={`event-level ${l.level}`}>{l.level}</span>
                  <span className="event-message">{l.message}</span>
                </div>
              ))
          ) : (
            <p className="text-muted-foreground text-sm">Nenhum evento registrado.</p>
          )}
          <Button
            variant="destructive"
            onClick={() => {
              emergencyStop();
              setNotifications(false);
            }}
          >
            <Square /> Parada de emergência
          </Button>
        </DialogContent>
      </Dialog>
      <DiagnosticsCenterModal
        open={diagnosticsOpen}
        onClose={() => setDiagnosticsOpen(false)}
        snapshot={backend.snapshot}
        metrics={backend.metrics}
        history={backend.history}
        systemInfo={backend.systemInfo}
        services={backend.services}
        logs={backend.logs}
        isTelemetryStale={backend.isTelemetryStale}
        actionBusy={backend.actionBusy}
        isDesktopRuntime={backend.isDesktopRuntime}
        uptimeSeconds={backend.telemetry?.health.uptime_seconds ?? null}
        onStart={backend.startBackend}
        onStop={backend.stopBackend}
        onRestart={backend.restartBackend}
        onRefreshLogs={backend.refreshLogs}
        onBuildReportJson={backend.buildReportJson}
      />
    </div>
  );
}

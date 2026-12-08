import { useState } from "react";
import { Link } from "@tanstack/react-router";
import {
  Activity,
  ArrowUpRight,
  Bot,
  ChevronRight,
  Cpu,
  HardDrive,
  Layers,
  Monitor,
  Radio,
  ScanLine,
  Server,
  ShieldCheck,
  Square,
  Zap,
  Timer,
  SlidersHorizontal,
  Maximize2,
  Eye,
  EyeOff,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle, DialogDescription } from "@/components/ui/dialog";
import { useEffect } from "react";
import { useAppStore } from "@/stores/app-store";
import { useVisionStore } from "@/stores/useVisionStore";
import { profileLabels } from "@/core/performance";
import { Panel, PageHeading, Status, DemoBadge } from "./shared";
import { Arena } from "./arena";
import { PerformanceChart } from "./performance-chart";

const metrics = [
  { name: "FPS de captura", unit: "FPS", icon: ScanLine, detail: "capture" },
  {
    name: "Latência da análise (experimental)",
    unit: "ms",
    icon: Timer,
    detail: "Experimental — estimativa, não medição de inferência",
  },
  { name: "Uso de CPU / GPU", unit: "%", icon: Cpu, detail: "Telemetria indisponível" },
  { name: "Memória RAM", unit: "GB", icon: HardDrive, detail: "Referência do sistema: 8 GB" },
];
export function Dashboard() {
  const { config, agents, emergencyStop, logs, emergency } = useAppStore();
  const visionStatus = useVisionStore((s) => s.status);
  const visionLatestFrame = useVisionStore((s) => s.latestFrame);
  const refreshVision = useVisionStore((s) => s.refresh);
  const bindVisionEvents = useVisionStore((s) => s.bindEvents);
  const [demoChart, setDemoChart] = useState(false);

  useEffect(() => {
    void refreshVision();
    return bindVisionEvents();
  }, [refreshVision, bindVisionEvents]);
  const [boxes, setBoxes] = useState(true);
  const [fullscreen, setFullscreen] = useState(false);
  return (
    <>
      <PageHeading
        title="Dashboard"
        description="Visão geral da operação e dos recursos do sistema."
      >
        <span className="phase-tag">FASE 01.1</span>
        <Button variant="outline" size="sm" asChild>
          <Link to="/settings">
            <SlidersHorizontal /> Configurar sistema
          </Link>
        </Button>
      </PageHeading>
      <div className="metrics-grid">
        {metrics.map(({ name, unit, icon: Icon, detail }) => (
          <div className="metric" key={name}>
            <div className="metric-title">
              {name}
              <Icon />
            </div>
            <div className="metric-value">
              {unit === "ms"
                ? visionStatus?.average_latency_ms != null
                  ? visionStatus.average_latency_ms.toFixed(1)
                  : visionLatestFrame
                    ? visionLatestFrame.latency_ms.toFixed(1)
                    : "—"
                : unit === "%"
                  ? "— / —"
                  : "—"}
              <span>{unit}</span>
            </div>
            <svg className="metric-trace" viewBox="0 0 75 25" aria-hidden="true">
              <path d="M0 20H8l5 -3 6 3h8l5 -7 5 7h8l6 -4 5 4h19" />
            </svg>
            <div className="metric-detail">
              <span className="status-dot text-muted-foreground mt-1" />
              {unit === "ms"
                ? visionStatus?.state === "RUNNING"
                  ? `Ativo (experimental) · ${visionStatus.frames_analyzed} quadros (${visionStatus.inference_fps?.toFixed(1) ?? visionStatus.config_effective.target_fps} FPS, estimativa)`
                  : visionStatus
                    ? `Motor experimental pronto (${visionStatus.state})`
                    : detail
                : detail === "capture"
                  ? `Meta configurada: ${config.captureFps} FPS`
                  : detail}
            </div>
          </div>
        ))}
      </div>
      <div className="dashboard-grid">
        <Panel
          title="Visualização do ambiente"
          icon={Monitor}
          action={
            <div className="inline-tools">
              <DemoBadge />
              <Button
                variant="ghost"
                size="icon"
                title="Ampliar visualização"
                aria-label="Ampliar visualização"
                onClick={() => setFullscreen(true)}
              >
                <Maximize2 />
              </Button>
            </div>
          }
        >
          <div className="preview-toolbar">
            <span className="flex items-center gap-2">
              <span className="status-dot text-primary" /> Arena sandbox <ChevronRight size={10} />{" "}
              Visão de referência
            </span>
            <span className="code-label">SEM CAPTURA ATIVA</span>
          </div>
          <Arena boxes={boxes} />
          <div className="preview-footer">
            <span className="flex gap-3">
              <span className="flex items-center gap-1.5">
                <span className="status-dot text-primary" /> Agente
              </span>
              <span className="flex items-center gap-1.5">
                <span className="status-dot text-destructive" /> Oponente
              </span>
              <span className="flex items-center gap-1.5">
                <span className="status-dot text-violet" /> Recurso
              </span>
            </span>
            <Button variant="ghost" size="sm" onClick={() => setBoxes(!boxes)}>
              {boxes ? <Eye /> : <EyeOff />} Detecções ilustrativas
            </Button>
          </div>
        </Panel>
        <div className="side-stack">
          <Panel title="Status dos serviços" icon={Radio}>
            <div className="panel-body">
              {[
                { name: "Backend local", icon: Server, label: "Desconectado", warning: true },
                { name: "Captura de tela", icon: Monitor, label: "Indisponível", warning: false },
                {
                  name: "Motor de visão (experimental)",
                  icon: ScanLine,
                  label:
                    visionStatus?.state === "RUNNING"
                      ? "Análise experimental ativa"
                      : visionStatus?.state === "PAUSED"
                        ? "Pausado"
                        : visionStatus?.state === "SUSPENDED"
                          ? "Suspenso"
                          : visionStatus?.state === "ERROR"
                            ? "Erro"
                            : "Experimental · Ocioso",
                  warning: visionStatus?.state === "SUSPENDED" || visionStatus?.state === "ERROR",
                },
                { name: "Simulador", icon: Layers, label: "Não implementado", warning: false },
              ].map(({ name, icon: Icon, label, warning }) => (
                <div className="service-row" key={name}>
                  <span className="service-name">
                    <Icon />
                    {name}
                  </span>
                  <Status tone={warning ? "warning" : "muted"}>{label}</Status>
                </div>
              ))}
              <div className="mt-3 pt-3 border-t border-border flex items-center justify-between">
                <span className="code-label">127.0.0.1:8000</span>
                <Button variant="link" size="sm" asChild>
                  <Link to="/settings">
                    Configurar <ArrowUpRight />
                  </Link>
                </Button>
              </div>
            </div>
          </Panel>
          <Panel
            title="Agente operacional"
            icon={Bot}
            action={
              <Status tone={emergency ? "destructive" : "muted"}>
                {emergency ? "BLOQUEADO" : "IDLE"}
              </Status>
            }
          >
            <div className="panel-body">
              <div className="agent-empty">
                <div className="agent-icon">
                  <Bot size={20} />
                </div>
                <div className="agent-detail">
                  <p>{agents[0]?.name ?? "Nenhum agente selecionado"}</p>
                  <small>
                    {agents.length
                      ? `${agents.length} agente(s) registrado(s)`
                      : "Aguardando configuração"}
                  </small>
                </div>
              </div>
              <div className="detail-row">
                <span>Ambiente permitido</span>
                <strong>Simulador próprio</strong>
              </div>
              <div className="detail-row">
                <span>Execução autônoma</span>
                <strong className="text-muted-foreground">Bloqueada</strong>
              </div>
              <div className="flex gap-2 mt-3">
                <Button variant="outline" size="sm" className="flex-1" asChild>
                  <Link to="/agents">
                    <Bot /> Gerenciar
                  </Link>
                </Button>
                <Button
                  variant="safety"
                  size="sm"
                  title="Interromper todos os agentes"
                  onClick={emergencyStop}
                >
                  <Square /> Parar
                </Button>
              </div>
            </div>
          </Panel>
        </div>
      </div>
      <div className="bottom-grid">
        <Panel
          title="Desempenho do sistema"
          icon={Activity}
          action={
            <Button
              variant={demoChart ? "selected" : "ghost"}
              size="sm"
              onClick={() => setDemoChart(!demoChart)}
            >
              {demoChart ? "Ocultar demonstração" : "Ver demonstração"}
            </Button>
          }
        >
          <div className="panel-body">
            <PerformanceChart demo={demoChart} />
            <div className="profile-card">
              <Zap size={19} className="profile-icon" />
              <div>
                <strong>Perfil {profileLabels[config.profile]}</strong>
                <p>
                  Meta {config.captureFps} FPS <span className="mx-1">·</span> Inferência{" "}
                  {config.inferenceWidth} × {config.inferenceHeight}
                </p>
              </div>
              <Button
                variant="ghost"
                size="icon"
                className="ml-auto"
                title="Ajustar perfil"
                asChild
              >
                <Link to="/settings">
                  <ChevronRight />
                </Link>
              </Button>
            </div>
          </div>
        </Panel>
        <Panel
          title="Eventos recentes"
          icon={Activity}
          action={
            <Button variant="link" size="sm" asChild>
              <Link to="/monitoring">
                Ver todos <ArrowUpRight />
              </Link>
            </Button>
          }
        >
          <div className="panel-body">
            {logs
              .slice(-4)
              .reverse()
              .map((l) => (
                <div key={`${l.id}-${l.message}`} className="event-row">
                  <span className="event-time">{l.time}</span>
                  <span className={`event-level ${l.level}`}>{l.level}</span>
                  <span className="event-message">{l.message}</span>
                </div>
              ))}
            {!logs.length && (
              <p className="text-muted-foreground text-xs py-5">Nenhum evento nesta sessão.</p>
            )}
            <div className="flex gap-2 items-center mt-4 text-muted-foreground text-[10px]">
              <ShieldCheck size={13} className="text-success" /> Nenhum agente inicia
              automaticamente.
            </div>
          </div>
        </Panel>
      </div>
      <Dialog open={fullscreen} onOpenChange={setFullscreen}>
        <DialogContent className="max-w-5xl">
          <DialogTitle>Arena sandbox</DialogTitle>
          <DialogDescription>
            Referência visual de demonstração. Não há captura ou inferência em execução.
          </DialogDescription>
          <Arena boxes={boxes} />
        </DialogContent>
      </Dialog>
    </>
  );
}

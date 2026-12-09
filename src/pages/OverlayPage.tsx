import { useEffect, useState } from "react";
import {
  AppWindow,
  Gauge,
  LayoutGrid,
  MapPin,
  Monitor,
  Settings2,
  ShieldCheck,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Panel, PageHeading, Notice, Status, EmptyState } from "@/components/nexa/shared";
import { useOverlayManager } from "@/hooks/useOverlayManager";
import { useOverlayStore } from "@/stores/useOverlayStore";
import { useCaptureStore } from "@/stores/useCaptureStore";
import { useWindowStore } from "@/stores/useWindowStore";
import { isTauriRuntime } from "@/shared/backendBridge";
import { OverlayControls } from "@/components/overlay/OverlayControls";
import { OverlaySettings } from "@/components/overlay/OverlaySettings";
import { OverlayPreview } from "@/components/overlay/OverlayPreview";
import { OverlayContainer } from "@/components/overlay/OverlayContainer";
import {
  appearanceToCoreConfig,
  coreConfigToAppearance,
  coreModeToViewMode,
  diagnosticsToView,
  initialAppearance,
  sessionToView,
  snapshotToCaptureView,
  snapshotToHardwareView,
  snapshotToResourceView,
  statusToPerformanceView,
  viewModeToCoreMode,
} from "@/components/overlay/overlayAdapter";
import { OverlayDiagnostics } from "@/components/overlay/OverlayDiagnostics";
import {
  OVERLAY_STATE_LABELS,
  formatHz,
  type OverlayAppearance,
  type OverlayMode as ViewMode,
} from "@/components/overlay/overlayTypes";
import { maxOverlayUpdateHz } from "@/types/overlay";
import type { CaptureProfile } from "@/types/capture";
/**
 * Página de gerenciamento do Overlay.
 * acompanhar seu estado e visualizar o layout antes da ativação.
 *
 * Seções obrigatórias: Status, Source, Layout Preview, Controls,
 * Appearance, Position, Panels, Performance, Diagnostics.
 *
 * No navegador, informa que o overlay nativo está indisponível — nunca
 * simula uma sessão operacional bem-sucedida.
 */
export function OverlayPage() {
  const manager = useOverlayManager();
  const isDesktop = isTauriRuntime();

  const available = useOverlayStore((s) => s.available);
  const capabilities = useOverlayStore((s) => s.capabilities);
  const session = useOverlayStore((s) => s.session);
  const overlayState = useOverlayStore((s) => s.overlayState);
  const configRequested = useOverlayStore((s) => s.configRequested);
  const configEffective = useOverlayStore((s) => s.configEffective);
  const latestSnapshot = useOverlayStore((s) => s.latestSnapshot);
  const geometry = useOverlayStore((s) => s.geometry);
  const visible = useOverlayStore((s) => s.visible);
  const interactionMode = useOverlayStore((s) => s.interactionMode);
  const effectiveUpdateHz = useOverlayStore((s) => s.effectiveUpdateHz);
  const diagnostics = useOverlayStore((s) => s.diagnostics);
  const discardedEvents = useOverlayStore((s) => s.discardedEvents);
  const overlayError = useOverlayStore((s) => s.error);
  const actionBusy = useOverlayStore((s) => s.actionBusy);
  const telemetryUnavailable = useOverlayStore((s) => s.telemetryUnavailable);
  const conservativePolicyActive = useOverlayStore((s) => s.conservativePolicyActive);
  const sourceAvailable = useOverlayStore((s) => s.sourceAvailable);
  const resourceRestrictions = useOverlayStore((s) => s.resourceRestrictions);
  const status = useOverlayStore((s) => s.status);

  const captureRequested = useCaptureStore((s) => s.configRequested);
  const captureEffective = useCaptureStore((s) => s.configEffective);
  const selected = useWindowStore((s) => s.selected);
  const win = selected?.window ?? null;

  const [authorized, setAuthorized] = useState(false);
  const [appearance, setAppearance] = useState<OverlayAppearance>(() =>
    initialAppearance(configRequested),
  );

  // A aparência local acompanha a configuração EFETIVA vigente do
  // store quando ela muda fora desta página (ex.: evento de
  // configuração). Fase 09.1 (§18): a prévia mostra o que o Rust
  // realmente aplicou — a solicitada continua sendo só a base de
  // edição em `applyAppearance`.
  useEffect(() => {
    setAppearance(coreConfigToAppearance(configEffective));
  }, [configEffective]);

  const profiles = {
    requested: captureRequested.profile as CaptureProfile,
    effective: captureEffective.profile as CaptureProfile,
  };
  const captureView = snapshotToCaptureView(latestSnapshot, session, profiles);
  const resourceView = snapshotToResourceView(
    latestSnapshot,
    status,
    telemetryUnavailable,
    profiles,
  );
  const diagnosticsView = diagnosticsToView(diagnostics, overlayState, discardedEvents);
  const performanceView = statusToPerformanceView(status);
  const viewMode = coreModeToViewMode(interactionMode);
  const maxHz = maxOverlayUpdateHz(captureEffective.profile as CaptureProfile);

  const isActive =
    overlayState !== "IDLE" &&
    overlayState !== "STOPPED" &&
    overlayState !== "UNAVAILABLE" &&
    overlayState !== "ERROR";
  const canStart = isDesktop && available && win !== null && authorized && !isActive;

  const applyAppearance = (next: OverlayAppearance) => {
    setAppearance(next);
    void manager.updateConfig(appearanceToCoreConfig(next, configRequested));
  };

  const applyPosition = () => {
    void manager.setPosition({ anchor: appearance.anchor, margin_px: appearance.marginPx });
  };

  const onModeChange = (mode: ViewMode) => {
    void manager.setMode(viewModeToCoreMode(mode));
  };

  return (
    <>
      <PageHeading
        title="Overlay Management"
        description="Configure a janela flutuante, acompanhe seu estado e visualize o layout antes da ativação."
      >
        <Status tone={available ? "success" : "warning"}>
          {available ? "Disponível" : "Indisponível"}
        </Status>
      </PageHeading>

      {overlayError && <Notice>{overlayError}</Notice>}

      {!isDesktop && (
        <Notice>
          O overlay nativo está indisponível neste ambiente (navegador). A janela flutuante exige o
          aplicativo desktop no Windows (Tauri 2, segunda janela WebView). Nenhuma sessão de overlay
          está ativa aqui — a prévia abaixo usa valores ilustrativos.
        </Notice>
      )}

      {isDesktop && !available && (
        <Notice>
          O overlay não está disponível nesta máquina
          {capabilities?.reason ? `: ${capabilities.reason}` : "."} Verifique o diagnóstico antes de
          tentar iniciar uma sessão.
        </Notice>
      )}

      {telemetryUnavailable && (
        <Notice>
          Telemetria de recursos indisponível — política conservadora ativa: limites reduzidos até
          receber dados confiáveis. A confirmação anterior da telemetria foi invalidada; uma pressão
          crítica confirmada antes da perda continua bloqueando o início.
        </Notice>
      )}

      <div className="grid gap-4 md:grid-cols-2">
        <Panel
          title="Status"
          icon={Gauge}
          action={<Status>{OVERLAY_STATE_LABELS[overlayState]}</Status>}
        >
          <div className="panel-body">
            <dl className="grid grid-cols-2 gap-x-4 gap-y-1 text-xs">
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Estado operacional</dt>
                <dd className="font-mono text-foreground">{OVERLAY_STATE_LABELS[overlayState]}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Visibilidade</dt>
                <dd className="font-mono text-foreground">{visible ? "Visível" : "Oculto"}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Modo solicitado</dt>
                <dd className="font-mono text-foreground">{interactionMode}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Frequência efetiva</dt>
                <dd className="font-mono text-foreground">{formatHz(effectiveUpdateHz)}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Perfil efetivo</dt>
                <dd className="font-mono text-foreground">{captureEffective.profile}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Política conservadora</dt>
                <dd className="font-mono text-foreground">
                  {conservativePolicyActive ? "Ativa" : "Inativa"}
                </dd>
              </div>
            </dl>
          </div>
        </Panel>

        <Panel
          title="Source"
          icon={AppWindow}
          action={<Status>{sourceAvailable ? "Origem disponível" : "Sem origem"}</Status>}
        >
          <div className="panel-body">
            {win ? (
              <div className="space-y-1 text-xs">
                <p className="font-medium text-foreground">
                  {win.title || "(sem título)"} · {win.process_name ?? "processo desconhecido"}
                </p>
                <p className="font-mono text-muted-foreground">
                  {win.window_id} · {win.window_bounds.width}×{win.window_bounds.height}
                </p>
                <p className="text-muted-foreground">
                  {session
                    ? `Sessão ${session.session_id} · geração ${session.generation} · captura ${session.capture_session_id ?? "N/D"}`
                    : "Nenhuma sessão de overlay ativa para esta origem."}
                </p>
              </div>
            ) : (
              <EmptyState
                icon={AppWindow}
                title="Nenhuma janela selecionada"
                description="Selecione uma janela na página Janelas. O overlay só é iniciado com origem autorizada — a seleção por si só não inicia nada."
              />
            )}
          </div>
        </Panel>
      </div>

      <Panel
        title={session ? "Telemetria ao Vivo (Overlay Ativo)" : "Layout Preview"}
        icon={LayoutGrid}
        action={
          session ? (
            <Status tone={overlayState === "VISIBLE" ? "success" : "warning"}>
              {overlayState === "VISIBLE" ? "LIVE · TEMPO REAL" : "SUSPENSO · JANELA MINIMIZADA"}
            </Status>
          ) : undefined
        }
      >
        <div className="panel-body">
          {session ? (
            <OverlayContainer
              mode={viewMode}
              appearance={appearance}
              state={overlayState}
              capture={snapshotToCaptureView(latestSnapshot, session, {
                requested: captureRequested.profile,
                effective: captureEffective.profile,
              })}
              hardware={snapshotToHardwareView(latestSnapshot)}
              performance={statusToPerformanceView(status)}
              resource={snapshotToResourceView(latestSnapshot, status, telemetryUnavailable, {
                requested: captureRequested.profile,
                effective: captureEffective.profile,
              })}
              session={sessionToView(session)}
              diagnostics={diagnosticsToView(diagnostics, overlayState, discardedEvents)}
            />
          ) : (
            <OverlayPreview appearance={appearance} />
          )}
        </div>
      </Panel>

      <div className="grid gap-4 md:grid-cols-2">
        <Panel title="Controls" icon={ShieldCheck}>
          <div className="panel-body space-y-5">
            <div className="text-xs space-y-1">
              <p className="text-muted-foreground">Janela selecionada</p>
              <p className="font-medium">
                {win
                  ? `${win.title || "(sem título)"} · ${win.process_name ?? "processo desconhecido"}`
                  : "Nenhuma janela selecionada — selecione uma janela na página Janelas."}
              </p>
            </div>
            <label className="flex items-start gap-3 text-xs leading-relaxed text-muted-foreground">
              <Checkbox
                checked={authorized}
                onCheckedChange={(v) => setAuthorized(v === true)}
                aria-label="Autorizar overlay da janela selecionada"
              />
              <span>
                Autorizo o overlay da janela selecionada nesta sessão. A autorização é explícita e
                não inicia nenhuma sessão por si só.
              </span>
            </label>
            <OverlayControls
              state={overlayState}
              mode={viewMode}
              canStart={canStart}
              busy={actionBusy}
              onStart={() => {
                if (!win) return;
                void manager.start(win.window_id, configRequested, true);
              }}
              onShow={() => void manager.show()}
              onHide={() => void manager.hide()}
              onStop={() => void manager.stop()}
              onModeChange={onModeChange}
            />
            <Button
              variant="outline"
              size="sm"
              disabled={!isDesktop || actionBusy}
              onClick={() => void manager.refresh()}
            >
              Atualizar status
            </Button>
          </div>
        </Panel>

        <Panel title="Appearance" icon={Settings2}>
          <div className="panel-body">
            <OverlaySettings
              appearance={appearance}
              onChange={applyAppearance}
              disabled={!isDesktop || actionBusy}
            />
          </div>
        </Panel>
      </div>

      <div className="grid gap-4 md:grid-cols-2">
        <Panel title="Position" icon={MapPin}>
          <div className="panel-body">
            <dl className="grid grid-cols-2 gap-x-4 gap-y-1 text-xs">
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Âncora</dt>
                <dd className="font-mono text-foreground">{appearance.anchor}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Margem</dt>
                <dd className="font-mono text-foreground">{appearance.marginPx} px</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Monitor</dt>
                <dd className="font-mono text-foreground">{geometry?.monitor_name ?? "N/D"}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Escala DPI</dt>
                <dd className="font-mono text-foreground">
                  {geometry ? `${geometry.scale_factor.toFixed(2)}×` : "N/D"}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Posição (lógica)</dt>
                <dd className="font-mono text-foreground">
                  {geometry ? `${geometry.x}, ${geometry.y}` : "N/D"}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Tamanho</dt>
                <dd className="font-mono text-foreground">
                  {geometry ? `${geometry.width}×${geometry.height}` : "N/D"}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Revisão da geometria</dt>
                <dd className="font-mono text-foreground">{geometry?.revision ?? "N/D"}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Dentro da área útil</dt>
                <dd className="font-mono text-foreground">
                  {geometry ? (geometry.within_work_area ? "Sim" : "Não") : "N/D"}
                </dd>
              </div>
            </dl>
            <div className="mt-3">
              <Button
                variant="outline"
                size="sm"
                disabled={!isDesktop || actionBusy || !isActive}
                onClick={applyPosition}
              >
                Aplicar posição (âncora + margem)
              </Button>
              <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
                Âncora e margem são ajustadas em Appearance; o botão aplica o posicionamento à
                janela flutuante. Coordenadas negativas são válidas (monitores à esquerda/acima do
                principal) e os limites da área útil são respeitados.
              </p>
            </div>
          </div>
        </Panel>

        <Panel title="Panels" icon={LayoutGrid}>
          <div className="panel-body">
            <dl className="grid grid-cols-2 gap-x-4 gap-y-1 text-xs">
              {(
                [
                  ["capture", "Captura"],
                  ["hardware", "Hardware"],
                  ["resources", "Recursos"],
                  ["session", "Sessão"],
                  ["performance", "Desempenho"],
                  ["diagnostics", "Diagnóstico"],
                ] as [keyof OverlayAppearance["panels"], string][]
              ).map(([key, label]) => (
                <div key={key} className="flex items-baseline justify-between gap-2">
                  <dt className="text-muted-foreground">{label}</dt>
                  <dd className="font-mono text-foreground">
                    {appearance.panels[key] ? "Ativo" : "Desativado"}
                  </dd>
                </div>
              ))}
            </dl>
            <p className="mt-3 text-[11px] leading-relaxed text-muted-foreground">
              Os painéis são selecionados em Appearance. No modo compacto, a interface mostra só o
              estado da sessão, o perfil efetivo, os FPS processados e os alertas essenciais —
              independentemente da seleção. O painel de diagnóstico fica desativado por padrão.
            </p>
            <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
              Perfil efetivo:{" "}
              <strong className="text-foreground">{captureEffective.profile}</strong> · FPS de
              processamento:{" "}
              <strong className="text-foreground">
                {captureView.processingFps === null ? "N/D" : captureView.processingFps.toFixed(1)}
              </strong>
            </p>
          </div>
        </Panel>
      </div>

      <div className="grid gap-4 md:grid-cols-2">
        <Panel title="Performance" icon={Gauge}>
          <div className="panel-body">
            <dl className="grid grid-cols-2 gap-x-4 gap-y-1 text-xs">
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Frequência efetiva</dt>
                <dd className="font-mono text-foreground">
                  {formatHz(performanceView.effectiveRefreshHz)}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Frequência máxima (perfil)</dt>
                <dd className="font-mono text-foreground">{formatHz(maxHz)}</dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Pressão de recursos</dt>
                <dd className="font-mono text-foreground">
                  {resourceView.pressure === "UNKNOWN" ? "N/D" : resourceView.pressure}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-2">
                <dt className="text-muted-foreground">Orçamento</dt>
                <dd className="font-mono text-foreground">
                  {resourceRestrictions.length > 0 ? "Restrito" : "Dentro do orçamento"}
                </dd>
              </div>
            </dl>
            {resourceRestrictions.length > 0 && (
              <ul className="mt-3 space-y-1 text-xs text-amber-300">
                {resourceRestrictions.map((r) => (
                  <li key={r}>• {r}</li>
                ))}
              </ul>
            )}
            <p className="mt-3 text-[11px] leading-relaxed text-muted-foreground">
              Frequência máxima de atualização dos indicadores por perfil (PDF, seção 16): Minimal 1
              Hz, Low 2 Hz, Balanced 4 Hz, High 5 Hz, Extreme até 10 Hz. São frequências máximas,
              não obrigatórias — alterações de autorização, ocultação, encerramento e geometria são
              tratadas por eventos. Atualizações ficam suspensas enquanto o overlay estiver oculto.
            </p>
          </div>
        </Panel>

        <Panel
          title="Diagnostics"
          icon={Monitor}
          action={
            <Button
              variant="outline"
              size="sm"
              disabled={!isDesktop}
              onClick={() => void manager.refresh()}
            >
              Atualizar diagnóstico
            </Button>
          }
        >
          <div className="panel-body">
            <OverlayDiagnostics diagnostics={diagnosticsView} />
            {diagnostics?.monitors && diagnostics.monitors.length > 0 && (
              <div className="mt-3 text-xs">
                <p className="font-medium text-foreground">Monitores</p>
                <ul className="mt-1 space-y-1 text-muted-foreground">
                  {diagnostics.monitors.map((m) => (
                    <li key={m.monitor_id} className="font-mono">
                      {m.name} · escala {m.scale_factor.toFixed(2)}×
                      {m.is_primary ? " · principal" : ""}
                    </li>
                  ))}
                </ul>
              </div>
            )}
            <p className="mt-3 text-[11px] leading-relaxed text-muted-foreground">
              Configuração efetiva: perfil {captureEffective.profile} · opacidade{" "}
              {configEffective.opacity}% · escala {configEffective.visual_scale}% · modo{" "}
              {configEffective.mode}. Detalhes completos dos erros ficam nesta janela.
            </p>
          </div>
        </Panel>
      </div>
    </>
  );
}

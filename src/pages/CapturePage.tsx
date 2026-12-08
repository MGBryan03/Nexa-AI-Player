import { useEffect, useRef, useState } from "react";
import { Film, Monitor, Play, Settings2, ShieldCheck, Upload } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ResizablePanelGroup, ResizablePanel, ResizableHandle } from "@/components/ui/resizable";
import { Arena } from "@/components/nexa/arena";
import {
  Panel,
  PageHeading,
  Notice,
  Status,
  DemoBadge,
  EmptyState,
} from "@/components/nexa/shared";
import { useCaptureManager } from "@/hooks/useCaptureManager";
import { useCaptureStore } from "@/stores/useCaptureStore";
import { isTauriRuntime } from "@/shared/backendBridge";
import { CapturePreview } from "@/components/capture/CapturePreview";
import { CaptureControls } from "@/components/capture/CaptureControls";
import { CaptureMetrics } from "@/components/capture/CaptureMetrics";
import { CaptureDiagnosticsPanel } from "@/components/capture/CaptureDiagnosticsPanel";
import { useAppStore } from "@/stores/app-store";
import { handleError } from "@/shared/errors";

type CaptureTab = "native" | "demo" | "recording";

/**
 * Fase 08 — Capture Management Interface (item 22).
 *
 * Três abas: a captura nativa da janela autorizada (Windows Graphics
 * Capture, via Capture Manager), a Arena de demonstração e a reprodução
 * local de gravações. A captura nativa exige o aplicativo desktop no
 * Windows; no navegador, a aba nativa informa explicitamente a
 * indisponibilidade em vez de simular uma captura.
 *
 * A seleção de uma janela NÃO inicia a captura: o início exige
 * autorização explícita na aba nativa (item 10).
 */
export function CapturePage() {
  useCaptureManager();
  const isDesktop = isTauriRuntime();
  const available = useCaptureStore((s) => s.available);
  const captureState = useCaptureStore((s) => s.captureState);
  const session = useCaptureStore((s) => s.session);
  const captureError = useCaptureStore((s) => s.error);
  const telemetryUnavailable = useCaptureStore((s) => s.status?.telemetry_unavailable ?? false);
  const [tab, setTab] = useState<CaptureTab>("native");
  const [recording, setRecording] = useState<{ url: string; name: string } | null>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(
    () => () => {
      if (recording) URL.revokeObjectURL(recording.url);
    },
    [recording],
  );

  return (
    <>
      <PageHeading
        title="Central de captura"
        description="Captura visual da janela autorizada, métricas reais e reprodução local."
      >
        <Status>
          {captureState === "CAPTURING"
            ? "Capturando"
            : isDesktop
              ? "Captura nativa disponível"
              : "Captura nativa indisponível"}
        </Status>
      </PageHeading>

      {captureError && <Notice>{captureError}</Notice>}

      {telemetryUnavailable && (
        <Notice>
          Telemetria de recursos indisponível — a captura continua em modo degradado, sem
          monitoramento de pressão de recursos. O espelhamento não está bloqueado, mas verifique o
          backend na Central de Diagnóstico: sem telemetria, a proteção contra pressão crítica não
          consegue avaliar o momento certo de suspender.
        </Notice>
      )}

      {!isDesktop && (
        <Notice>
          A captura nativa está indisponível neste ambiente (navegador). A captura visual de janelas
          exige o aplicativo desktop no Windows (Windows Graphics Capture). Nenhuma janela está
          sendo observada aqui.
        </Notice>
      )}

      <div className="flex flex-wrap gap-2 border-b border-slate-800 pb-2">
        {(
          [
            ["native", "Janela autorizada"],
            ["demo", "Demonstração"],
            ["recording", "Gravação local"],
          ] as [CaptureTab, string][]
        ).map(([tabKey, label]) => (
          <button
            key={tabKey}
            type="button"
            onClick={() => setTab(tabKey)}
            className={`px-3 py-1.5 rounded-lg text-xs font-medium transition ${
              tab === tabKey
                ? "bg-slate-800 text-white border border-slate-600"
                : "bg-transparent text-slate-400 border border-transparent hover:bg-slate-800/60"
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {tab === "native" && (
        <div className="resizable-workspace">
          <ResizablePanelGroup orientation="horizontal">
            <ResizablePanel defaultSize="67%" minSize="40%">
              <Panel
                title="Prévia da captura"
                icon={Monitor}
                action={
                  session ? (
                    <Status>{session.window_title ?? session.window_id}</Status>
                  ) : (
                    <Status>Sem sessão</Status>
                  )
                }
              >
                {isDesktop && available ? (
                  <CapturePreview />
                ) : (
                  <div className="w-full aspect-video bg-background flex items-center justify-center text-sm text-muted-foreground">
                    {isDesktop
                      ? "Captura nativa indisponível nesta máquina."
                      : "Abra o aplicativo desktop no Windows para capturar uma janela."}
                  </div>
                )}
                <div className="preview-footer">
                  <span>
                    {session
                      ? `Sessão ${session.session_id} · geração ${session.generation}`
                      : "Nenhuma sessão ativa"}
                  </span>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => void useCaptureStore.getState().refreshDiagnostics()}
                  >
                    Atualizar diagnóstico
                  </Button>
                </div>
              </Panel>
              <Panel title="Métricas" icon={Settings2}>
                <div className="panel-body">
                  <CaptureMetrics />
                </div>
              </Panel>
            </ResizablePanel>
            <ResizableHandle withHandle />
            <ResizablePanel defaultSize="33%" minSize="25%">
              <Panel title="Controles de captura" icon={Play}>
                <div className="panel-body space-y-5">
                  <CaptureControls />
                </div>
              </Panel>
              <Panel title="Diagnóstico" icon={ShieldCheck}>
                <div className="panel-body">
                  <CaptureDiagnosticsPanel />
                </div>
              </Panel>
            </ResizablePanel>
          </ResizablePanelGroup>
        </div>
      )}

      {tab === "demo" && (
        <Panel title="Fonte visual" icon={Monitor} action={<DemoBadge />}>
          <div className="preview-toolbar">
            <span>Arena sandbox · referência</span>
            <span>CAPTURA INATIVA</span>
          </div>
          <Arena boxes={false} />
          <div className="preview-footer">
            <span>Inferência indisponível · nenhuma detecção real</span>
          </div>
        </Panel>
      )}

      {tab === "recording" && (
        <Panel title="Gravação local" icon={Film} action={<Status>Arquivo local</Status>}>
          <div className="preview-toolbar">
            <span>{recording ? recording.name : "Nenhuma gravação selecionada"}</span>
            <span>CAPTURA INATIVA</span>
          </div>
          {recording ? (
            <video
              src={recording.url}
              controls
              className="w-full aspect-video bg-background"
              aria-label="Gravação local"
            />
          ) : (
            <EmptyState
              icon={Film}
              title="Nenhuma gravação selecionada"
              description="A reprodução é local. Análise automática não está disponível."
            />
          )}
          <div className="preview-footer">
            <span>Inferência indisponível · nenhuma detecção real</span>
            <Button variant="outline" size="sm" onClick={() => input.current?.click()}>
              <Upload /> Abrir gravação
            </Button>
          </div>
        </Panel>
      )}

      <input
        ref={input}
        type="file"
        accept="video/*"
        className="hidden"
        onChange={(e) => {
          const file = e.target.files?.[0];
          if (!file) return;
          if (!file.type.startsWith("video/")) {
            handleError(new Error("Selecione um arquivo de vídeo válido."), "capture");
            return;
          }
          e.target.value = "";
          setRecording({ url: URL.createObjectURL(file), name: file.name });
          setTab("recording");
          useAppStore
            .getState()
            .log(`Gravação ${file.name} aberta para reprodução local.`, "INFO", "capture");
        }}
      />
    </>
  );
}

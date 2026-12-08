import { useEffect, useRef, useState } from "react";
import { Film, Monitor, Play, Square, Upload, Settings2, ShieldCheck } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Checkbox } from "@/components/ui/checkbox";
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
import { Field, Choice } from "@/components/nexa/form-fields";
import { useAppStore } from "@/stores/app-store";
import { handleError } from "@/shared/errors";

export function CapturePage() {
  const config = useAppStore((s) => s.config);
  const [source, setSource] = useState("demo");
  const [authorized, setAuthorized] = useState(false);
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
        description="Fontes visuais e parâmetros de aquisição de frames."
      >
        <Status>Captura nativa indisponível</Status>
      </PageHeading>
      <Notice>
        A captura nativa de janelas agora vive na Central de captura (`/capture`, Fase 08): esta
        página permanece apenas como referência da Arena e de gravações locais. Nenhum aplicativo
        externo está sendo observado aqui.
      </Notice>
      <div className="resizable-workspace">
        <ResizablePanelGroup orientation="horizontal">
          <ResizablePanel defaultSize="67%" minSize="40%">
            <Panel
              title="Fonte visual"
              icon={Monitor}
              action={source === "demo" ? <DemoBadge /> : <Status>Arquivo local</Status>}
            >
              <div className="preview-toolbar">
                <span>
                  {recording && source === "recording"
                    ? recording.name
                    : "Arena sandbox · referência"}
                </span>
                <span>CAPTURA INATIVA</span>
              </div>
              {source === "demo" ? (
                <Arena boxes={false} />
              ) : recording ? (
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
          </ResizablePanel>
          <ResizableHandle withHandle />
          <ResizablePanel defaultSize="33%" minSize="25%">
            <Panel title="Configuração de captura" icon={Settings2}>
              <div className="panel-body space-y-5">
                <Field id="capture-source" label="Fonte">
                  <Choice
                    id="capture-source"
                    value={source}
                    onChange={setSource}
                    options={[
                      { value: "demo", label: "Arena de demonstração" },
                      { value: "recording", label: "Gravação local" },
                      { value: "window", label: "Janela externa · indisponível", disabled: true },
                    ]}
                  />
                </Field>
                <Field id="capture-window" label="Janela do aplicativo">
                  <Input id="capture-window" value="Nenhuma janela disponível" disabled />
                </Field>
                <div className="form-grid">
                  <Field id="capture-fps" label="Meta de FPS">
                    <Input id="capture-fps" value={`${config.captureFps} FPS`} readOnly />
                  </Field>
                  <Field id="capture-resolution" label="Inferência">
                    <Input
                      id="capture-resolution"
                      value={`${config.inferenceWidth} × ${config.inferenceHeight}`}
                      readOnly
                    />
                  </Field>
                </div>
                <label className="flex items-start gap-3 text-xs text-muted-foreground leading-relaxed">
                  <Checkbox
                    checked={authorized}
                    onCheckedChange={(v) => setAuthorized(v === true)}
                    aria-label="Autorizar captura de aplicativo externo"
                  />
                  <span>Autorizo a captura de um aplicativo externo nesta sessão.</span>
                </label>
                <div className="flex gap-2">
                  <Button
                    size="sm"
                    disabled
                    className="flex-1"
                    title="Serviço nativo não implementado"
                  >
                    <Play /> Iniciar captura
                  </Button>
                  <Button variant="outline" size="sm" disabled title="Nenhuma captura em execução">
                    <Square />
                  </Button>
                </div>
                <div className="code-label flex items-center gap-2">
                  <ShieldCheck size={12} /> Autorização não ativa serviços ausentes.
                </div>
              </div>
            </Panel>
          </ResizablePanel>
        </ResizablePanelGroup>
      </div>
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
          setSource("recording");
          useAppStore
            .getState()
            .log(`Gravação ${file.name} aberta para reprodução local.`, "INFO", "capture");
        }}
      />
    </>
  );
}

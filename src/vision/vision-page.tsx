import { useEffect, useMemo, useState } from "react";
import { Link } from "@tanstack/react-router";
import {
  Activity,
  Cpu,
  Eye,
  EyeOff,
  Pause,
  Play,
  RotateCcw,
  ScanEye,
  Settings2,
  Square,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { CapturePreview } from "@/components/capture/CapturePreview";
import { Notice, PageHeading, Panel, Status } from "@/components/nexa/shared";
import { Field } from "@/components/nexa/form-fields";
import { useCaptureStore } from "@/stores/useCaptureStore";
import { useVisionStore } from "@/stores/useVisionStore";
import type { VisionConfig, VisionEngineMode, VisionState } from "@/types/vision";

const DEFAULT_CONFIG: VisionConfig = {
  mode: "NATIVE_SPATIAL_ANALYZER",
  target_fps: 10,
  confidence_threshold: 0.45,
  max_detections: 16,
  enable_motion_detection: true,
  roi: { x: 0, y: 0, width: 1, height: 1 },
  model_id: null,
  model_label: null,
};

function stateLabel(state: VisionState): {
  text: string;
  tone: "success" | "warning" | "destructive" | "neutral";
} {
  switch (state) {
    case "RUNNING":
      return { text: "Análise experimental ativa", tone: "success" };
    case "PAUSED":
      return { text: "Pausada", tone: "warning" };
    case "SUSPENDED":
      return { text: "Suspensa por recursos", tone: "warning" };
    case "ERROR":
      return { text: "Erro no pipeline", tone: "destructive" };
    default:
      return { text: "Ociosa", tone: "neutral" };
  }
}

export function VisionPage() {
  // Fase 08.4: não existe registro de modelos no app — nenhum store expõe
  // `models`. A lista nasce vazia e o seletor cai no campo de ID local
  // (que já existe abaixo). Não inventar um registro aqui: o modo
  // LOCAL_MODEL_PIPELINE reutiliza o analisador espacial e o rótulo é
  // apenas um identificador, sem modelo treinado executado.
  const models: Array<{ id: string; name: string; version: string; format: string }> = [];
  const captureState = useCaptureStore((s) => s.captureState);
  const status = useVisionStore((s) => s.status);
  const latestFrame = useVisionStore((s) => s.latestFrame);
  const diagnostics = useVisionStore((s) => s.diagnostics);
  const loading = useVisionStore((s) => s.loading);
  const error = useVisionStore((s) => s.error);
  const refresh = useVisionStore((s) => s.refresh);
  const start = useVisionStore((s) => s.start);
  const stop = useVisionStore((s) => s.stop);
  const pause = useVisionStore((s) => s.pause);
  const resume = useVisionStore((s) => s.resume);
  const updateConfig = useVisionStore((s) => s.updateConfig);
  const bindEvents = useVisionStore((s) => s.bindEvents);

  const [showBoxes, setShowBoxes] = useState(true);
  const [draft, setDraft] = useState<VisionConfig>(DEFAULT_CONFIG);
  const [dirty, setDirty] = useState(false);

  useEffect(() => {
    void refresh();
    const unbind = bindEvents();
    return unbind;
  }, [refresh, bindEvents]);

  useEffect(() => {
    if (status?.state !== "RUNNING") return;
    const timer = window.setInterval(() => {
      void refresh();
    }, 600);
    return () => window.clearInterval(timer);
  }, [status?.state, refresh]);

  useEffect(() => {
    if (status && !dirty) {
      setDraft(status.config_requested);
    }
  }, [status, dirty]);

  const visionState: VisionState = status?.state ?? "IDLE";
  const badge = stateLabel(visionState);
  const isCapturing = captureState === "CAPTURING";
  const detections = useMemo(() => latestFrame?.detections ?? [], [latestFrame]);

  const patchDraft = (patch: Partial<VisionConfig>) => {
    setDirty(true);
    setDraft((prev) => ({ ...prev, ...patch }));
  };

  const handleModeChange = (mode: VisionEngineMode) => {
    if (mode === "LOCAL_MODEL_PIPELINE") {
      const firstModel = models[0] ?? null;
      patchDraft({
        mode,
        model_id: firstModel ? firstModel.id : draft.model_id,
        model_label: firstModel ? `${firstModel.name} (${firstModel.version})` : draft.model_label,
      });
    } else {
      patchDraft({ mode, model_id: null, model_label: null });
    }
  };

  const handleStart = async () => {
    const ok = await start(draft);
    if (ok) setDirty(false);
  };

  const handleApplyConfig = async () => {
    const ok = await updateConfig(draft);
    if (ok) setDirty(false);
  };

  const handleResetRoi = () => {
    patchDraft({ roi: { x: 0, y: 0, width: 1, height: 1 } });
  };
  return (
    <>
      <PageHeading
        title="Visao computacional (experimental)"
        description="Analise espacial experimental em tempo real sobre os quadros capturados. Modulo desabilitado por padrao — inicia somente por acao explicita do usuario."
      >
        <div className="inline-tools">
          <Status tone={badge.tone}>{badge.text}</Status>
          {visionState === "IDLE" || visionState === "ERROR" ? (
            <Button size="sm" onClick={() => void handleStart()} disabled={loading}>
              <Play /> Iniciar visao
            </Button>
          ) : null}
          {visionState === "RUNNING" ? (
            <Button size="sm" variant="secondary" onClick={() => void pause()} disabled={loading}>
              <Pause /> Pausar
            </Button>
          ) : null}
          {visionState === "PAUSED" ? (
            <Button size="sm" onClick={() => void resume()} disabled={loading}>
              <Play /> Retomar
            </Button>
          ) : null}
          {visionState !== "IDLE" ? (
            <Button size="sm" variant="destructive" onClick={() => void stop()} disabled={loading}>
              <Square /> Encerrar
            </Button>
          ) : null}
        </div>
      </PageHeading>

      {error ? <Notice>{error}</Notice> : null}

      <Notice>
        Modulo experimental e isolado (Fase 08.4): o analisador espacial nao executa modelo treinado
        e as metricas de inferencia exibidas sao estimativas do analisador, nao medicoes reais. O
        processamento nasce desabilitado e so inicia com o botao &ldquo;Iniciar visao&rdquo;.
      </Notice>

      {!isCapturing ? (
        <Notice>
          Nenhuma captura de janela esta ativa no momento. Inicie o espelhamento em{" "}
          <Link to="/capture" className="underline font-medium">
            Central de captura
          </Link>{" "}
          para alimentar o pipeline de visao com quadros reais.
        </Notice>
      ) : null}

      {status?.telemetry_unavailable ? (
        <Notice>
          Telemetria do Resource Management indisponivel ou defasada — operando em modo degradado
          seguro ({status.config_effective.target_fps} FPS efetivos).
        </Notice>
      ) : null}

      <div className="module-grid">
        <Panel
          title="Palco de deteccao ao vivo"
          icon={ScanEye}
          action={
            <div className="inline-tools">
              <span className="code-label">
                {latestFrame
                  ? `Quadro #${latestFrame.frame_sequence} · ${latestFrame.source_width}x${latestFrame.source_height}`
                  : "Aguardando quadro"}
              </span>
              <Button
                variant="ghost"
                size="icon"
                onClick={() => setShowBoxes((v) => !v)}
                title="Alternar marcacoes"
                aria-label="Alternar marcacoes"
              >
                {showBoxes ? <Eye /> : <EyeOff />}
              </Button>
            </div>
          }
        >
          <div className="relative w-full overflow-hidden rounded-md border bg-black/90">
            <CapturePreview />
            {showBoxes ? (
              <div className="pointer-events-none absolute inset-0">
                {draft.roi.x > 0 ||
                draft.roi.y > 0 ||
                draft.roi.width < 1 ||
                draft.roi.height < 1 ? (
                  <div
                    style={{
                      left: `${draft.roi.x * 100}%`,
                      top: `${draft.roi.y * 100}%`,
                      width: `${draft.roi.width * 100}%`,
                      height: `${draft.roi.height * 100}%`,
                    }}
                    className="absolute border border-dashed border-amber-400/80 bg-amber-400/5"
                  />
                ) : null}
                {detections.map((box) => (
                  <div
                    key={box.id}
                    style={{
                      left: `${box.x * 100}%`,
                      top: `${box.y * 100}%`,
                      width: `${box.width * 100}%`,
                      height: `${box.height * 100}%`,
                    }}
                    className="absolute border-2 border-emerald-400 bg-emerald-400/10"
                  >
                    <span className="absolute -top-5 left-0 whitespace-nowrap rounded bg-emerald-500 px-1.5 py-0.5 text-[10px] font-semibold text-black">
                      {box.label} {(box.confidence * 100).toFixed(0)}%
                    </span>
                  </div>
                ))}
              </div>
            ) : null}
          </div>

          <table className="info-table mt-4">
            <thead>
              <tr>
                <th>Classe / Regiao</th>
                <th>Pontuacao espacial</th>
                <th>Movimento</th>
                <th>Coordenadas (norm.)</th>
              </tr>
            </thead>
            <tbody>
              {detections.length === 0 ? (
                <tr>
                  <td colSpan={4} className="text-muted-foreground">
                    {visionState === "RUNNING"
                      ? "Nenhuma regiao acima do limiar de confianca neste quadro."
                      : "Inicie o pipeline de visao para inspecionar deteccoes em tempo real."}
                  </td>
                </tr>
              ) : (
                detections.map((box) => (
                  <tr key={box.id}>
                    <td>{box.label}</td>
                    <td className="mono">{(box.confidence * 100).toFixed(1)}%</td>
                    <td className="mono">{(box.motion_score * 100).toFixed(0)}%</td>
                    <td className="mono">
                      x:{box.x.toFixed(2)} y:{box.y.toFixed(2)} ({box.width.toFixed(2)}x
                      {box.height.toFixed(2)})
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </Panel>
        <div className="space-y-4">
          <Panel title="Parametros da analise experimental" icon={Settings2}>
            <div className="panel-body space-y-4">
              <Field id="vision-mode" label="Motor de visao">
                <select
                  id="vision-mode"
                  className="h-10 w-full rounded-md border border-input bg-background px-3 py-2 text-sm leading-normal"
                  value={draft.mode}
                  onChange={(e) => handleModeChange(e.target.value as VisionEngineMode)}
                >
                  <option value="NATIVE_SPATIAL_ANALYZER">Analisador Espacial Nativo (CPU)</option>
                  <option value="LOCAL_MODEL_PIPELINE">
                    Pipeline de modelo local (experimental — analisador espacial, sem modelo
                    treinado)
                  </option>
                </select>
              </Field>

              {draft.mode === "LOCAL_MODEL_PIPELINE" ? (
                <Field
                  id="vision-model-select"
                  label="Modelo registrado"
                  hint={
                    models.length === 0
                      ? "Nenhum modelo cadastrado. Cadastre em Modelos ou informe um ID local. Nenhum modelo treinado e executado: o modo reutiliza o analisador espacial e o rotulo e apenas um identificador."
                      : "Selecione um modelo local validado no registro. Nenhum modelo treinado e executado: o modo reutiliza o analisador espacial e o rotulo e apenas um identificador."
                  }
                >
                  {models.length > 0 ? (
                    <select
                      id="vision-model-select"
                      className="h-10 w-full rounded-md border border-input bg-background px-3 py-2 text-sm leading-normal"
                      value={draft.model_id ?? ""}
                      onChange={(e) => {
                        const found = models.find((m) => m.id === e.target.value);
                        patchDraft({
                          model_id: e.target.value || null,
                          model_label: found ? `${found.name} (${found.version})` : null,
                        });
                      }}
                    >
                      {models.map((m) => (
                        <option key={m.id} value={m.id}>
                          {m.name} · v{m.version} ({m.format.toUpperCase()})
                        </option>
                      ))}
                    </select>
                  ) : (
                    <Input
                      id="vision-model-select"
                      placeholder="ex: yolov8n-local"
                      value={draft.model_id ?? ""}
                      onChange={(e) =>
                        patchDraft({
                          model_id: e.target.value || null,
                          model_label: e.target.value || null,
                        })
                      }
                    />
                  )}
                </Field>
              ) : null}

              <div className="grid grid-cols-2 gap-3">
                <Field id="vision-fps" label="FPS alvo (1-30)">
                  <Input
                    id="vision-fps"
                    type="number"
                    min={1}
                    max={30}
                    value={draft.target_fps}
                    onChange={(e) => {
                      const v = Math.max(1, Math.min(30, Number(e.target.value) || 1));
                      patchDraft({ target_fps: v });
                    }}
                  />
                </Field>

                <Field id="vision-threshold" label="Pontuacao minima (espacial)">
                  <Input
                    id="vision-threshold"
                    type="number"
                    min={0.05}
                    max={0.99}
                    step={0.05}
                    value={draft.confidence_threshold}
                    onChange={(e) => {
                      const v = Math.max(0.05, Math.min(0.99, Number(e.target.value) || 0.05));
                      patchDraft({ confidence_threshold: v });
                    }}
                  />
                </Field>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <Field id="vision-max-det" label="Max. deteccoes (1-64)">
                  <Input
                    id="vision-max-det"
                    type="number"
                    min={1}
                    max={64}
                    value={draft.max_detections}
                    onChange={(e) => {
                      const v = Math.max(1, Math.min(64, Number(e.target.value) || 1));
                      patchDraft({ max_detections: v });
                    }}
                  />
                </Field>

                <Field id="vision-motion" label="Deteccao de movimento">
                  <label className="flex h-9 items-center gap-2 text-sm">
                    <input
                      id="vision-motion"
                      type="checkbox"
                      checked={draft.enable_motion_detection}
                      onChange={(e) => patchDraft({ enable_motion_detection: e.target.checked })}
                    />
                    <span>Ativa entre quadros</span>
                  </label>
                </Field>
              </div>
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-medium">Regiao de interesse (ROI normalizada)</span>
                  <Button type="button" variant="ghost" size="sm" onClick={handleResetRoi}>
                    <RotateCcw className="mr-1 h-3.5 w-3.5" /> Tela cheia
                  </Button>
                </div>
                <div className="grid grid-cols-4 gap-2">
                  <Input
                    aria-label="ROI X"
                    type="number"
                    min={0}
                    max={0.95}
                    step={0.05}
                    value={draft.roi.x}
                    onChange={(e) =>
                      patchDraft({
                        roi: {
                          ...draft.roi,
                          x: Math.max(0, Math.min(0.95, Number(e.target.value) || 0)),
                        },
                      })
                    }
                  />
                  <Input
                    aria-label="ROI Y"
                    type="number"
                    min={0}
                    max={0.95}
                    step={0.05}
                    value={draft.roi.y}
                    onChange={(e) =>
                      patchDraft({
                        roi: {
                          ...draft.roi,
                          y: Math.max(0, Math.min(0.95, Number(e.target.value) || 0)),
                        },
                      })
                    }
                  />
                  <Input
                    aria-label="ROI Largura"
                    type="number"
                    min={0.05}
                    max={1}
                    step={0.05}
                    value={draft.roi.width}
                    onChange={(e) =>
                      patchDraft({
                        roi: {
                          ...draft.roi,
                          width: Math.max(0.05, Math.min(1, Number(e.target.value) || 0.05)),
                        },
                      })
                    }
                  />
                  <Input
                    aria-label="ROI Altura"
                    type="number"
                    min={0.05}
                    max={1}
                    step={0.05}
                    value={draft.roi.height}
                    onChange={(e) =>
                      patchDraft({
                        roi: {
                          ...draft.roi,
                          height: Math.max(0.05, Math.min(1, Number(e.target.value) || 0.05)),
                        },
                      })
                    }
                  />
                </div>
              </div>

              <Button
                size="sm"
                className="w-full"
                onClick={() => void handleApplyConfig()}
                disabled={loading || !dirty}
              >
                <Cpu /> Aplicar configuracao
              </Button>
            </div>
          </Panel>

          <Panel title="Telemetria e metricas da cena" icon={Activity}>
            <div className="panel-body space-y-2">
              <div className="detail-row">
                <span>Latencia media / ultima (estimativa)</span>
                <strong className="mono">
                  {status?.average_latency_ms != null
                    ? `${status.average_latency_ms.toFixed(2)} ms`
                    : "— ms"}
                  {latestFrame ? ` (${latestFrame.latency_ms.toFixed(2)} ms)` : ""}
                </strong>
              </div>
              <div className="detail-row">
                <span>FPS efetivo / alvo (estimativa)</span>
                <strong className="mono">
                  {status?.inference_fps != null ? `${status.inference_fps.toFixed(1)}` : "—"} /{" "}
                  {status?.config_effective.target_fps ?? draft.target_fps} FPS
                </strong>
              </div>
              <div className="detail-row">
                <span>Quadros analisados</span>
                <strong className="mono">{status?.frames_analyzed ?? 0}</strong>
              </div>
              <div className="detail-row">
                <span>Luminancia / Contraste</span>
                <strong className="mono">
                  {latestFrame
                    ? `${(latestFrame.scene.mean_luminance * 100).toFixed(0)}% / ${(latestFrame.scene.contrast_score * 100).toFixed(0)}%`
                    : "—"}
                </strong>
              </div>
              <div className="detail-row">
                <span>Movimento / Bordas</span>
                <strong className="mono">
                  {latestFrame
                    ? `${(latestFrame.scene.motion_ratio * 100).toFixed(1)}% / ${(latestFrame.scene.edge_density * 100).toFixed(1)}%`
                    : "—"}
                </strong>
              </div>
              <div className="detail-row">
                <span>Memoria estimada</span>
                <strong className="mono">
                  {diagnostics
                    ? `${(diagnostics.estimated_memory_bytes / (1024 * 1024)).toFixed(2)} MB`
                    : "—"}
                </strong>
              </div>
              <div className="detail-row">
                <span>Estado de recursos</span>
                <strong className="mono">{status?.resource_state ?? "NORMAL"}</strong>
              </div>
              <p className="text-xs text-muted-foreground">
                Estimativas do analisador espacial experimental — nao sao medicoes de inferencia de
                um modelo treinado.
              </p>
            </div>
          </Panel>
        </div>
      </div>
    </>
  );
}

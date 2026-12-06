import { useEffect, useState } from "react";
import {
  Check,
  Save,
  Zap,
  Leaf,
  Gauge,
  Server,
  ShieldCheck,
  RotateCcw,
  Download,
} from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Panel, PageHeading, Notice, Status } from "@/components/nexa/shared";
import { Field, Choice } from "@/components/nexa/form-fields";
import { useAppStore } from "@/stores/app-store";
import {
  profileLabels,
  profiles,
  type PerformanceConfig,
  type ProfileId,
} from "@/core/performance";
import { readLocal, writeLocal, downloadJson } from "@/services/local-storage";
import { DesktopDiagnosticsPanel } from "@/desktop/diagnostics-panel";
import { detectEnvironment } from "@/desktop/environment";
import { handleError } from "@/shared/errors";
import { preferencesSchema } from "./preferences";
export function SettingsPage() {
  const { config, saveConfig, hydrated } = useAppStore();
  const [draft, setDraft] = useState<PerformanceConfig>(config);
  const [endpoint, setEndpoint] = useState("http://127.0.0.1:8000");
  const [mode, setMode] = useState("observation");
  useEffect(() => {
    setDraft(config);
  }, [config]);
  useEffect(() => {
    if (!hydrated) return;
    const p = preferencesSchema.safeParse(readLocal("preferences"));
    if (p.success) {
      setEndpoint(p.data.endpoint);
      setMode(p.data.mode);
    }
  }, [hydrated]);
  async function save() {
    try {
      const p = preferencesSchema.parse({ endpoint, mode });
      await saveConfig(draft);
      await writeLocal("preferences", p);
      toast.success(
        detectEnvironment().environment === "tauri"
          ? "Configurações gravadas no diretório do aplicativo."
          : "Configurações salvas neste navegador.",
      );
    } catch (e) {
      handleError(e, "settings");
    }
  }
  return (
    <>
      <PageHeading
        title="Configurações"
        description="Preferências locais, desempenho e segurança operacional."
      >
        <Button
          variant="outline"
          size="sm"
          onClick={() => {
            setDraft(profiles.equilibrado);
            toast.info("Perfil padrão selecionado. Salve para aplicar.");
          }}
        >
          <RotateCcw /> Restaurar perfil
        </Button>
        <Button size="sm" disabled={!hydrated} onClick={() => void save()}>
          <Save /> Salvar alterações
        </Button>
      </PageHeading>
      <Notice>
        Os valores de FPS e resolução são metas, não resultados medidos. Reservas de memória ainda
        não são impostas por um serviço local.
      </Notice>
      <Panel
        title="Perfil de processamento"
        icon={Gauge}
        action={<Status tone="primary">Padrão: Equilibrado</Status>}
      >
        <div className="panel-body">
          <div className="profile-options">
            {(["economico", "equilibrado", "desempenho"] as ProfileId[]).map((id) => {
              const Icon = id === "economico" ? Leaf : id === "equilibrado" ? Zap : Gauge;
              return (
                <Button
                  key={id}
                  variant={draft.profile === id ? "selected" : "outline"}
                  className="profile-option"
                  onClick={() => setDraft({ ...profiles[id] })}
                >
                  <strong>
                    <Icon /> {profileLabels[id]}
                    {draft.profile === id && <Check size={12} />}
                  </strong>
                  <span>
                    Meta {profiles[id].captureFps} FPS · {profiles[id].inferenceWidth} ×{" "}
                    {profiles[id].inferenceHeight}
                  </span>
                  <small>
                    {id === "economico"
                      ? "Efeitos reduzidos · telemetria 0,5 Hz"
                      : id === "equilibrado"
                        ? "Processamento adaptativo · telemetria 1 Hz"
                        : "Experimental · GPU quando disponível"}
                  </small>
                </Button>
              );
            })}
          </div>
          <div className="form-grid">
            {[
              { key: "captureFps", label: "Meta de captura (FPS)", min: 1, max: 60, step: 1 },
              {
                key: "telemetryHz",
                label: "Frequência de telemetria (Hz)",
                min: 0.2,
                max: 10,
                step: 0.1,
              },
              {
                key: "inferenceWidth",
                label: "Largura de inferência (px)",
                min: 128,
                max: 1920,
                step: 1,
              },
              {
                key: "inferenceHeight",
                label: "Altura de inferência (px)",
                min: 128,
                max: 1920,
                step: 1,
              },
              {
                key: "ramLimitMb",
                label: "Orçamento planejado de RAM (MB)",
                min: 512,
                max: 4096,
                step: 1,
              },
              {
                key: "maxQueuedFrames",
                label: "Limite planejado da fila (frames)",
                min: 1,
                max: 4,
                step: 1,
              },
            ].map(({ key, label, min, max, step }) => (
              <Field key={key} id={`performance-${key}`} label={label}>
                <Input
                  id={`performance-${key}`}
                  type="number"
                  min={min}
                  max={max}
                  step={step}
                  value={draft[key as keyof PerformanceConfig] as number}
                  onChange={(e) => setDraft({ ...draft, [key]: Number(e.target.value) })}
                />
              </Field>
            ))}
          </div>
          <div className="mt-5">
            {[
              {
                key: "adaptive",
                label: "Processamento adaptativo",
                hint: "Contrato preparado; controle de recursos ainda não implementado.",
              },
              {
                key: "preferGpu",
                label: "Preferir aceleração gráfica",
                hint: "Disponibilidade da GPU será verificada localmente.",
              },
              {
                key: "reducedEffects",
                label: "Reduzir efeitos visuais",
                hint: "Aplicado à interface após salvar.",
              },
            ].map(({ key, label, hint }) => (
              <div className="toggle-row" key={key}>
                <div>
                  <label htmlFor={`setting-${key}`}>{label}</label>
                  <small>{hint}</small>
                </div>
                <Switch
                  id={`setting-${key}`}
                  checked={draft[key as keyof PerformanceConfig] === true}
                  onCheckedChange={(v) => setDraft({ ...draft, [key]: v })}
                />
              </div>
            ))}
          </div>
        </div>
      </Panel>
      <div className="bottom-grid">
        <Panel title="Backend e modo operacional" icon={Server}>
          <div className="panel-body space-y-5">
            <Field
              id="backend-endpoint"
              label="Endereço do backend local"
              hint="Somente loopback. Nenhuma conexão será iniciada nesta fase."
            >
              <Input
                id="backend-endpoint"
                value={endpoint}
                onChange={(e) => setEndpoint(e.target.value)}
              />
            </Field>
            <Field id="operational-mode" label="Modo planejado">
              <Choice
                id="operational-mode"
                value={mode}
                onChange={setMode}
                options={[
                  { value: "observation", label: "Observação visual" },
                  { value: "recordings", label: "Análise de gravações" },
                  { value: "diagnostic", label: "Diagnóstico" },
                  { value: "simulation", label: "Simulação" },
                  { value: "training", label: "Treinamento" },
                  { value: "evaluation", label: "Avaliação de agentes" },
                  { value: "autonomous", label: "Execução autônoma · somente simulador" },
                ]}
              />
            </Field>
            <div className="service-row">
              <span>Estado do serviço</span>
              <Status tone="warning">Indisponível</Status>
            </div>
          </div>
        </Panel>
        <Panel title="Armazenamento e segurança" icon={ShieldCheck}>
          <div className="panel-body">
            <div className="detail-row">
              <span>Armazenamento atual</span>
              <strong>
                {detectEnvironment().environment === "tauri"
                  ? "Arquivo local nativo"
                  : "Navegador local"}
              </strong>
            </div>
            <div className="detail-row">
              <span>SQLite desktop</span>
              <strong>Não implementado</strong>
            </div>
            <div className="detail-row">
              <span>Privilégios administrativos</span>
              <strong>Não exigidos</strong>
            </div>
            <div className="detail-row">
              <span>Inicialização automática</span>
              <strong>Bloqueada</strong>
            </div>
            <div className="detail-row">
              <span>Atalhos globais</span>
              <strong>Não implementados</strong>
            </div>
            <div className="detail-row">
              <span>Autonomia externa</span>
              <strong>Não permitida</strong>
            </div>
            <Button
              variant="outline"
              size="sm"
              className="mt-4"
              onClick={() =>
                downloadJson("nexa-configuracao.json", {
                  version: 1,
                  performance: config,
                  preferences: preferencesSchema.safeParse(readLocal("preferences")).success
                    ? preferencesSchema.parse(readLocal("preferences"))
                    : null,
                })
              }
            >
              <Download /> Exportar configuração
            </Button>
          </div>
        </Panel>
      </div>
      <DesktopDiagnosticsPanel />
    </>
  );
}

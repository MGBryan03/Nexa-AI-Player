import { useState } from "react";
import { FlaskConical, Plus, Play, History, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Dialog, DialogContent, DialogTitle, DialogDescription } from "@/components/ui/dialog";
import { Panel, PageHeading, Notice, EmptyState, Status } from "@/components/nexa/shared";
import { Field } from "@/components/nexa/form-fields";
import { useLocalRegistry } from "@/shared/local-registry";
import { handleError } from "@/shared/errors";
import { scenarioSchema, type Scenario } from "./scenario";
const initial = { name: "", episodes: 100, rewardGoal: 10, penaltyCollision: -1, seed: 42 };
export function TrainingPage() {
  const { items, save } = useLocalRegistry("scenarios", scenarioSchema);
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState(initial);
  return (
    <>
      <PageHeading
        title="Ambiente de treinamento"
        description="Cenários, recompensas e sessões de aprendizado."
      >
        <Button size="sm" onClick={() => setOpen(true)}>
          <Plus /> Novo cenário
        </Button>
      </PageHeading>
      <Notice>
        Simulador e motor de treinamento não implementados. Nenhum episódio foi executado. As
        configurações de cenário são salvas no armazenamento local do ambiente atual.
      </Notice>
      <Panel
        title="Cenários configurados"
        icon={FlaskConical}
        action={<Status>{items.length} registro(s)</Status>}
      >
        {items.length ? (
          <table className="info-table">
            <thead>
              <tr>
                <th>Cenário</th>
                <th>Meta de episódios</th>
                <th>Recompensa</th>
                <th>Ações</th>
              </tr>
            </thead>
            <tbody>
              {items.map((s) => (
                <tr key={s.id}>
                  <td>{s.name}</td>
                  <td className="mono">{s.episodes}</td>
                  <td className="mono">{s.rewardGoal}</td>
                  <td>
                    <div className="inline-tools">
                      <Button
                        disabled
                        size="icon"
                        variant="ghost"
                        title="Treinamento não implementado"
                      >
                        <Play />
                      </Button>
                      <Button
                        size="icon"
                        variant="ghost"
                        aria-label={`Excluir cenário ${s.name}`}
                        title="Excluir cenário"
                        onClick={async () => {
                          try {
                            await save((current) => current.filter((i) => i.id !== s.id));
                          } catch (e) {
                            handleError(e);
                          }
                        }}
                      >
                        <Trash2 />
                      </Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <EmptyState
            icon={FlaskConical}
            title="Nenhum cenário configurado"
            description="Cenários registram metas e recompensas para integração futura com o simulador próprio."
          />
        )}
      </Panel>
      <div className="bottom-grid">
        <Panel title="Sessões e histórico de episódios" icon={History}>
          <EmptyState
            icon={History}
            title="Nenhuma sessão de treinamento"
            description="A execução de episódios dependerá do simulador e do motor local."
          />
        </Panel>
        <Panel title="Métricas de aprendizado" icon={FlaskConical}>
          <div className="panel-body">
            <div className="detail-row">
              <span>Episódios concluídos</span>
              <strong>—</strong>
            </div>
            <div className="detail-row">
              <span>Recompensa média</span>
              <strong>—</strong>
            </div>
            <div className="detail-row">
              <span>Taxa de sucesso</span>
              <strong>—</strong>
            </div>
            <p className="code-label mt-4">Contratos: Gymnasium · Stable-Baselines3</p>
          </div>
        </Panel>
      </div>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogTitle>Novo cenário</DialogTitle>
          <DialogDescription>Metas de treinamento local; não iniciam uma sessão.</DialogDescription>
          <form
            className="modal-form"
            onSubmit={async (e) => {
              e.preventDefault();
              try {
                const scenario: Scenario = scenarioSchema.parse({
                  ...draft,
                  id: crypto.randomUUID(),
                });
                await save((current) => [...current, scenario]);
                setOpen(false);
                setDraft(initial);
                toast.success("Cenário salvo localmente.");
              } catch (err) {
                handleError(err, "training");
              }
            }}
          >
            <Field id="scenario-name" label="Nome">
              <Input
                id="scenario-name"
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                required
                minLength={2}
                maxLength={60}
              />
            </Field>
            <div className="form-grid">
              {[
                { key: "episodes", label: "Meta de episódios", min: 1, max: 100000 },
                { key: "seed", label: "Seed", min: 0, max: 2147483647 },
                { key: "rewardGoal", label: "Recompensa por objetivo", min: -100, max: 100 },
                { key: "penaltyCollision", label: "Penalidade de colisão", min: -100, max: 0 },
              ].map(({ key, label, min, max }) => (
                <Field key={key} id={`scenario-${key}`} label={label}>
                  <Input
                    id={`scenario-${key}`}
                    type="number"
                    min={min}
                    max={max}
                    required
                    value={draft[key as keyof typeof initial]}
                    onChange={(e) => setDraft({ ...draft, [key]: Number(e.target.value) })}
                  />
                </Field>
              ))}
            </div>
            <Button type="submit">
              <Plus /> Salvar cenário
            </Button>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}

import { useState } from "react";
import { Bot, Plus, Play, Square, Trash2, ShieldCheck } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Dialog, DialogContent, DialogTitle, DialogDescription } from "@/components/ui/dialog";
import { PageHeading, Panel, EmptyState, Notice, Status } from "@/components/nexa/shared";
import { Field, Choice } from "@/components/nexa/form-fields";
import { useAppStore, type Agent } from "@/stores/app-store";
import { handleError } from "@/shared/errors";
export function AgentsPage() {
  const { agents, addAgent, removeAgent, emergencyStop, emergency, resetEmergency } = useAppStore();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [strategy, setStrategy] = useState<Agent["strategy"]>("Balanceada");
  return (
    <>
      <PageHeading
        title="Central de agentes"
        description="Agentes, estratégias e segurança operacional."
      >
        <Button variant="safety" size="sm" onClick={emergencyStop}>
          <Square /> Parada de emergência
        </Button>
        <Button size="sm" disabled={emergency} onClick={() => setOpen(true)}>
          <Plus /> Novo agente
        </Button>
      </PageHeading>
      <Notice>
        Execução restrita ao simulador próprio, ainda não implementado. Os registros abaixo são
        configurações locais; não representam agentes em execução.
      </Notice>
      {agents.length === 0 ? (
        <Panel title="Agentes registrados" icon={Bot}>
          <EmptyState
            icon={Bot}
            title="Nenhum agente registrado"
            description="O registro local estará disponível para configuração. A execução permanece bloqueada enquanto o simulador estiver indisponível."
          >
            <Button variant="outline" size="sm" disabled={emergency} onClick={() => setOpen(true)}>
              <Plus /> Cadastrar agente
            </Button>
          </EmptyState>
        </Panel>
      ) : (
        <div className="item-grid">
          {agents.map((a) => (
            <article className="panel" key={a.id}>
              <div className="item-body">
                <div className="flex items-center justify-between">
                  <Bot className="item-icon" size={26} />
                  <Status tone={a.state === "EMERGENCY_STOP" ? "destructive" : "muted"}>
                    {a.state}
                  </Status>
                </div>
                <h3>{a.name}</h3>
                <p>Estratégia {a.strategy.toLowerCase()}</p>
                <div className="detail-row">
                  <span>Ambiente</span>
                  <strong>Simulador próprio</strong>
                </div>
                <div className="detail-row">
                  <span>Execução</span>
                  <strong>Indisponível</strong>
                </div>
              </div>
              <div className="item-footer">
                <Button size="sm" disabled title="Simulador não implementado">
                  <Play /> Executar
                </Button>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={`Excluir ${a.name}`}
                  title="Excluir registro"
                  onClick={async () => {
                    try {
                      await removeAgent(a.id);
                      toast.success("Registro removido.");
                    } catch (e) {
                      handleError(e, "agents");
                    }
                  }}
                >
                  <Trash2 />
                </Button>
              </div>
            </article>
          ))}
        </div>
      )}
      <Panel title="Segurança operacional" icon={ShieldCheck} className="mt-5">
        <div className="panel-body">
          <div className="detail-row">
            <span>Inicialização automática</span>
            <strong>Desabilitada</strong>
          </div>
          <div className="detail-row">
            <span>Aplicativos externos</span>
            <strong>Sem comandos autônomos</strong>
          </div>
          <div className="detail-row">
            <span>Estados operacionais</span>
            <strong>IDLE → EMERGENCY_STOP</strong>
          </div>
          {emergency && (
            <Button variant="outline" size="sm" className="mt-3" onClick={resetEmergency}>
              <ShieldCheck /> Liberar bloqueio sem executar agentes
            </Button>
          )}
        </div>
      </Panel>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogTitle>Novo agente</DialogTitle>
          <DialogDescription>
            Registro de configuração local. O agente será criado em IDLE.
          </DialogDescription>
          <form
            className="modal-form"
            onSubmit={async (e) => {
              e.preventDefault();
              try {
                await addAgent({ id: crypto.randomUUID(), name, strategy, state: "IDLE" });
                setOpen(false);
                setName("");
                toast.success("Agente cadastrado em IDLE.");
              } catch (err) {
                handleError(err, "agents");
              }
            }}
          >
            <Field id="agent-name" label="Nome do agente">
              <Input
                id="agent-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                required
                minLength={2}
                maxLength={60}
                placeholder="Nome do agente"
              />
            </Field>
            <Field id="agent-strategy" label="Estratégia">
              <Choice
                id="agent-strategy"
                value={strategy}
                onChange={(v) => {
                  if (v === "Exploração" || v === "Defensiva" || v === "Balanceada") setStrategy(v);
                }}
                options={["Exploração", "Defensiva", "Balanceada"].map((s) => ({
                  value: s,
                  label: s,
                }))}
              />
            </Field>
            <Button type="submit">
              <Plus /> Cadastrar agente
            </Button>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}

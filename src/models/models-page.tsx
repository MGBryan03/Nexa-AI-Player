import { useRef, useState } from "react";
import { Boxes, Plus, Upload, Download, Trash2, FileBox } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Dialog, DialogContent, DialogTitle, DialogDescription } from "@/components/ui/dialog";
import { Field, Choice } from "@/components/nexa/form-fields";
import { PageHeading, Panel, EmptyState, Notice, Status } from "@/components/nexa/shared";
import { useLocalRegistry } from "@/shared/local-registry";
import { downloadJson } from "@/services/local-storage";
import { handleError } from "@/shared/errors";
import { modelSchema, modelImportSchema } from "./registry";
import type { ModelRecord } from "@/types/contracts";
const initial = {
  name: "",
  version: "0.1.0",
  format: "onnx" as ModelRecord["format"],
  description: "",
  accuracy: null,
};
export function ModelsPage() {
  const { items, save } = useLocalRegistry("models", modelSchema);
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState(initial);
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <PageHeading
        title="Gerenciamento de modelos"
        description="Registro local e versionamento de modelos de inteligência artificial."
      >
        <Button variant="outline" size="sm" onClick={() => input.current?.click()}>
          <Upload /> Importar registro
        </Button>
        <Button
          variant="outline"
          size="sm"
          onClick={() => downloadJson("nexa-modelos.json", { version: 1, models: items })}
        >
          <Download /> Exportar
        </Button>
        <Button size="sm" onClick={() => setOpen(true)}>
          <Plus /> Novo modelo
        </Button>
      </PageHeading>
      <Notice>
        O catálogo armazena metadados, não arquivos de modelos. Importação ONNX/PyTorch, validação
        de pesos e carregamento para inferência ainda não estão implementados.
      </Notice>
      <Panel title="Catálogo local" icon={Boxes} action={<Status>{items.length} modelo(s)</Status>}>
        {items.length ? (
          <table className="info-table">
            <thead>
              <tr>
                <th>Modelo / versão</th>
                <th>Formato</th>
                <th>Precisão</th>
                <th>Estado</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {items.map((m) => (
                <tr key={m.id}>
                  <td>
                    <div>{m.name}</div>
                    <small className="code-label">v{m.version}</small>
                  </td>
                  <td className="mono">{m.format.toUpperCase()}</td>
                  <td>Não verificada</td>
                  <td>
                    <Status>Não carregado</Status>
                  </td>
                  <td>
                    <Button
                      variant="ghost"
                      size="icon"
                      title="Remover registro"
                      aria-label={`Remover modelo ${m.name}`}
                      onClick={async () => {
                        try {
                          await save((current) => current.filter((i) => i.id !== m.id));
                          toast.success("Registro removido.");
                        } catch (e) {
                          handleError(e, "models");
                        }
                      }}
                    >
                      <Trash2 />
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <EmptyState
            icon={FileBox}
            title="Nenhum modelo registrado"
            description="Cadastre nome, versão e formato de um modelo. Nenhum peso binário será carregado nesta fase."
          />
        )}
      </Panel>
      <div className="bottom-grid">
        <Panel title="Compatibilidade planejada" icon={Boxes}>
          <div className="panel-body">
            <div className="service-row">
              <span>ONNX Runtime · inferência</span>
              <Status>Não instalado</Status>
            </div>
            <div className="service-row">
              <span>PyTorch · treinamento</span>
              <Status>Não instalado</Status>
            </div>
            <div className="service-row">
              <span>Carregamento sob demanda</span>
              <Status>Contrato tipado</Status>
            </div>
          </div>
        </Panel>
        <Panel title="Informações de treinamento" icon={FileBox}>
          <EmptyState
            icon={FileBox}
            title="Sem métricas verificadas"
            description="Precisão, dataset e histórico serão fornecidos pelo motor de treinamento local."
          />
        </Panel>
      </div>
      <input
        type="file"
        ref={input}
        accept=".json,application/json"
        className="hidden"
        onChange={async (e) => {
          const f = e.target.files?.[0];
          if (!f) return;
          try {
            if (f.size > 1024 * 1024) throw new Error("O registro deve ter no máximo 1 MB.");
            const imported = modelImportSchema.parse(JSON.parse(await f.text()));
            let added = 0;
            await save((current) => {
              const ids = new Set(current.map((m) => m.id));
              const newItems = imported.models.filter((m) => !ids.has(m.id));
              added = newItems.length;
              return [...current, ...newItems];
            });
            toast.success(`${added} registro(s) importado(s). Pesos não carregados.`);
          } catch (err) {
            handleError(err, "models");
          }
          if (input.current) input.current.value = "";
        }}
      />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogTitle>Novo registro de modelo</DialogTitle>
          <DialogDescription>
            Metadados locais. Não inicia inferência nem treinamento.
          </DialogDescription>
          <form
            className="modal-form"
            onSubmit={async (e) => {
              e.preventDefault();
              try {
                const model = modelSchema.parse({ ...draft, id: crypto.randomUUID() });
                await save((current) => [...current, model]);
                setOpen(false);
                setDraft(initial);
                toast.success("Metadados registrados localmente.");
              } catch (err) {
                handleError(err, "models");
              }
            }}
          >
            <Field id="model-name" label="Nome">
              <Input
                id="model-name"
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                required
                minLength={2}
                maxLength={80}
              />
            </Field>
            <div className="form-grid">
              <Field id="model-version" label="Versão">
                <Input
                  id="model-version"
                  value={draft.version}
                  onChange={(e) => setDraft({ ...draft, version: e.target.value })}
                  required
                  maxLength={30}
                />
              </Field>
              <Field id="model-format" label="Formato planejado">
                <Choice
                  id="model-format"
                  value={draft.format}
                  onChange={(v) => {
                    if (v === "onnx" || v === "pytorch") setDraft({ ...draft, format: v });
                  }}
                  options={[
                    { value: "onnx", label: "ONNX" },
                    { value: "pytorch", label: "PyTorch" },
                  ]}
                />
              </Field>
            </div>
            <Field id="model-description" label="Descrição">
              <Input
                id="model-description"
                value={draft.description}
                onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                maxLength={500}
              />
            </Field>
            <Button type="submit">
              <Plus /> Registrar modelo
            </Button>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}

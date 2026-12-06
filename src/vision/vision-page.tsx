import { useState } from "react";
import { ScanEye, Boxes, Settings2, Eye, EyeOff } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Arena } from "@/components/nexa/arena";
import { Panel, PageHeading, Notice, Status, DemoBadge } from "@/components/nexa/shared";
import { Field } from "@/components/nexa/form-fields";
export function VisionPage() {
  const [boxes, setBoxes] = useState(true);
  const [confidence, setConfidence] = useState(0.7);
  return (
    <>
      <PageHeading
        title="Visão computacional"
        description="Detecções, modelos de visão e processamento de imagens."
      >
        <Status>Motor de inferência não implementado</Status>
      </PageHeading>
      <Notice>
        As marcações abaixo são exclusivamente ilustrativas. Não há modelo carregado, captura ativa
        ou inferência real.
      </Notice>
      <div className="module-grid">
        <Panel
          title="Objetos e bounding boxes"
          icon={ScanEye}
          action={
            <div className="inline-tools">
              <DemoBadge />
              <Button
                variant="ghost"
                size="icon"
                onClick={() => setBoxes(!boxes)}
                title="Alternar marcações"
                aria-label="Alternar marcações"
              >
                {boxes ? <Eye /> : <EyeOff />}
              </Button>
            </div>
          }
        >
          <Arena boxes={boxes} />
          <table className="info-table">
            <thead>
              <tr>
                <th>Classe ilustrativa</th>
                <th>Confiança demonstrativa</th>
                <th>Quantidade</th>
              </tr>
            </thead>
            <tbody>
              {[
                { name: "Agente", score: 0.98, count: 1 },
                { name: "Oponente", score: 0.94, count: 2 },
                { name: "Recurso", score: 0.88, count: 3 },
              ]
                .filter((o) => o.score >= confidence)
                .map((o) => (
                  <tr key={o.name}>
                    <td>{o.name}</td>
                    <td className="mono">{o.score.toFixed(2)}</td>
                    <td className="mono">{o.count}</td>
                  </tr>
                ))}
            </tbody>
          </table>
        </Panel>
        <Panel title="Parâmetros de inferência" icon={Settings2}>
          <div className="panel-body space-y-5">
            <Field id="vision-model" label="Modelo ativo">
              <Input id="vision-model" value="Nenhum modelo carregado" disabled />
            </Field>
            <Field
              id="vision-threshold"
              label="Confiança mínima · demonstração"
              hint="Filtro apenas da tabela ilustrativa."
            >
              <Input
                id="vision-threshold"
                type="number"
                min="0"
                max="1"
                step="0.01"
                value={confidence}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  if (v >= 0 && v <= 1) setConfidence(v);
                }}
              />
            </Field>
            <div className="detail-row">
              <span>Tempo de inferência</span>
              <strong>— ms</strong>
            </div>
            <div className="detail-row">
              <span>Modelo / runtime</span>
              <strong>Não disponível</strong>
            </div>
            <div className="detail-row">
              <span>Aceleração CUDA</span>
              <strong>Não verificada</strong>
            </div>
            <Button disabled size="sm" className="w-full">
              <Boxes /> Carregar modelo
            </Button>
            <p className="code-label">Contratos preparados para OpenCV, ONNX Runtime e PyTorch.</p>
          </div>
        </Panel>
      </div>
    </>
  );
}

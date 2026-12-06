import { useEffect, useState } from "react";
import { Monitor, RefreshCw, CheckCircle2, CircleOff, Folder, ShieldCheck } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Panel, Status, Notice } from "@/components/nexa/shared";
import { detectEnvironment, runtimeMode } from "./environment";
import { desktopIpc } from "./ipc";
import type { DesktopDiagnostics } from "./contracts";
import { handleError } from "@/shared/errors";
export function DesktopDiagnosticsPanel() {
  const [environment, setEnvironment] = useState<"web" | "tauri" | null>(null);
  const [diagnostics, setDiagnostics] = useState<DesktopDiagnostics | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function refresh() {
    setBusy(true);
    setError(null);
    setDiagnostics(null);
    try {
      setDiagnostics(await desktopIpc.diagnostics());
    } catch (e) {
      const message = e instanceof Error ? e.message : "Falha de comunicação nativa.";
      setError(message);
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    const env = detectEnvironment().environment;
    setEnvironment(env);
    if (env === "tauri") void refresh();
  }, []);
  const services = diagnostics
    ? [
        { name: "Diagnóstico", ok: diagnostics.services.diagnostics },
        { name: "Armazenamento local", ok: diagnostics.services.storage },
        { name: "Janela principal", ok: diagnostics.services.windowManagement },
        { name: "Captura visual", ok: diagnostics.services.nativeCapture },
        { name: "Monitoramento de hardware", ok: diagnostics.services.hardwareMonitoring },
        { name: "Backend Python", ok: diagnostics.services.pythonBackend },
        {
          name: "Visão / simulador / agentes",
          ok:
            diagnostics.services.vision ||
            diagnostics.services.simulation ||
            diagnostics.services.agents,
        },
      ]
    : [];
  return (
    <Panel
      title="Diagnóstico desktop"
      icon={Monitor}
      action={
        <div className="inline-tools">
          <Status tone={diagnostics ? "success" : "muted"}>
            {busy ? "Verificando" : diagnostics ? "IPC conectado" : "IPC indisponível"}
          </Status>
          <Button
            variant="ghost"
            size="icon"
            title="Atualizar diagnóstico"
            aria-label="Atualizar diagnóstico"
            disabled={environment !== "tauri" || busy}
            onClick={() => void refresh()}
          >
            <RefreshCw className={busy ? "animate-spin" : ""} />
          </Button>
        </div>
      }
      className="mt-5"
    >
      <div className="panel-body">
        {environment === null ? (
          <p className="text-xs text-muted-foreground">Identificando ambiente…</p>
        ) : environment === "web" ? (
          <>
            <div className="flex items-center gap-3 mb-5">
              <div className="agent-icon">
                <Monitor size={18} />
              </div>
              <div>
                <h3 className="text-sm font-medium">Navegador web</h3>
                <p className="text-xs text-muted-foreground mt-1">
                  Serviços nativos indisponíveis neste ambiente.
                </p>
              </div>
            </div>
            <div className="form-grid">
              <div className="detail-row">
                <span>Execução da interface</span>
                <strong>{runtimeMode() === "development" ? "Desenvolvimento" : "Produção"}</strong>
              </div>
              <div className="detail-row">
                <span>Armazenamento atual</span>
                <strong>Navegador local</strong>
              </div>
              <div className="detail-row">
                <span>Versão do aplicativo nativo</span>
                <strong>Não obtida</strong>
              </div>
              <div className="detail-row">
                <span>Windows / arquitetura</span>
                <strong>Não consultados</strong>
              </div>
              <div className="detail-row">
                <span>Diretório nativo</span>
                <strong>Indisponível</strong>
              </div>
              <div className="detail-row">
                <span>Comunicação Rust</span>
                <strong>Indisponível</strong>
              </div>
            </div>
            <div className="flex items-center gap-2 text-[10px] text-muted-foreground mt-4">
              <ShieldCheck size={13} className="text-success" /> Nenhuma chamada nativa é executada
              no navegador.
            </div>
          </>
        ) : error ? (
          <Notice>{error} Nenhum dado nativo foi substituído por informações simuladas.</Notice>
        ) : busy ? (
          <p className="text-xs text-muted-foreground">Obtendo informações do aplicativo…</p>
        ) : diagnostics ? (
          <>
            <div className="form-grid">
              {[
                { label: "Versão do aplicativo", value: diagnostics.version },
                {
                  label: "Ambiente",
                  value: `Tauri · ${diagnostics.mode === "development" ? "desenvolvimento" : "produção"}`,
                },
                {
                  label: "Sistema operacional",
                  value: `${diagnostics.os} · ${diagnostics.osVersion ?? "Versão não obtida"}`,
                },
                { label: "Arquitetura", value: diagnostics.architecture },
                {
                  label: "Processo próprio",
                  value: `PID ${diagnostics.process.pid} · ${diagnostics.process.uptimeSeconds}s`,
                },
                {
                  label: "Estado da aplicação",
                  value: diagnostics.state === "ready" ? "Pronta" : "Encerrando",
                },
              ].map((r) => (
                <div className="detail-row" key={r.label}>
                  <span>{r.label}</span>
                  <strong>{r.value}</strong>
                </div>
              ))}
            </div>
            <div className="border-t border-border pt-4 mt-4">
              <p className="text-xs text-muted-foreground flex items-center gap-2">
                <Folder size={13} /> Diretório de dados
              </p>
              <p className="font-mono text-xs break-all mt-2">{diagnostics.dataDirectory}</p>
            </div>
            <div className="toggle-row mt-3">
              <label htmlFor="remember-desktop-window">
                Lembrar tamanho e posição da janela
                <small>Aplicado pelo aplicativo no próximo início.</small>
              </label>
              <Switch
                id="remember-desktop-window"
                checked={diagnostics.rememberWindow}
                onCheckedChange={async (remember) => {
                  try {
                    await desktopIpc.rememberWindow(remember);
                    await refresh();
                  } catch (e) {
                    handleError(e, "desktop");
                  }
                }}
              />
            </div>
            <div className="bottom-grid">
              <div>
                <h3 className="text-xs font-medium mb-3">Serviços nativos</h3>
                {services.map((s) => (
                  <div className="service-row" key={s.name}>
                    <span>{s.name}</span>
                    <Status tone={s.ok ? "success" : "muted"}>
                      {s.ok ? "Disponível" : "Não implementado"}
                    </Status>
                  </div>
                ))}
              </div>
              <div>
                <h3 className="text-xs font-medium mb-3">Verificações locais</h3>
                {diagnostics.checks.map((c) => (
                  <div className="flex gap-2 py-3 text-xs" key={c.name}>
                    {c.ok ? (
                      <CheckCircle2 size={14} className="text-success shrink-0" />
                    ) : (
                      <CircleOff size={14} className="text-warning shrink-0" />
                    )}
                    <div>
                      {c.name}
                      <p className="text-[10px] text-muted-foreground mt-1 break-words">
                        {c.detail}
                      </p>
                    </div>
                  </div>
                ))}
              </div>
            </div>
            <div className="mt-4 border-t border-border pt-4">
              {diagnostics.directories.map((d) => (
                <div className="py-2" key={d.name}>
                  <Status tone={d.accessible ? "success" : "warning"}>{d.name}</Status>
                  <p className="font-mono text-[10px] text-muted-foreground break-all mt-1">
                    {d.path}
                  </p>
                </div>
              ))}
            </div>
          </>
        ) : null}
      </div>
    </Panel>
  );
}

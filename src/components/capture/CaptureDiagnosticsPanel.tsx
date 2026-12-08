import { useCaptureStore } from "@/stores/useCaptureStore";

/**
 * Fase 08 — painel de diagnóstico da captura (item 22).
 *
 * Sessão, configuração efetiva, estado operacional, capacidades do
 * provedor e histórico de transições. Não exibe valores fictícios: se o
 * diagnóstico ainda não foi carregado, mostra "sem dados".
 */
export function CaptureDiagnosticsPanel() {
  const status = useCaptureStore((s) => s.status);
  const diagnostics = useCaptureStore((s) => s.diagnostics);
  const capabilities = useCaptureStore((s) => s.capabilities);
  const eventHistory = useCaptureStore((s) => s.eventHistory);
  const session = useCaptureStore((s) => s.session);

  return (
    <div className="space-y-3 text-xs">
      <div className="space-y-1">
        <p className="font-medium">Origem autorizada</p>
        {session ? (
          <>
            <p className="font-mono break-all">sessão {session.session_id}</p>
            <p className="font-mono break-all">janela {session.window_id}</p>
            <p className="text-muted-foreground">
              {session.window_title ?? "(sem título)"} · geração {session.generation} · início{" "}
              {session.started_at}
            </p>
          </>
        ) : (
          <p className="text-muted-foreground">Nenhuma sessão ativa.</p>
        )}
      </div>

      <div className="space-y-1">
        <p className="font-medium">Provedor</p>
        {capabilities ? (
          <p className="text-muted-foreground">
            {capabilities.supported
              ? `Windows Graphics Capture disponível (${capabilities.platform})`
              : `Captura indisponível: ${capabilities.reason ?? "plataforma sem suporte"}`}
          </p>
        ) : (
          <p className="text-muted-foreground">Capacidades ainda não carregadas.</p>
        )}
      </div>

      <div className="space-y-1">
        <p className="font-medium">Estado operacional</p>
        <p className="text-muted-foreground">
          {status
            ? `recurso: ${status.resource_state} · pausa manual: ${status.manual_paused ? "sim" : "não"} · revisão ${status.revision}`
            : "sem dados"}
        </p>
      </div>

      {diagnostics && diagnostics.recent_errors.length > 0 && (
        <div className="space-y-1">
          <p className="font-medium">Erros recentes</p>
          <ul className="list-disc pl-4 text-rose-400 space-y-0.5">
            {diagnostics.recent_errors.map((err, i) => (
              <li key={`${i}-${err}`}>{err}</li>
            ))}
          </ul>
        </div>
      )}

      <div className="space-y-1">
        <p className="font-medium">Histórico de transições</p>
        {eventHistory.length === 0 ? (
          <p className="text-muted-foreground">Nenhuma transição registrada nesta sessão.</p>
        ) : (
          <ul className="space-y-0.5 font-mono">
            {eventHistory.slice(-8).map((t, i) => (
              <li key={`${t.revision}-${i}`} className="text-muted-foreground">
                {t.from ?? "—"} → {t.to} · {t.reason}
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

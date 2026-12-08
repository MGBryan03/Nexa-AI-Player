import { useBackendStore } from "@/stores/useBackendStore";
import { useCaptureStore } from "@/stores/useCaptureStore";

/**
 * Fase 08 — painel de diagnóstico da captura (item 22).
 *
 * Sessão, configuração efetiva, estado operacional, capacidades do
 * provedor e histórico de transições. Não exibe valores fictícios: se o
 * diagnóstico ainda não foi carregado, mostra "sem dados".
 *
 * Fase 08.3 (item 7) — cadeia de telemetria: cada etapa com seu último
 * carimbo real (nunca inventado), para localizar onde a informação deixa
 * de avançar no Windows: amostra de hardware → avaliação do engine →
 * publicação no WebSocket → recebimento no Rust → evento Tauri →
 * aplicação no Zustand. A idade é calculada a partir de `nowTick`
 * (atualizado a cada segundo pela assinatura de telemetria).
 */
function ageText(atMs: number | null, nowMs: number): string {
  if (atMs === null) return "sem dados";
  const ageS = Math.max(0, Math.round((nowMs - atMs) / 1000));
  return `há ${ageS}s`;
}

export function CaptureDiagnosticsPanel() {
  const status = useCaptureStore((s) => s.status);
  const diagnostics = useCaptureStore((s) => s.diagnostics);
  const capabilities = useCaptureStore((s) => s.capabilities);
  const eventHistory = useCaptureStore((s) => s.eventHistory);
  const session = useCaptureStore((s) => s.session);
  const configEffective = useCaptureStore((s) => s.configEffective);

  const resourcesStatus = useBackendStore((s) => s.resourcesStatus);
  const resourceTelemetry = useBackendStore((s) => s.resourceTelemetry);
  const lastPacketReceivedAt = useBackendStore((s) => s.lastPacketReceivedAt);
  const telemetryChain = useBackendStore((s) => s.telemetryChain);
  const nowTick = useBackendStore((s) => s.nowTick);
  const isResourcesStale = useBackendStore((s) => s.isResourcesStale());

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
        <p className="text-muted-foreground">
          {resourcesStatus
            ? `engine: ${resourcesStatus.operational_state} · telemetria: ${isResourcesStale ? "defasada" : "fresca"} · efetivo: ${configEffective.profile} ${configEffective.target_fps} FPS ${configEffective.max_width}×${configEffective.max_height}`
            : "estado do engine ainda não carregado"}
        </p>
      </div>

      <div className="space-y-1">
        <p className="font-medium">Cadeia de telemetria</p>
        <p className="text-muted-foreground">
          sessão do backend:{" "}
          {telemetryChain.backendSessionId ?? resourceTelemetry?.session_id ?? "sem dados"}
        </p>
        <ul className="space-y-0.5 font-mono text-muted-foreground">
          <li>
            amostra de hardware:{" "}
            {telemetryChain.lastHardwareSampleSequence !== null
              ? `#${telemetryChain.lastHardwareSampleSequence} · ${ageText(telemetryChain.lastHardwareSampleAt, nowTick)}`
              : "sem dados"}
          </li>
          <li>
            avaliação do engine:{" "}
            {telemetryChain.lastEvaluationSequence !== null
              ? `#${telemetryChain.lastEvaluationSequence} · ${ageText(telemetryChain.lastEvaluationAt, nowTick)}`
              : "sem dados"}
          </li>
          <li>
            último pacote publicado (WS): {ageText(telemetryChain.lastPacketPublishedAt, nowTick)}
          </li>
          <li>último pacote recebido (Rust): {ageText(lastPacketReceivedAt, nowTick)}</li>
          <li>último evento frontend: {ageText(telemetryChain.lastFrontendEventAt, nowTick)}</li>
          <li>
            última aplicação no Zustand: {ageText(telemetryChain.lastZustandApplyAt, nowTick)}
          </li>
        </ul>
        <p className="text-muted-foreground">
          pacotes: {telemetryChain.packetsReceived} · fora de ordem:{" "}
          {telemetryChain.packetsOutOfOrder} · amostras perdidas (salto de sequência):{" "}
          {telemetryChain.packetsWithSequenceGap} · descartados (outra sessão):{" "}
          {telemetryChain.packetsDiscardedWrongSession} · erros de contrato:{" "}
          {telemetryChain.contractErrors}
          {telemetryChain.lastContractError ? ` · último: ${telemetryChain.lastContractError}` : ""}
        </p>
        <p className="text-muted-foreground">
          recuperação automática: {telemetryChain.recoveryAttempts} tentativa(s)
          {telemetryChain.lastRecoveryAt !== null
            ? ` · última ${ageText(telemetryChain.lastRecoveryAt, nowTick)}`
            : ""}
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

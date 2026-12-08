import { useCallback, useEffect, useRef } from "react";
import { captureService } from "@/services/captureService";
import { useBackendStore } from "@/stores/useBackendStore";
import { useCaptureStore } from "@/stores/useCaptureStore";
import type { ResourceOperationalState } from "@/shared/backendBridge";
import type { ResourcePressure } from "@/types/capture";

/**
 * Fase 08.3 (itens 6 e 7) — sincroniza o estado operacional do backend
 * (item 11) com o Capture Manager.
 *
 * Monta no AppShell, ao lado do `useWindowResourceSync`. O backend emite
 * `operational_state` em `resourcesStatus`; aqui ele é aplicado como
 * pressão de recursos do Capture Manager. A proteção é feita no Rust: a
 * pausa manual ou a revogação de autorização nunca é anulada
 * automaticamente.
 *
 * Três coisas distintas, nunca misturadas:
 * - condição operacional do Resource Engine (`operational_state` real);
 * - disponibilidade da telemetria (status ausente ou defasado);
 * - configuração efetiva da captura (vive no Capture Manager / Rust).
 * A falta de telemetria NÃO vira estado operacional inventado: sem
 * `resourcesStatus` ou com telemetria defasada, o hook avisa o Capture
 * Manager com `capture_report_backend_unavailable` (`unavailable: true`)
 * e NÃO aplica NORMAL.
 *
 * v0.8.2 (modo degradado): o aviso acima continua verdadeiro, mas o
 * Capture Manager NÃO bloqueia mais o início da captura nem suspende a
 * sessão ativa só por falta de telemetria — o espelhamento é nativo
 * (WGC) e funciona sem o backend Python. O bloqueio continua valendo
 * apenas para pressão crítica confirmada. A interface exibe o aviso a
 * partir de `CaptureStatus.telemetry_unavailable`. O modo degradado
 * continua existindo; a correção da 08.3 é sobre a fidelidade do estado,
 * não sobre voltar a bloquear o espelhamento por falta de telemetria.
 *
 * v0.8.2 (carga do status): a Central de captura nunca carregava o
 * status de recursos — `refreshResources()` só era chamado pela
 * ResourcesPage — então `resourcesStatus` ficava `null` para sempre
 * nesta página e o hook reportava "backend indisponível" mesmo com o
 * backend conectado. Com o backend conectado e sem status, este hook
 * dispara uma carga HTTP (uma vez por sessão de backend).
 *
 * v0.8.3 (item 6): o estado operacional real é preservado (identidade
 * 1:1 — sem converter INITIALIZING em NORMAL, PAUSED em nada ou ERROR
 * em DEGRADED). O Rust já aceita os oito estados e tem tratamento
 * específico para ERROR, que deve impedir captura insegura. As chamadas
 * IPC são serializadas na ordem de emissão (resposta atrasada nunca
 * reordena a aplicação) e o último estado aplicado só é atualizado após
 * sucesso confirmado; em caso de falha, novas tentativas controladas
 * (backoff, no máximo 3) são agendadas enquanto o estado desejado não
 * mudar.
 *
 * v0.8.4 (item 8) — a disponibilidade da telemetria começa como
 * DESCONHECIDA até confirmação (`lastReportedUnavailable` nasce `null`,
 * nunca "disponível") e o estado de pressão começa DESCONHECIDO/não
 * confirmado (`lastApplied` nasce `null`, nunca Normal por ausência de
 * dados): enquanto desconhecido, aplica-se a política conservadora. O
 * informe `capture_report_backend_unavailable` só é marcado como
 * reportado APÓS sucesso confirmado do IPC, com a mesma estratégia de
 * confirmação + novas tentativas da sincronização de estados
 * operacionais (inicial + 3, backoff 250/500/1000 ms); uma falha deixa
 * a política conservadora como NÃO confirmada (nunca presumida) e as
 * tentativas continuam até a confirmação ou a mudança do valor desejado.
 */

/** Tentativas de sincronização por estado desejado (além da primeira). */
const MAX_SYNC_RETRIES = 3;
/** Backoff entre tentativas (ms). */
const SYNC_RETRY_DELAYS_MS = [250, 500, 1000] as const;
/** Intervalo de recuperação da telemetria enquanto defasada (ms). */
const TELEMETRY_RECOVERY_INTERVAL_MS = 15000;

/**
 * Mapeia o estado operacional do backend Python para a pressão de recursos
 * do Capture Manager. Identidade 1:1 deliberada (Fase 08.3, item 6): o
 * enum Rust já aceita os oito estados, então nenhuma conversão é feita —
 * em especial, `INITIALIZING` NÃO vira `NORMAL`, `PAUSED` é aplicado
 * (não ignorado) e `ERROR` NÃO vira `DEGRADED` (o Rust tem tratamento
 * específico para ERROR, que deve impedir uma captura insegura).
 */
export function mapOperationalStateToPressure(state: ResourceOperationalState): ResourcePressure {
  return state;
}

export function useCaptureResourceSync(): void {
  const snapshot = useBackendStore((state) => state.snapshot);
  const resourcesStatus = useBackendStore((state) => state.resourcesStatus);
  const resourcesLoading = useBackendStore((state) => state.resourcesLoading);
  const refreshResources = useBackendStore((state) => state.refreshResources);
  const recoverResourceTelemetry = useBackendStore((state) => state.recoverResourceTelemetry);
  const backendStale = useBackendStore((state) => state.isResourcesStale());
  const applyResourceState = useCaptureStore((state) => state.applyResourceState);
  const lastApplied = useRef<ResourcePressure | null>(null);
  /**
   * Fase 08.4 (item 8) — disponibilidade da telemetria como informada ao
   * Rust: `null` = DESCONHECIDA (nunca presumida como disponível nem como
   * indisponível); só vira `true`/`false` após sucesso CONFIRMADO do IPC.
   */
  const lastReportedUnavailable = useRef<boolean | null>(null);
  const lastRefreshForSession = useRef<string | null>(null);
  /** Sequência das tentativas de sincronização (descarta resposta atrasada). */
  const syncSeq = useRef(0);
  const retryTimer = useRef<number | null>(null);
  /** Cadeia que serializa as chamadas IPC deste hook na ordem de emissão. */
  const ipcChain = useRef(Promise.resolve());
  /** Sequência dos ciclos de confirmação do informe de indisponibilidade. */
  const reportSeq = useRef(0);
  const reportTimer = useRef<number | null>(null);
  /** Valor do ciclo de confirmação em voo (`null` = nenhum). */
  const reportInFlightValue = useRef<boolean | null>(null);

  const enqueueIpc = useCallback(<T>(fn: () => Promise<T>): Promise<T> => {
    const p = ipcChain.current.then(fn, fn);
    ipcChain.current = p.then(
      () => undefined,
      () => undefined,
    );
    return p;
  }, []);

  /**
   * Fase 08.4 (item 8) — cancela o ciclo de confirmação do informe de
   * indisponibilidade em voo (valor desejado mudou, efeito refeito ou
   * desmontagem). O incremento da sequência invalida as tentativas
   * pendentes; o temporizador é limpo.
   */
  const cancelReportCycle = useCallback((): void => {
    reportSeq.current += 1;
    reportInFlightValue.current = null;
    if (reportTimer.current !== null) {
      window.clearTimeout(reportTimer.current);
      reportTimer.current = null;
    }
  }, []);

  /**
   * Fase 08.4 (item 8) — informa ao Capture Manager a disponibilidade da
   * telemetria (`capture_report_backend_unavailable`) com confirmação e
   * novas tentativas controladas (inicial + 3, backoff 250/500/1000 ms),
   * a mesma estratégia da sincronização de estados operacionais.
   * `lastReportedUnavailable` só é atualizado APÓS o sucesso confirmado
   * do IPC — nunca antes, e os erros nunca são ignorados: enquanto a
   * confirmação não chega, a política conservadora segue NÃO confirmada
   * (nunca presumida) e o próximo efeito tenta de novo. Um ciclo em voo
   * para o mesmo valor não é duplicado; um ciclo para outro valor
   * cancela o anterior.
   */
  const reportUnavailableConfirmed = useCallback(
    (value: boolean): void => {
      if (reportInFlightValue.current === value) return;
      cancelReportCycle();
      const seq = reportSeq.current;
      reportInFlightValue.current = value;
      const run = (attempt: number) => {
        void enqueueIpc(() => captureService.reportBackendUnavailable(value)).then(
          () => {
            // Resposta atrasada (ciclo cancelado/trocado): ignora — nunca
            // marca como reportado um informe que não é o corrente.
            if (seq !== reportSeq.current) return;
            reportInFlightValue.current = null;
            lastReportedUnavailable.current = value;
          },
          () => {
            if (seq !== reportSeq.current) return;
            if (attempt >= MAX_SYNC_RETRIES) {
              // Tentativas esgotadas: segue NÃO confirmado — o próximo
              // efeito (novo status) tenta de novo. Nunca presumido.
              reportInFlightValue.current = null;
              return;
            }
            const delay =
              SYNC_RETRY_DELAYS_MS[Math.min(attempt, SYNC_RETRY_DELAYS_MS.length - 1)] ?? 1000;
            reportTimer.current = window.setTimeout(() => run(attempt + 1), delay);
          },
        );
      };
      run(0);
    },
    [cancelReportCycle, enqueueIpc],
  );

  // v0.8.2: com o backend conectado e sem status de recursos, carrega o
  // status via HTTP (uma vez por sessão de backend). Sem isso, a Central
  // de captura ficava presa em `resourcesStatus === null` e o hook
  // reportava o backend como indisponível para sempre.
  useEffect(() => {
    if (snapshot.state !== "CONNECTED" || resourcesStatus !== null || resourcesLoading) return;
    const sessionKey = `${snapshot.instanceId ?? "?"}/${snapshot.managedPid ?? "?"}`;
    if (lastRefreshForSession.current === sessionKey) return;
    lastRefreshForSession.current = sessionKey;
    void refreshResources();
  }, [snapshot, resourcesStatus, resourcesLoading, refreshResources]);

  // v0.8.3 (item 7): recuperação automática da telemetria enquanto
  // defasada — re-solicita o status em intervalo fixo, com cooldown na
  // store. Não depende da Central de captura estar aberta: este hook é
  // montado no AppShell. A primeira tentativa após ficar defasado ocorre
  // no primeiro intervalo (a carga inicial de status nulo é o efeito
  // acima, uma vez por sessão).
  useEffect(() => {
    if (snapshot.state !== "CONNECTED" || !backendStale) return;
    const timer = window.setInterval(() => {
      recoverResourceTelemetry();
    }, TELEMETRY_RECOVERY_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [snapshot, backendStale, recoverResourceTelemetry]);

  useEffect(() => {
    const unavailable = resourcesStatus === null || backendStale;
    if (unavailable) {
      // Backend desconectado ou telemetria defasada: avisa o Capture
      // Manager (uma vez por transição) e não aplica estado algum — em
      // especial, nunca aplica um NORMAL sem dado real. A tentativa de
      // sincronização pendente é invalidada: o estado desejado deixou de
      // ser confiável.
      syncSeq.current += 1;
      if (retryTimer.current !== null) {
        window.clearTimeout(retryTimer.current);
        retryTimer.current = null;
      }
      if (lastReportedUnavailable.current !== true) {
        // Sem telemetria não há estado para reaplicar quando ela voltar.
        lastApplied.current = null;
        // O informe só é marcado como reportado após sucesso confirmado
        // (item 8): falha aqui não presume a política conservadora.
        reportUnavailableConfirmed(true);
      }
      return () => {
        cancelReportCycle();
      };
    }
    if (lastReportedUnavailable.current !== false) {
      reportUnavailableConfirmed(false);
    }
    const desired = mapOperationalStateToPressure(resourcesStatus.operational_state);
    if (desired === lastApplied.current) {
      return () => {
        cancelReportCycle();
      };
    }
    const seq = ++syncSeq.current;
    let cancelled = false;
    const scheduleRetry = (attempt: number) => {
      if (attempt >= MAX_SYNC_RETRIES) return;
      const delay = SYNC_RETRY_DELAYS_MS[Math.min(attempt, SYNC_RETRY_DELAYS_MS.length - 1)];
      retryTimer.current = window.setTimeout(() => {
        if (cancelled || seq !== syncSeq.current) return;
        run(attempt + 1);
      }, delay);
    };
    const run = (attempt: number) => {
      void enqueueIpc(() => applyResourceState(desired)).then(
        (ok) => {
          // Resposta atrasada (estado desejado já mudou) ou efeito
          // desmontado/trocado: ignora — nunca atualiza `lastApplied`
          // com um sucesso que não é do estado corrente.
          if (cancelled || seq !== syncSeq.current) return;
          if (ok) {
            // Só após sucesso confirmado o estado passa a "aplicado".
            lastApplied.current = desired;
            return;
          }
          scheduleRetry(attempt);
        },
        () => {
          if (cancelled || seq !== syncSeq.current) return;
          scheduleRetry(attempt);
        },
      );
    };
    run(0);
    return () => {
      cancelled = true;
      if (retryTimer.current !== null) {
        window.clearTimeout(retryTimer.current);
        retryTimer.current = null;
      }
      cancelReportCycle();
    };
  }, [
    resourcesStatus,
    backendStale,
    applyResourceState,
    reportUnavailableConfirmed,
    cancelReportCycle,
    enqueueIpc,
  ]);
}

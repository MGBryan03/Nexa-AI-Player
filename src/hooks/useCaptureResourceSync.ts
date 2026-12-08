import { useEffect, useRef } from "react";
import { captureService } from "@/services/captureService";
import { useBackendStore } from "@/stores/useBackendStore";
import { useCaptureStore } from "@/stores/useCaptureStore";
import type { ResourceOperationalState } from "@/shared/backendBridge";
import type { ResourcePressure } from "@/types/capture";

/**
 * Fase 08.1 — sincroniza o estado operacional do backend (item 11) com o
 * Capture Manager.
 *
 * Monta no AppShell, ao lado do `useWindowResourceSync`. O backend emite
 * `operational_state` em `resourcesStatus`; aqui ele é aplicado como
 * pressão de recursos do Capture Manager. A proteção é feita no Rust: a
 * pausa manual ou a revogação de autorização nunca é anulada
 * automaticamente.
 *
 * Comportamento conservador quando o backend está desconectado: sem
 * `resourcesStatus` ou com telemetria defasada (`isResourcesStale()`), o
 * hook avisa o Capture Manager com `capture_report_backend_unavailable`
 * (`unavailable: true`) e NÃO aplica NORMAL — um NORMAL inventado
 * esconderia a falta de telemetria. Quando a telemetria volta, reporta
 * `unavailable: false` e aplica o `operational_state` real.
 *
 * v0.8.2 (modo degradado): o aviso acima continua verdadeiro, mas o
 * Capture Manager NÃO bloqueia mais o início da captura nem suspende a
 * sessão ativa só por falta de telemetria — o espelhamento é nativo
 * (WGC) e funciona sem o backend Python. O bloqueio continua valendo
 * apenas para pressão crítica confirmada. A interface exibe o aviso a
 * partir de `CaptureStatus.telemetry_unavailable`.
 *
 * v0.8.2 (carga do status): a Central de captura nunca carregava o
 * status de recursos — `refreshResources()` só era chamado pela
 * ResourcesPage — então `resourcesStatus` ficava `null` para sempre
 * nesta página e o hook reportava "backend indisponível" mesmo com o
 * backend conectado. Com o backend conectado e sem status, este hook
 * dispara uma carga HTTP (uma vez por sessão de backend).
 */

/**
 * Mapeia o estado operacional do backend Python para a pressão de recursos
 * do Capture Manager. Os cinco estados diretos passam como estão; os
 * demais existem no enum Rust, mas a tradução aqui é uma escolha
 * deliberada (não um mapeamento 1:1):
 * - `INITIALIZING`: nenhuma pressão medida ainda — trata como NORMAL.
 * - `PAUSED`: motor de recursos pausado não emite pressão nova — não
 *   aplica nada (`null`) e mantém o último estado aplicado.
 * - `ERROR`: backend em erro — pressão conservadora (DEGRADED), sem
 *   suspender a captura por conta própria.
 */
export function mapOperationalStateToPressure(
  state: ResourceOperationalState,
): ResourcePressure | null {
  switch (state) {
    case "NORMAL":
      return "NORMAL";
    case "CONSTRAINED":
      return "CONSTRAINED";
    case "DEGRADED":
      return "DEGRADED";
    case "CRITICAL":
      return "CRITICAL";
    case "RECOVERING":
      return "RECOVERING";
    case "INITIALIZING":
      return "NORMAL";
    case "PAUSED":
      return null;
    case "ERROR":
      return "DEGRADED";
  }
}

export function useCaptureResourceSync(): void {
  const snapshot = useBackendStore((state) => state.snapshot);
  const resourcesStatus = useBackendStore((state) => state.resourcesStatus);
  const resourcesLoading = useBackendStore((state) => state.resourcesLoading);
  const refreshResources = useBackendStore((state) => state.refreshResources);
  const backendStale = useBackendStore((state) => state.isResourcesStale());
  const applyResourceState = useCaptureStore((state) => state.applyResourceState);
  const lastApplied = useRef<ResourcePressure | null>(null);
  const lastReportedUnavailable = useRef<boolean | null>(null);
  const lastRefreshForSession = useRef<string | null>(null);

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

  useEffect(() => {
    const unavailable = resourcesStatus === null || backendStale;
    if (unavailable) {
      // Backend desconectado ou telemetria defasada: avisa o Capture
      // Manager (uma vez por transição) e não aplica estado algum — em
      // especial, nunca aplica um NORMAL sem dado real.
      if (lastReportedUnavailable.current !== true) {
        lastReportedUnavailable.current = true;
        // Sem telemetria não há estado para reaplicar quando ela voltar.
        lastApplied.current = null;
        void captureService.reportBackendUnavailable(true).catch(() => {});
      }
      return;
    }
    if (lastReportedUnavailable.current !== false) {
      lastReportedUnavailable.current = false;
      void captureService.reportBackendUnavailable(false).catch(() => {});
    }
    const pressure = mapOperationalStateToPressure(resourcesStatus.operational_state);
    if (pressure === null || pressure === lastApplied.current) return;
    lastApplied.current = pressure;
    void applyResourceState(pressure);
  }, [resourcesStatus, backendStale, applyResourceState]);
}

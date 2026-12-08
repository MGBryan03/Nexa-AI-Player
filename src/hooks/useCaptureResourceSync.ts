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
  const resourcesStatus = useBackendStore((state) => state.resourcesStatus);
  const backendStale = useBackendStore((state) => state.isResourcesStale());
  const applyResourceState = useCaptureStore((state) => state.applyResourceState);
  const lastApplied = useRef<ResourcePressure | null>(null);
  const lastReportedUnavailable = useRef<boolean | null>(null);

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

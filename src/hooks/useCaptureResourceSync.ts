import { useEffect, useRef } from "react";
import { useBackendStore } from "@/stores/useBackendStore";
import { useCaptureStore } from "@/stores/useCaptureStore";
import type { ResourcePressure } from "@/types/capture";

/**
 * Fase 08 — sincroniza o estado operacional do backend (item 16) com o
 * Capture Manager.
 *
 * Monta no AppShell, ao lado do `useWindowResourceSync`. O backend emite
 * `operational_state` em `resourcesStatus`; aqui ele é aplicado como
 * pressão de recursos do Capture Manager. A proteção é feita no Rust: a
 * pausa manual ou a revogação de autorização nunca é anulada
 * automaticamente.
 */
export function useCaptureResourceSync(): void {
  const operationalState = useBackendStore(
    (state) => state.resourcesStatus?.operational_state ?? "NORMAL",
  );
  const applyResourceState = useCaptureStore((state) => state.applyResourceState);
  const lastApplied = useRef<ResourcePressure | null>(null);

  useEffect(() => {
    const state = operationalState as ResourcePressure;
    if (state === lastApplied.current) return;
    lastApplied.current = state;
    void applyResourceState(state);
  }, [operationalState, applyResourceState]);
}

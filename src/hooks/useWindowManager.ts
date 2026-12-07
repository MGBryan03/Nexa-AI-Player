import { useEffect } from "react";
import { useBackendStore } from "@/stores/useBackendStore";
import { acquireWindowSubscription, useWindowStore } from "@/stores/useWindowStore";

/**
 * Fase 07 — hook de integração da página de janelas.
 *
 * Adquire a assinatura única de eventos do Window Manager ao montar e a
 * libera ao desmontar (sem listener duplicado ao navegar entre páginas).
 * Sincroniza o perfil operacional efetivo e o estado crítico do Resource
 * Management Engine com a store de janelas: em estado CRÍTICO a descoberta
 * opcional é suspensa e só a validação essencial é preservada.
 */
export function useWindowManager(): void {
  const effectiveProfile = useBackendStore(
    (state) => state.resourcesStatus?.effective_profile ?? "Balanced",
  );
  const operationalState = useBackendStore(
    (state) => state.resourcesStatus?.operational_state ?? "NORMAL",
  );
  const applyOperationalProfile = useWindowStore((state) => state.applyOperationalProfile);

  useEffect(() => {
    const release = acquireWindowSubscription();
    return release;
  }, []);

  useEffect(() => {
    void applyOperationalProfile(effectiveProfile, operationalState);
  }, [effectiveProfile, operationalState, applyOperationalProfile]);
}

import { useEffect } from "react";
import { useBackendStore } from "@/stores/useBackendStore";
import { useWindowStore } from "@/stores/useWindowStore";

/**
 * Fase 07.1 (item 10) — sincronização do Window Manager com o Resource
 * Management Engine durante todo o ciclo de vida do app desktop.
 *
 * A sincronização do perfil operacional efetivo e do estado crítico vivia
 * no hook da WindowsPage: quando o usuário saía da página, ela parava,
 * embora o Window Manager continuasse rodando. Este hook é montado no
 * `AppShell` (sempre presente), então as políticas de recursos — intervalo
 * de reconciliação e suspensão de descobertas opcionais em estado
 * CRÍTICO — são aplicadas mesmo fora da página Windows. A assinatura de
 * eventos continua sendo da WindowsPage (`useWindowManager`); este hook
 * só sincroniza o perfil.
 */
export function useWindowResourceSync(): void {
  const effectiveProfile = useBackendStore(
    (state) => state.resourcesStatus?.effective_profile ?? "Balanced",
  );
  const operationalState = useBackendStore(
    (state) => state.resourcesStatus?.operational_state ?? "NORMAL",
  );
  const applyOperationalProfile = useWindowStore((state) => state.applyOperationalProfile);

  useEffect(() => {
    void applyOperationalProfile(effectiveProfile, operationalState);
  }, [effectiveProfile, operationalState, applyOperationalProfile]);
}

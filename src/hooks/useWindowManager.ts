import { useEffect } from "react";
import { acquireWindowSubscription } from "@/stores/useWindowStore";

/**
 * Fase 07 — hook de integração da página de janelas.
 *
 * Adquire a assinatura única de eventos do Window Manager ao montar e a
 * libera ao desmontar (sem listener duplicado ao navegar entre páginas).
 *
 * Fase 07.1 (item 10): a sincronização do perfil operacional efetivo e do
 * estado crítico saiu daqui e foi para `useWindowResourceSync`, montado
 * no `AppShell` — ela é ativa durante todo o ciclo de vida do app, não
 * só enquanto a página Windows está aberta.
 */
export function useWindowManager(): void {
  useEffect(() => {
    const release = acquireWindowSubscription();
    return release;
  }, []);
}

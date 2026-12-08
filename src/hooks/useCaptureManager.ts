import { useEffect } from "react";
import { acquireCaptureSubscription } from "@/stores/useCaptureStore";

/**
 * Fase 08 — assinatura do Capture Manager.
 *
 * Assina os eventos `capture://*` ao montar e libera ao desmontar. Sem
 * polling: as atualizações chegam pelos eventos; a prévia é buscada sob
 * demanda pela página. A infraestrutura de assinatura é única (contagem de
 * assinantes na store), portanto montar/desmontar a página não duplica
 * listeners.
 */
export function useCaptureManager() {
  useEffect(() => acquireCaptureSubscription(), []);
}

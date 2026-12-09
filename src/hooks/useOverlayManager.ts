import { useCallback, useEffect, useMemo } from "react";
import { acquireOverlaySubscription, useOverlayStore } from "@/stores/useOverlayStore";
import type { OverlayConfig, OverlayMode, OverlayPositionRequest } from "@/types/overlay";

export interface OverlayManagerResult {
  /** Inicia uma sessão de overlay para a origem autorizada. */
  start: (windowId: string, config: OverlayConfig | null, authorized: boolean) => Promise<boolean>;
  /** Encerra a sessão e libera os recursos. */
  stop: () => Promise<boolean>;
  /** Exibe o overlay (revalida a autorização vigente antes). */
  show: () => Promise<boolean>;
  /** Oculta o overlay (ocultação manual — a recuperação não restaura). */
  hide: () => Promise<boolean>;
  /** Altera o modo (Informative/Interactive/Compact). */
  setMode: (mode: OverlayMode) => Promise<boolean>;
  /** Atualiza a configuração (validação estrita — fora dos limites é rejeitada). */
  updateConfig: (config: OverlayConfig) => Promise<boolean>;
  /** Altera o posicionamento (âncora/margem/deslocamento). */
  setPosition: (position: OverlayPositionRequest) => Promise<boolean>;
  /** Recarrega capabilities, status, configuração e snapshot. */
  refresh: () => Promise<void>;
}

/**
 * Fase 09 — orquestração do Overlay Manager.
 *
 * Assina os eventos `overlay://*` ao montar e libera ao desmontar (a
 * assinatura é única no módulo: navegar na janela principal preserva a
 * sessão). As ações delegam à store; o hook adiciona os guards de
 * geração — o resultado de um IPC antigo (de uma sessão já encerrada ou
 * substituída) nunca é aplicado — e o tratamento de erro estruturado
 * (retorno booleano + `error` na store, sem exceções vazando para a UI).
 *
 * O overlay consome apenas snapshots e metadados autorizados — nenhum
 * acesso a pixels; o Vision Manager permanece desabilitado e este hook
 * nunca o ativa.
 */
export function useOverlayManager(): OverlayManagerResult {
  useEffect(() => acquireOverlaySubscription(), []);

  const start = useCallback(
    async (
      windowId: string,
      config: OverlayConfig | null,
      authorized: boolean,
    ): Promise<boolean> => {
      const before = useOverlayStore.getState().session;
      try {
        await useOverlayStore.getState().startOverlay(windowId, config, authorized);
      } catch {
        return false;
      }
      // Guard de geração: se a sessão mudou durante o IPC (outro start
      // ou stop no meio), o resultado desta chamada não vale.
      const after = useOverlayStore.getState().session;
      if (before === null && after === null) return false;
      if (before !== null && after !== null && before.session_id !== after.session_id) {
        return false;
      }
      return useOverlayStore.getState().session !== null;
    },
    [],
  );

  const stop = useCallback(async (): Promise<boolean> => {
    const sessionBefore = useOverlayStore.getState().session;
    if (sessionBefore === null && useOverlayStore.getState().overlayState === "STOPPED") {
      return true;
    }
    try {
      await useOverlayStore.getState().stopOverlay();
    } catch {
      return false;
    }
    return useOverlayStore.getState().session === null;
  }, []);

  const show = useCallback(async (): Promise<boolean> => {
    const generationBefore = useOverlayStore.getState().session?.generation;
    const ok = await useOverlayStore.getState().showOverlay();
    if (!ok) return false;
    // Guard de geração: a sessão vigente após o IPC tem que ser a mesma
    // de antes — um show que voltou depois de uma troca de sessão é
    // descartado (a store já revalidou a autorização antes do IPC).
    const generationAfter = useOverlayStore.getState().session?.generation;
    return generationBefore === generationAfter && useOverlayStore.getState().visible;
  }, []);

  const hide = useCallback(async (): Promise<boolean> => {
    const ok = await useOverlayStore.getState().hideOverlay();
    if (!ok) return false;
    return !useOverlayStore.getState().visible;
  }, []);

  const setMode = useCallback(async (mode: OverlayMode): Promise<boolean> => {
    const generationBefore = useOverlayStore.getState().session?.generation;
    const ok = await useOverlayStore.getState().setMode(mode);
    if (!ok) return false;
    const state = useOverlayStore.getState();
    return state.session?.generation === generationBefore && state.interactionMode === mode;
  }, []);

  const updateConfig = useCallback(async (config: OverlayConfig): Promise<boolean> => {
    return useOverlayStore.getState().updateConfig(config);
  }, []);

  const setPosition = useCallback(async (position: OverlayPositionRequest): Promise<boolean> => {
    return useOverlayStore.getState().setPosition(position);
  }, []);

  const refresh = useCallback(async (): Promise<void> => {
    await useOverlayStore.getState().refreshAll();
  }, []);

  // Fase 09.1 (§18): o objeto retornado é memoizado — antes, um novo
  // literal a cada render fazia o `useEffect [manager]` da
  // FloatingOverlayPage disparar `refresh()` em loop (4 IPCs por ciclo).
  // Todos os callbacks acima já são estáveis (`useCallback` com `[]`).
  return useMemo(
    () => ({ start, stop, show, hide, setMode, updateConfig, setPosition, refresh }),
    [start, stop, show, hide, setMode, updateConfig, setPosition, refresh],
  );
}

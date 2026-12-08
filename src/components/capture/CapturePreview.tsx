import { useEffect, useRef } from "react";
import { captureService } from "@/services/captureService";
import { useCaptureStore } from "@/stores/useCaptureStore";

/**
 * Fase 08.1 — prévia nítida da captura.
 *
 * O quadro chega como bytes BGRA8 binários (sem Base64/JSON), já reduzido
 * a no máximo 640×360 pelo Rust com média por área (preserva texto). O
 * canvas usa a resolução nativa do quadro — sem upscale — e
 * `imageSmoothingEnabled = false`, para nenhum pixel ser borrado pelo
 * navegador. Uma única requisição pendente por vez: o tick de 100 ms é
 * pulado enquanto houver uma em voo. Antes de desenhar, sessão, sequência
 * e geração são validadas de novo aqui (a store já descarta, mas o desenho
 * é a última barreira): nunca se desenha sequência anterior à última
 * apresentada, nem quadro de outra sessão ou geração.
 */
export function CapturePreview() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const captureState = useCaptureStore((s) => s.captureState);
  const previewMeta = useCaptureStore((s) => s.previewMeta);
  const previewDimensions = useCaptureStore((s) => s.previewDimensions);
  const error = useCaptureStore((s) => s.error);
  /** Uma única requisição de prévia em voo por vez. */
  const inFlightRef = useRef(false);
  /** Sequência do último quadro desenhado (nunca se volta atrás). */
  const lastDrawnSequenceRef = useRef(0);
  /** Sessão do último quadro desenhado (troca de sessão reinicia a ordem). */
  const lastDrawnSessionRef = useRef<string | null>(null);
  /** Maior geração de configuração já desenhada (quadro de geração menor é velho). */
  const lastDrawnConfigGenerationRef = useRef(0);

  useEffect(() => {
    // Nó do canvas desta montagem: o cleanup usa esta cópia (a ref pode já
    // ter mudado quando ele roda).
    const effectCanvas = canvasRef.current;
    if (captureState !== "CAPTURING") {
      // Pausa ou fim de sessão: limpa o canvas e o rastreamento local, para
      // nenhum quadro antigo reaparecer quando a captura voltar.
      if (effectCanvas) {
        const ctx = effectCanvas.getContext("2d");
        ctx?.clearRect(0, 0, effectCanvas.width, effectCanvas.height);
      }
      lastDrawnSequenceRef.current = 0;
      lastDrawnSessionRef.current = null;
      lastDrawnConfigGenerationRef.current = 0;
      return;
    }
    let cancelled = false;
    const offscreen = document.createElement("canvas");
    const id = window.setInterval(() => {
      // Requisição em voo: pula o tick em vez de empilhar outra.
      if (cancelled || inFlightRef.current) return;
      inFlightRef.current = true;
      void (async () => {
        try {
          if (cancelled) return;
          const frame = await useCaptureStore.getState().requestPreviewFrame();
          if (!frame || cancelled) return;
          const session = useCaptureStore.getState().session;
          // Validação final antes de desenhar (a store já descarta, mas o
          // desenho nunca confia só nela).
          if (!session || frame.metadata.session_id !== session.session_id) return;
          // Geração da sessão identifica a sessão (comparar a geração de
          // configuração com `session.generation` é errado: as duas
          // contagens são independentes). A geração de configuração só
          // avança: quadro de geração menor que a maior já desenhada é
          // de uma configuração anterior — descarta.
          if (frame.metadata.session_generation !== session.generation) return;
          if (frame.metadata.config_generation < lastDrawnConfigGenerationRef.current) return;
          if (frame.metadata.session_id !== lastDrawnSessionRef.current) {
            lastDrawnSessionRef.current = frame.metadata.session_id;
            lastDrawnSequenceRef.current = 0;
            lastDrawnConfigGenerationRef.current = 0;
          }
          if (frame.metadata.sequence <= lastDrawnSequenceRef.current) return;
          const canvas = canvasRef.current;
          if (!canvas) return;
          const { width, height, bytes } = frame;
          if (offscreen.width !== width || offscreen.height !== height) {
            offscreen.width = width;
            offscreen.height = height;
          }
          const offCtx = offscreen.getContext("2d");
          if (!offCtx) return;
          const rgba = new Uint8ClampedArray(width * height * 4);
          for (let i = 0; i < width * height; i++) {
            const o = i * 4;
            rgba[o] = bytes[o + 2] ?? 0;
            rgba[o + 1] = bytes[o + 1] ?? 0;
            rgba[o + 2] = bytes[o] ?? 0;
            rgba[o + 3] = bytes[o + 3] ?? 255;
          }
          offCtx.putImageData(new ImageData(rgba, width, height), 0, 0);

          // Resolução nativa do quadro, sem upscale e sem suavização: cada
          // pixel do quadro é um pixel do canvas (nitidez máxima).
          if (canvas.width !== width || canvas.height !== height) {
            canvas.width = width;
            canvas.height = height;
          }
          const ctx = canvas.getContext("2d");
          if (!ctx) return;
          ctx.imageSmoothingEnabled = false;
          ctx.clearRect(0, 0, width, height);
          ctx.drawImage(offscreen, 0, 0);
          lastDrawnSequenceRef.current = frame.metadata.sequence;
          lastDrawnConfigGenerationRef.current = frame.metadata.config_generation;
          // Confirma a apresentação ao Rust (métricas de `presented_frames`
          // e latência fim a fim). A confirmação leva a identidade
          // completa do quadro (sessão, gerações e sequência, vindas do
          // cabeçalho binário) para o Rust só contar quadros efetivamente
          // servidos e ainda não contabilizados (Fase 08.3, item 13).
          // Erro aqui nunca quebra a UI.
          void captureService
            .notePreviewPresented({
              sequence: frame.metadata.sequence,
              session_id: frame.metadata.session_id,
              session_generation: frame.metadata.session_generation,
              config_generation: frame.metadata.config_generation,
            })
            .catch(() => {});
        } finally {
          inFlightRef.current = false;
        }
      })();
    }, 100);
    return () => {
      cancelled = true;
      window.clearInterval(id);
      // Desmontagem: limpa o canvas e a prévia local.
      if (effectCanvas) {
        const ctx = effectCanvas.getContext("2d");
        ctx?.clearRect(0, 0, effectCanvas.width, effectCanvas.height);
      }
      lastDrawnSequenceRef.current = 0;
      lastDrawnSessionRef.current = null;
      lastDrawnConfigGenerationRef.current = 0;
      useCaptureStore.getState().clearPreview();
    };
  }, [captureState]);

  const hasPreview =
    captureState === "CAPTURING" && previewMeta !== null && previewDimensions !== null;

  return (
    <div>
      <div className="preview-toolbar">
        <span>
          {hasPreview
            ? `Prévia ${previewDimensions.width}×${previewDimensions.height} · quadro #${previewMeta.sequence} · row pitch ${previewDimensions.row_pitch}`
            : "Sem prévia"}
        </span>
        <span>{captureState}</span>
      </div>
      {hasPreview ? (
        <div className="w-full aspect-video bg-background flex items-center justify-center overflow-hidden">
          <canvas
            ref={canvasRef}
            className="max-w-full max-h-full object-contain"
            aria-label="Prévia da janela capturada"
          />
        </div>
      ) : (
        <div className="w-full aspect-video bg-background flex items-center justify-center text-sm text-muted-foreground">
          {captureState === "CAPTURING"
            ? "Aguardando o primeiro quadro…"
            : "Nenhuma captura em andamento."}
        </div>
      )}
      {error && <p className="mt-2 text-xs text-rose-400">{error}</p>}
    </div>
  );
}

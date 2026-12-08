import { useEffect, useRef } from "react";
import { useCaptureStore } from "@/stores/useCaptureStore";

/**
 * Fase 08 — prévia visual da captura (item 22).
 *
 * A prévia é buscada sob demanda por `requestPreviewFrame` (no máximo 10
 * FPS no nativo) e desenhada imperativamente no `<canvas>`: os bytes
 * BGRA8 nunca passam por estado React. O loop só existe enquanto o estado
 * é CAPTURING e é destruído ao sair dele. A conversão BGRA8 → RGBA8 é
 * feita aqui, pixel a pixel, na prévia já reduzida (máx. 320×180).
 */
export function CapturePreview() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const captureState = useCaptureStore((s) => s.captureState);
  const previewMeta = useCaptureStore((s) => s.previewMeta);
  const error = useCaptureStore((s) => s.error);

  useEffect(() => {
    if (captureState !== "CAPTURING") return;
    let cancelled = false;
    const id = window.setInterval(() => {
      void (async () => {
        if (cancelled) return;
        const frame = await useCaptureStore.getState().requestPreviewFrame();
        if (!frame || cancelled) return;
        const canvas = canvasRef.current;
        if (!canvas) return;
        const { width, height, bytes } = frame;
        if (canvas.width !== width || canvas.height !== height) {
          canvas.width = width;
          canvas.height = height;
        }
        const ctx = canvas.getContext("2d");
        if (!ctx) return;
        const rgba = new Uint8ClampedArray(width * height * 4);
        for (let i = 0; i < width * height; i++) {
          const o = i * 4;
          rgba[o] = bytes[o + 2] ?? 0;
          rgba[o + 1] = bytes[o + 1] ?? 0;
          rgba[o + 2] = bytes[o] ?? 0;
          rgba[o + 3] = bytes[o + 3] ?? 255;
        }
        ctx.putImageData(new ImageData(rgba, width, height), 0, 0);
      })();
    }, 100);
    return () => {
      cancelled = true;
      window.clearInterval(id);
    };
  }, [captureState]);

  const hasPreview = captureState === "CAPTURING" && previewMeta !== null;

  return (
    <div>
      <div className="preview-toolbar">
        <span>
          {hasPreview
            ? `Prévia ${previewMeta.width}×${previewMeta.height} · quadro #${previewMeta.sequence} · row pitch ${previewMeta.row_pitch}`
            : "Sem prévia"}
        </span>
        <span>{captureState}</span>
      </div>
      {hasPreview ? (
        <canvas
          ref={canvasRef}
          className="w-full aspect-video bg-background"
          aria-label="Prévia da janela capturada"
        />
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

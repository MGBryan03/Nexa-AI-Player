import { useEffect, useRef } from "react";
import { useCaptureStore } from "@/stores/useCaptureStore";

export function CapturePreview() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const captureState = useCaptureStore((s) => s.captureState);
  const previewMeta = useCaptureStore((s) => s.previewMeta);
  const error = useCaptureStore((s) => s.error);

  useEffect(() => {
    if (captureState !== "CAPTURING") return;
    let cancelled = false;
    const offscreen = document.createElement("canvas");
    const id = window.setInterval(() => {
      void (async () => {
        if (cancelled) return;
        const frame = await useCaptureStore.getState().requestPreviewFrame();
        if (!frame || cancelled) return;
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

        const targetW = width * 2;
        const targetH = height * 2;
        if (canvas.width !== targetW || canvas.height !== targetH) {
          canvas.width = targetW;
          canvas.height = targetH;
        }
        const ctx = canvas.getContext("2d");
        if (!ctx) return;
        ctx.imageSmoothingEnabled = true;
        ctx.imageSmoothingQuality = "high";
        ctx.clearRect(0, 0, targetW, targetH);
        ctx.drawImage(offscreen, 0, 0, targetW, targetH);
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

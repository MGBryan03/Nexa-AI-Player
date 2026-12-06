import { describe, expect, it } from "vitest";
import { envelopeSchema, localEndpointSchema, telemetrySchema } from "./contracts";
import { detectEnvironment } from "@/desktop/environment";
describe("Contratos locais", () => {
  it("permite somente comunicação no próprio computador", () => {
    expect(localEndpointSchema.safeParse("http://127.0.0.1:8000").success).toBe(true);
    expect(localEndpointSchema.safeParse("https://example.com").success).toBe(false);
    expect(localEndpointSchema.safeParse("http://192.168.1.10:8000").success).toBe(false);
    expect(localEndpointSchema.safeParse("http://[::1]:8000").success).toBe(true);
  });
  it("valida o envelope versionado", () =>
    expect(envelopeSchema.safeParse({ version: 2, type: "unsafe", payload: {} }).success).toBe(
      false,
    ));
  it("permite métricas ausentes sem inventar números", () =>
    expect(
      telemetrySchema.parse({
        cpuPercent: null,
        gpuPercent: null,
        ramMb: null,
        vramMb: null,
        captureFps: null,
        inferenceMs: null,
        queueLength: 0,
        droppedFrames: 0,
      }).captureFps,
    ).toBeNull());
  it("ambiente web não anuncia captura nativa", () => {
    expect(detectEnvironment().environment).toBe("web");
    expect(detectEnvironment().capabilities.nativeCapture).toBe(false);
  });
});

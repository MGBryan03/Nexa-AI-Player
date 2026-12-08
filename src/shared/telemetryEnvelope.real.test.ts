import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { TelemetryPacketSchema } from "@/shared/backendBridge";

/**
 * Regressão v0.8.2: o envelope abaixo foi gerado pelos modelos Pydantic
 * reais do backend Python (`SystemMetricsResponse`,
 * `HardwareMetricsResponse`, `ResourceStreamSummary` com orçamento e
 * agendador) — é exatamente o quadro que o WebSocket `/ws/telemetry`
 * envia. Se o parse falhar, o frontend descarta o pacote em silêncio
 * (`subscribeBackendEvents`), a telemetria de recursos nunca chega e a
 * Central de captura ficava bloqueada como "backend indisponível".
 */
describe("envelope real do backend Python", () => {
  it("faz parse do envelope com `resources` (orçamento + agendador)", () => {
    const raw = JSON.parse(
      readFileSync("src/shared/__fixtures__/telemetry-envelope.json", "utf-8"),
    ) as unknown;
    const res = TelemetryPacketSchema.safeParse(raw);
    if (!res.success) {
      console.log(JSON.stringify(res.error.issues, null, 2));
    }
    expect(res.success).toBe(true);
    expect(res.data?.resources?.operational_state).toBe("NORMAL");
    expect(res.data?.resources?.is_stale).toBe(false);
  });
});

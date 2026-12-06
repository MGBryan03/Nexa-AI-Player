import { describe, expect, it } from "vitest";
import { profiles, performanceSchema } from "./performance";
import { useAppStore } from "@/stores/app-store";
describe("Perfis de processamento", () => {
  it("econômico tem meta de 15 FPS", () => expect(profiles.economico.captureFps).toBe(15));
  it("econômico usa inferência 416 × 416", () =>
    expect([profiles.economico.inferenceWidth, profiles.economico.inferenceHeight]).toEqual([
      416, 416,
    ]));
  it("econômico reduz efeitos visuais", () => expect(profiles.economico.reducedEffects).toBe(true));
  it("econômico tem menor frequência de telemetria", () =>
    expect(profiles.economico.telemetryHz).toBeLessThan(profiles.equilibrado.telemetryHz));
  it("equilibrado tem meta de 30 FPS", () => expect(profiles.equilibrado.captureFps).toBe(30));
  it("equilibrado usa inferência 640 × 640", () =>
    expect([profiles.equilibrado.inferenceWidth, profiles.equilibrado.inferenceHeight]).toEqual([
      640, 640,
    ]));
  it("equilibrado usa processamento adaptativo", () =>
    expect(profiles.equilibrado.adaptive).toBe(true));
  it("equilibrado é o perfil inicial", () =>
    expect(useAppStore.getState().config.profile).toBe("equilibrado"));
  it("desempenho tem meta experimental de 60 FPS", () =>
    expect(profiles.desempenho.captureFps).toBe(60));
  it("desempenho permite resolução configurável", () =>
    expect(
      performanceSchema.parse({ ...profiles.desempenho, inferenceWidth: 800, inferenceHeight: 800 })
        .inferenceWidth,
    ).toBe(800));
  it("desempenho prefere GPU quando disponível", () =>
    expect(profiles.desempenho.preferGpu).toBe(true));
  it("desempenho tem telemetria mais frequente", () =>
    expect(profiles.desempenho.telemetryHz).toBeGreaterThan(profiles.equilibrado.telemetryHz));
  it("rejeita configuração fora dos limites", () =>
    expect(performanceSchema.safeParse({ ...profiles.equilibrado, captureFps: 900 }).success).toBe(
      false,
    ));
});

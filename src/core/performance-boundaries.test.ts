import { describe, expect, it } from "vitest";
import { performanceSchema, profiles } from "./performance";
describe("Limites dos parâmetros existentes", () => {
  for (const [field, min, max, integer] of [
    ["captureFps", 1, 60, true],
    ["inferenceWidth", 128, 1920, true],
    ["inferenceHeight", 128, 1920, true],
    ["telemetryHz", 0.2, 10, false],
    ["ramLimitMb", 512, 4096, true],
    ["maxQueuedFrames", 1, 4, true],
  ] as const)
    it(`valida mínimo, máximo e tipos de ${field}`, () => {
      const parse = (value: unknown) =>
        performanceSchema.safeParse({ ...profiles.equilibrado, [field]: value }).success;
      expect(parse(min)).toBe(true);
      expect(parse(max)).toBe(true);
      for (const value of [min - 1, max + 1, "1", null, NaN, Infinity])
        expect(parse(value)).toBe(false);
      if (integer) expect(parse(min + 0.5)).toBe(false);
    });
});

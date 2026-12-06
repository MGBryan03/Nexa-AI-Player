import { describe, expect, it } from "vitest";
import { z } from "zod";
import { registrySchema } from "./registry-schema";
import { writeLocal } from "@/services/local-storage";
import { modelImportSchema } from "@/models/registry";

describe("Limites compartilhados de persistência", () => {
  it("aceita 1000 registros e rejeita 1001 sem descartá-los", () => {
    const schema = registrySchema(z.object({ id: z.string() }));
    const items = Array.from({ length: 1000 }, (_, i) => ({ id: `${i}` }));
    expect(schema.safeParse(items).success).toBe(true);
    expect(schema.safeParse([...items, { id: "1000" }]).success).toBe(false);
  });
  it("rejeita arquivos de modelos com identificadores duplicados", () => {
    const model = {
      id: "a",
      name: "Modelo",
      version: "1",
      format: "onnx",
      description: "",
      accuracy: null,
    };
    expect(modelImportSchema.safeParse({ version: 1, models: [model] }).success).toBe(true);
    expect(modelImportSchema.safeParse({ version: 1, models: [model, model] }).success).toBe(false);
  });
  it("aceita 100 modelos por importação e rejeita 101", () => {
    const models = Array.from({ length: 101 }, (_, i) => ({
      id: `${i}`,
      name: "Modelo",
      version: "1",
      format: "onnx",
      description: "",
      accuracy: null,
    }));
    expect(modelImportSchema.safeParse({ version: 1, models: models.slice(0, 100) }).success).toBe(
      true,
    );
    expect(modelImportSchema.safeParse({ version: 1, models }).success).toBe(false);
  });
  it("limita gravações web a 1048576 bytes, incluindo UTF-8", async () => {
    const key = "audit-limit";
    await writeLocal(key, "a".repeat(1048574));
    expect(localStorage.getItem(`nexa:${key}`)?.length).toBe(1048576);
    await expect(writeLocal(key, "a".repeat(1048575))).rejects.toThrow("1 MB");
    await expect(writeLocal(key, "á".repeat(524288))).rejects.toThrow("1 MB");
    localStorage.removeItem(`nexa:${key}`);
  });
});

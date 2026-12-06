import { z } from "zod";
import { registrySchema } from "@/shared/registry-schema";
export const modelSchema = z.object({
  id: z.string().min(1),
  name: z.string().trim().min(2).max(80),
  version: z.string().trim().min(1).max(30),
  format: z.enum(["onnx", "pytorch"]),
  description: z.string().max(500),
  accuracy: z.number().min(0).max(1).nullable(),
});
export const modelImportSchema = z.object({
  version: z.literal(1),
  models: registrySchema(modelSchema).refine(
    (items) => items.length <= 100,
    "Importe no máximo 100 modelos por arquivo.",
  ),
});

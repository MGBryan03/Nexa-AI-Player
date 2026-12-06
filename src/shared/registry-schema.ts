import { z } from "zod";

// Match the existing native boundary instead of allowing unbounded web registries.
export const MAX_REGISTRY_ITEMS = 1000;
export const MAX_STORAGE_BYTES = 1024 * 1024;

export function registrySchema<T>(schema: z.ZodType<T>) {
  return z
    .array(schema)
    .max(MAX_REGISTRY_ITEMS, "Limite de 1000 registros por catálogo.")
    .refine((items) => {
      const ids = items.map((item) =>
        typeof item === "object" && item !== null && "id" in item ? item.id : item,
      );
      return new Set(ids).size === ids.length;
    }, "Identificadores duplicados no catálogo.");
}

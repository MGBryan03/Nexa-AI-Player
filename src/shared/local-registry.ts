import { useEffect, useRef, useState } from "react";
import { z } from "zod";
import { useAppStore } from "@/stores/app-store";
import { readLocal, writeLocal } from "@/services/local-storage";
import { registrySchema } from "./registry-schema";
export function useLocalRegistry<T>(key: string, schema: z.ZodType<T>) {
  const hydrated = useAppStore((s) => s.hydrated);
  const [items, setItems] = useState<T[]>([]);
  const [ready, setReady] = useState(false);
  const current = useRef<T[]>([]);
  const queue = useRef<Promise<void>>(Promise.resolve());
  useEffect(() => {
    if (!hydrated) return;
    const data = registrySchema(schema).safeParse(readLocal(key));
    current.current = data.success ? data.data : [];
    setItems(current.current);
    setReady(true);
  }, [key, schema, hydrated]);
  const save = (next: T[] | ((items: T[]) => T[])): Promise<void> => {
    if (!ready) return Promise.reject(new Error("Armazenamento ainda não inicializado."));
    const operation = queue.current.then(async () => {
      const parsed = registrySchema(schema).parse(
        typeof next === "function" ? next(current.current) : next,
      );
      await writeLocal(key, parsed);
      current.current = parsed;
      setItems(parsed);
    });
    queue.current = operation.catch(() => {});
    return operation;
  };
  return { items, save, ready };
}

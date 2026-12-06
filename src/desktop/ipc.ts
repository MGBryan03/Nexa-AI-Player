import { z } from "zod";
import { MAX_STORAGE_BYTES } from "@/shared/registry-schema";
import { detectEnvironment } from "./environment";
import {
  NativeError,
  nativeErrorSchema,
  diagnosticsSchema,
  storageSnapshotSchema,
  storageKeySchema,
  ackSchema,
  windowPreferenceSchema,
  windowActionSchema,
  type StorageKey,
} from "./contracts";

export async function invokeValidated<T>(
  command: string,
  schema: z.ZodType<T>,
  args?: Record<string, unknown>,
): Promise<T> {
  if (detectEnvironment().environment !== "tauri")
    throw new NativeError("UNAVAILABLE", "Função nativa indisponível no navegador.");
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    let timer: ReturnType<typeof setTimeout> | undefined;
    const response: unknown = await Promise.race([
      invoke(command, args),
      new Promise<never>((_, reject) => {
        timer = setTimeout(
          () =>
            reject(new NativeError("IPC", "O aplicativo desktop não respondeu em 10 segundos.")),
          10000,
        );
      }),
    ]).finally(() => {
      if (timer !== undefined) clearTimeout(timer);
    });
    const result = schema.safeParse(response);
    if (!result.success)
      throw new NativeError(
        "INVALID_RESPONSE",
        "O aplicativo retornou uma resposta nativa inválida.",
      );
    return result.data;
  } catch (error) {
    if (error instanceof NativeError) throw error;
    const parsed = nativeErrorSchema.safeParse(error);
    throw new NativeError(
      parsed.success ? parsed.data.code : "IPC",
      parsed.success ? parsed.data.message : "Não foi possível comunicar com o aplicativo desktop.",
    );
  }
}
export const desktopIpc = {
  diagnostics: () => invokeValidated("desktop_diagnostics", diagnosticsSchema),
  readStorage: () => invokeValidated("storage_read_all", storageSnapshotSchema),
  writeStorage: (key: StorageKey, value: unknown) => {
    const validKey = storageKeySchema.parse(key);
    const serialized = JSON.stringify(value);
    if (!serialized || new TextEncoder().encode(serialized).length > MAX_STORAGE_BYTES)
      throw new NativeError("INVALID_ARGUMENT", "Registro maior que 1 MB.");
    return invokeValidated("storage_write", ackSchema, { key: validKey, value });
  },
  rememberWindow: (remember: boolean) =>
    invokeValidated(
      "set_window_preferences",
      ackSchema,
      windowPreferenceSchema.parse({ remember }),
    ),
  windowAction: (action: z.infer<typeof windowActionSchema>) =>
    invokeValidated("window_action", ackSchema, { action: windowActionSchema.parse(action) }),
};

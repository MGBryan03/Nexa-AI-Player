import { detectEnvironment } from "@/desktop/environment";
import { readNativeStorage, writeNativeStorage } from "@/desktop/storage";
import { MAX_STORAGE_BYTES } from "@/shared/registry-schema";
export function readLocal(key: string): unknown {
  if (detectEnvironment().environment === "tauri") return readNativeStorage(key);
  try {
    const raw = localStorage.getItem(`nexa:${key}`);
    return raw && new TextEncoder().encode(raw).length <= MAX_STORAGE_BYTES
      ? JSON.parse(raw)
      : null;
  } catch {
    return null;
  }
}
export async function writeLocal(key: string, value: unknown): Promise<void> {
  const serialized = JSON.stringify(value);
  if (!serialized || new TextEncoder().encode(serialized).length > MAX_STORAGE_BYTES)
    throw new Error("Registro maior que 1 MB.");
  if (detectEnvironment().environment === "tauri") {
    await writeNativeStorage(key, value);
    return;
  }
  localStorage.setItem(`nexa:${key}`, serialized);
}
export function downloadJson(name: string, value: unknown): void {
  const url = URL.createObjectURL(
    new Blob([JSON.stringify(value, null, 2)], { type: "application/json" }),
  );
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

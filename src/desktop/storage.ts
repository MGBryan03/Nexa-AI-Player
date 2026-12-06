import { desktopIpc } from "./ipc";
import { storageKeySchema } from "./contracts";
import { NativeError } from "./contracts";
let snapshot: Record<string, unknown> | null = null;
let initialization: Promise<void> | null = null;
let queue: Promise<void> = Promise.resolve();
let activeWrites = 0;
let writeFailure: unknown;
export function initializeNativeStorage(): Promise<void> {
  if (!initialization)
    initialization = desktopIpc
      .readStorage()
      .then((data) => {
        snapshot = data;
      })
      .catch((error: unknown) => {
        initialization = null;
        throw error;
      });
  return initialization;
}
export function readNativeStorage(key: string): unknown {
  const validKey = storageKeySchema.parse(key);
  if (!snapshot)
    throw new NativeError("UNAVAILABLE", "Armazenamento desktop ainda não inicializado.");
  return snapshot[validKey] ?? null;
}
export function writeNativeStorage(key: string, value: unknown): Promise<void> {
  const validKey = storageKeySchema.parse(key);
  if (!snapshot)
    return Promise.reject(new NativeError("UNAVAILABLE", "Armazenamento desktop indisponível."));
  activeWrites += 1;
  const operation = queue.then(async () => {
    await desktopIpc.writeStorage(validKey, value);
    if (snapshot) snapshot[validKey] = value;
  });
  queue = operation.catch((error: unknown) => {
    writeFailure = error;
  });
  return operation.finally(() => {
    activeWrites -= 1;
  });
}
export async function flushNativeWrites(): Promise<void> {
  await queue;
  if (writeFailure !== undefined) {
    const error = writeFailure;
    writeFailure = undefined;
    throw error;
  }
}
export function pendingNativeWrites(): number {
  return activeWrites;
}

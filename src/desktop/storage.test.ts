import { describe, expect, it, vi } from "vitest";
const { read, write } = vi.hoisted(() => ({ read: vi.fn(), write: vi.fn() }));
vi.mock("./ipc", () => ({ desktopIpc: { readStorage: read, writeStorage: write } }));
import {
  initializeNativeStorage,
  readNativeStorage,
  writeNativeStorage,
  flushNativeWrites,
} from "./storage";
describe("Persistência nativa confirmada", () => {
  it("não anuncia persistência enquanto IPC não confirmar", async () => {
    read.mockResolvedValue({ agents: [] });
    await initializeNativeStorage();
    let finish: (() => void) | null = null;
    write.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    const pending = writeNativeStorage("agents", [{ id: "a" }]);
    await Promise.resolve();
    expect(readNativeStorage("agents")).toEqual([]);
    const resolve = finish as (() => void) | null;
    if (!resolve) throw new Error("Gravação não foi iniciada");
    resolve();
    await pending;
    await flushNativeWrites();
    expect(readNativeStorage("agents")).toEqual([{ id: "a" }]);
  });
  it("falha de disco não é substituída silenciosamente por localStorage", async () => {
    write.mockRejectedValue(new Error("Disk full"));
    await expect(writeNativeStorage("agents", [])).rejects.toThrow("Disk full");
    expect(readNativeStorage("agents")).toEqual([{ id: "a" }]);
    await expect(flushNativeWrites()).rejects.toThrow("Disk full");
    await expect(flushNativeWrites()).resolves.toBeUndefined();
  });
});

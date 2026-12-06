import { describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/app-store";

const mocks = vi.hoisted(() => ({ flush: vi.fn(), listen: vi.fn(), action: vi.fn() }));
vi.mock("./storage", () => ({
  initializeNativeStorage: vi.fn().mockResolvedValue(undefined),
  flushNativeWrites: mocks.flush,
}));
vi.mock("./ipc", () => ({ desktopIpc: { windowAction: mocks.action } }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ onCloseRequested: mocks.listen }),
}));
import { initializeDesktop } from "./lifecycle";

describe("Encerramento sem sucesso simulado", () => {
  it("instala um único listener e não fecha se a fila de gravação falhar", async () => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
    try {
      await Promise.all([initializeDesktop(), initializeDesktop()]);
      expect(mocks.listen).toHaveBeenCalledTimes(1);
      const handler = mocks.listen.mock.calls[0]?.[0] as
        ((event: { preventDefault(): void }) => Promise<void>) | undefined;
      if (!handler) throw new Error("Listener não registrado");
      mocks.flush.mockRejectedValueOnce(new Error("Disk full"));
      const preventDefault = vi.fn();
      await handler({ preventDefault });
      expect(preventDefault).toHaveBeenCalledOnce();
      expect(useAppStore.getState().emergency).toBe(true);
      expect(mocks.action).not.toHaveBeenCalled();
      mocks.flush.mockResolvedValueOnce(undefined);
      await handler({ preventDefault });
      expect(mocks.action).toHaveBeenCalledWith("close");
    } finally {
      Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    }
  });
});

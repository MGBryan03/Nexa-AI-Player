import { detectEnvironment } from "./environment";
import { initializeNativeStorage, flushNativeWrites } from "./storage";
import { desktopIpc } from "./ipc";
import { useAppStore } from "@/stores/app-store";
let setup: Promise<void> | null = null;
export function initializeDesktop(): Promise<void> {
  if (detectEnvironment().environment !== "tauri") return Promise.resolve();
  if (!setup)
    setup = initializeNativeStorage()
      .then(async () => {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        await getCurrentWindow().onCloseRequested(async (event) => {
          event.preventDefault();
          useAppStore.getState().emergencyStop();
          try {
            await flushNativeWrites();
            await desktopIpc.windowAction("close");
          } catch {
            useAppStore
              .getState()
              .log(
                "Encerramento não concluído: comunicação nativa indisponível.",
                "ERROR",
                "desktop",
              );
          }
        });
        useAppStore
          .getState()
          .log(
            "Armazenamento nativo inicializado. Nenhum agente foi executado.",
            "INFO",
            "desktop",
          );
      })
      .catch((error: unknown) => {
        setup = null;
        throw error;
      });
  return setup;
}

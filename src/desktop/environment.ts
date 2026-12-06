import type { DesktopBridge } from "@/types/contracts";
export function detectEnvironment(): DesktopBridge {
  const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  return {
    environment: isTauri ? "tauri" : "web",
    capabilities: { nativeCapture: false, processControl: false, sqlite: false },
  };
}

export function runtimeMode(): "development" | "production" {
  return import.meta.env.DEV ? "development" : "production";
}

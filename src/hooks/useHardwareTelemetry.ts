import { useEffect } from "react";
import { useBackendStore } from "@/stores/useBackendStore";

export function useHardwareTelemetry(enabled = true) {
  const connectionState = useBackendStore((state) => state.snapshot.state);
  const info = useBackendStore((state) => state.hardwareInfo);
  const metrics = useBackendStore((state) => state.hardwareMetrics);
  const capabilities = useBackendStore((state) => state.hardwareCapabilities);
  const loading = useBackendStore((state) => state.hardwareLoading);
  const refreshing = useBackendStore((state) => state.hardwareRefreshing);
  const error = useBackendStore((state) => state.hardwareError);
  const refreshHardwareStatic = useBackendStore((state) => state.refreshHardwareStatic);
  const reloadAll = useBackendStore((state) => state.reloadHardwareInventory);

  useEffect(() => {
    if (!enabled || connectionState !== "CONNECTED") return;
    if (!info && !loading) {
      void refreshHardwareStatic();
    }
  }, [enabled, connectionState, info, loading, refreshHardwareStatic]);

  return {
    info,
    metrics,
    capabilities,
    loading,
    refreshing,
    error,
    reloadAll,
  };
}
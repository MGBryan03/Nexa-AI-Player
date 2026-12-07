import { useCallback, useEffect, useState } from "react";
import { hardwareService } from "@/services/hardwareService";
import {
  HardwareCapabilitiesResponse,
  HardwareInfoResponse,
  HardwareMetricsResponse,
} from "@/services/hardwareTypes";

export function useHardwareTelemetry(enabled = true, pollIntervalMs = 2000) {
  const [info, setInfo] = useState<HardwareInfoResponse | null>(null);
  const [metrics, setMetrics] = useState<HardwareMetricsResponse | null>(null);
  const [capabilities, setCapabilities] = useState<HardwareCapabilitiesResponse | null>(null);
  const [loading, setLoading] = useState<boolean>(true);
  const [refreshing, setRefreshing] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);

  const loadStatic = useCallback(async () => {
    const [infoData, capsData] = await Promise.all([
      hardwareService.getInfo(),
      hardwareService.getCapabilities(),
    ]);
    setInfo(infoData);
    setCapabilities(capsData);
  }, []);

  const loadDynamic = useCallback(async () => {
    const metricsData = await hardwareService.getMetrics();
    setMetrics(metricsData);
  }, []);

  const reloadAll = useCallback(async () => {
    try {
      setRefreshing(true);
      const refreshedInfo = await hardwareService.refreshInventory();
      setInfo(refreshedInfo);
      const [capsData, metricsData] = await Promise.all([
        hardwareService.getCapabilities(),
        hardwareService.getMetrics(),
      ]);
      setCapabilities(capsData);
      setMetrics(metricsData);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Falha ao atualizar inventario de hardware local.");
    } finally {
      setRefreshing(false);
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!enabled) return;
    let active = true;

    (async () => {
      try {
        await Promise.all([loadStatic(), loadDynamic()]);
        if (active) setError(null);
      } catch (err) {
        if (active) {
          setError(err instanceof Error ? err.message : "Falha ao carregar telemetria de hardware.");
        }
      } finally {
        if (active) setLoading(false);
      }
    })();

    const timer = window.setInterval(async () => {
      try {
        await loadDynamic();
        if (active) setError(null);
      } catch {
        // Falha transitoria sera refletida no proximo ciclo ou pelo status do backend
      }
    }, pollIntervalMs);

    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [enabled, loadDynamic, loadStatic, pollIntervalMs]);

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
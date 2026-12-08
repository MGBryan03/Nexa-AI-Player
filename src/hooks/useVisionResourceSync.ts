import { useEffect, useRef } from "react";
import { visionService } from "@/services/visionService";
import { useBackendStore } from "@/stores/useBackendStore";
import { useVisionStore } from "@/stores/useVisionStore";
import type { ResourcePressure } from "@/types/capture";

export function useVisionResourceSync(): void {
  const resourcesStatus = useBackendStore((state) => state.resourcesStatus);
  const backendStale = useBackendStore((state) => state.isResourcesStale());
  const applyResourceState = useVisionStore((state) => state.applyResourceState);
  const lastApplied = useRef<ResourcePressure | null>(null);
  const lastReportedUnavailable = useRef<boolean | null>(null);

  useEffect(() => {
    const unavailable = resourcesStatus === null || backendStale;
    if (unavailable) {
      if (lastReportedUnavailable.current !== true) {
        lastReportedUnavailable.current = true;
        lastApplied.current = null;
        void visionService.reportBackendUnavailable(true).catch(() => {});
      }
      return;
    }

    if (lastReportedUnavailable.current !== false) {
      lastReportedUnavailable.current = false;
      void visionService.reportBackendUnavailable(false).catch(() => {});
    }

    const desired = resourcesStatus.operational_state;
    if (desired === lastApplied.current) return;

    let cancelled = false;
    void applyResourceState(desired).then((ok) => {
      if (!cancelled && ok) {
        lastApplied.current = desired;
      }
    });

    return () => {
      cancelled = true;
    };
  }, [resourcesStatus, backendStale, applyResourceState]);
}
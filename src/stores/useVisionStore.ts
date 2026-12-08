import { create } from "zustand";
import { visionService } from "@/services/visionService";
import type { ResourcePressure } from "@/types/capture";
import type {
  VisionConfig,
  VisionDiagnostics,
  VisionFrameResult,
  VisionResourceBudget,
  VisionStatus,
} from "@/types/vision";

interface VisionStoreState {
  status: VisionStatus | null;
  latestFrame: VisionFrameResult | null;
  diagnostics: VisionDiagnostics | null;
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  start: (config?: VisionConfig | null) => Promise<boolean>;
  stop: () => Promise<boolean>;
  pause: () => Promise<boolean>;
  resume: () => Promise<boolean>;
  updateConfig: (config: VisionConfig) => Promise<boolean>;
  applyResourceState: (state: ResourcePressure) => Promise<boolean>;
  setResourceBudget: (budget: VisionResourceBudget) => Promise<boolean>;
  bindEvents: () => () => void;
}

function toMessage(err: unknown): string {
  if (err && typeof err === "object" && "message" in err && typeof err.message === "string") {
    return err.message;
  }
  return String(err);
}

export const useVisionStore = create<VisionStoreState>((set, get) => ({
  status: null,
  latestFrame: null,
  diagnostics: null,
  loading: false,
  error: null,

  async refresh() {
    set({ loading: true });
    try {
      const [status, latestFrame, diagnostics] = await Promise.all([
        visionService.getStatus(),
        visionService.getLatestDetections(),
        visionService.getDiagnostics(),
      ]);
      set({ status, latestFrame, diagnostics, error: null, loading: false });
    } catch (err) {
      set({ error: toMessage(err), loading: false });
    }
  },

  async start(config) {
    set({ loading: true, error: null });
    try {
      const status = await visionService.start(config);
      set({ status, latestFrame: null, loading: false });
      void get().refresh();
      return true;
    } catch (err) {
      set({ error: toMessage(err), loading: false });
      return false;
    }
  },

  async stop() {
    set({ loading: true, error: null });
    try {
      const status = await visionService.stop();
      set({ status, latestFrame: null, loading: false });
      return true;
    } catch (err) {
      set({ error: toMessage(err), loading: false });
      return false;
    }
  },

  async pause() {
    set({ loading: true, error: null });
    try {
      const status = await visionService.pause();
      set({ status, loading: false });
      return true;
    } catch (err) {
      set({ error: toMessage(err), loading: false });
      return false;
    }
  },

  async resume() {
    set({ loading: true, error: null });
    try {
      const status = await visionService.resume();
      set({ status, loading: false });
      return true;
    } catch (err) {
      set({ error: toMessage(err), loading: false });
      return false;
    }
  },

  async updateConfig(config) {
    set({ loading: true, error: null });
    try {
      const status = await visionService.updateConfig(config);
      set({ status, loading: false });
      return true;
    } catch (err) {
      set({ error: toMessage(err), loading: false });
      return false;
    }
  },

  async applyResourceState(state) {
    try {
      const status = await visionService.applyResourceState(state);
      set({ status });
      return true;
    } catch {
      return false;
    }
  },

  async setResourceBudget(budget) {
    try {
      await visionService.setResourceBudget(budget);
      return true;
    } catch {
      return false;
    }
  },

  bindEvents() {
    let active = true;
    let unlistenState: (() => void) | null = null;
    let unlistenDet: (() => void) | null = null;

    void visionService
      .onStateChanged((status) => {
        if (active) set({ status });
      })
      .then((fn) => {
        if (active) unlistenState = fn;
        else fn();
      });

    void visionService
      .onDetectionsUpdated((latestFrame) => {
        if (!active) return;
        set({ latestFrame });
        void visionService.getStatus().then((status) => {
          if (active) set({ status });
        }).catch(() => {});
      })
      .then((fn) => {
        if (active) unlistenDet = fn;
        else fn();
      });

    return () => {
      active = false;
      if (unlistenState) unlistenState();
      if (unlistenDet) unlistenDet();
    };
  },
}));
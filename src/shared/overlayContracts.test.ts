import { describe, expect, it } from "vitest";
import {
  OverlayCapabilitiesSchema,
  OverlayConfigSchema,
  OverlayDiagnosticsSchema,
  OverlayEventPayloadSchema,
  OverlayGeometrySchema,
  OverlaySessionInfoSchema,
  OverlaySnapshotSchema,
  OverlayStatusSchema,
  isAuthorizedForSnapshot,
  isStaleGeometry,
  isStaleSnapshot,
  normalizeOverlayConfig,
  normalizeOverlayOpacity,
} from "./overlayContracts";
import { defaultOverlayConfig, maxOverlayUpdateHz, isUpdateHzWithinBudget } from "@/types/overlay";
import type { OverlaySnapshot } from "@/types/overlay";

const sampleGeometry = {
  x: 100,
  y: 50,
  width: 320,
  height: 200,
  physical_x: 100,
  physical_y: 50,
  physical_width: 320,
  physical_height: 200,
  scale_factor: 1,
  monitor_id: "monitor-0",
  monitor_name: "Principal",
  work_area: { x: 0, y: 0, width: 1920, height: 1040 },
  anchor: "top-left" as const,
  margin_px: 12,
  revision: 1,
  within_work_area: true,
};

const sampleSession = {
  session_id: "ovl-1",
  generation: 1,
  window_id: "win-1",
  window_title: "Nexa Test Window",
  selection_generation: 2,
  capture_session_id: "cap-1",
  capture_session_generation: 1,
  geometry_revision: 1,
  config_revision: 1,
  created_at: "2026-12-09T10:00:00.000Z",
  state: "VISIBLE" as const,
};

function makeSnapshot(overrides: Partial<OverlaySnapshot> = {}): OverlaySnapshot {
  return {
    overlay_session_id: "ovl-1",
    generation: 1,
    sequence: 1,
    timestamp: "2026-12-09T10:00:00.000Z",
    source_status: "AVAILABLE",
    capture_state: "CAPTURING",
    resource_pressure: "NORMAL",
    hardware: {
      cpu_name: "Intel Core i7-12700H",
      cpu_percent: 18,
      gpu_name: "NVIDIA GeForce RTX 3060",
      gpu_percent: 24,
      ram_percent: 80,
      ram_used_mb: 6400,
      ram_total_mb: 8000,
      vram_used_mb: 1200,
      vram_total_mb: 4000,
      cpu_temperature_celsius: 62,
      gpu_temperature_celsius: 58,
    },
    capture: {
      capture_fps: 30,
      processing_fps: 15,
      preview_fps: 10,
      capture_latency_ms: 2.3,
      processing_latency_ms: 1.1,
      frame_age_ms: 34,
      buffer_usage: 1,
      buffer_capacity: 3,
    },
    data_age_ms: 120,
    telemetry_stale: false,
    telemetry_available: true,
    warnings: [],
    ...overrides,
  };
}

describe("overlayContracts", () => {
  it("aceita a configuração padrão da seção 15", () => {
    const parsed = OverlayConfigSchema.safeParse(defaultOverlayConfig());
    expect(parsed.success).toBe(true);
    if (parsed.success) {
      expect(parsed.data.opacity).toBe(90);
      expect(parsed.data.margin_px).toBe(12);
      expect(parsed.data.visual_scale).toBe(100);
      expect(parsed.data.mode).toBe("Informative");
      expect(parsed.data.panels).toEqual({
        capture: true,
        hardware: true,
        resources: true,
        diagnostics: false,
      });
      expect(parsed.data.animations).toBe("minimal");
      expect(parsed.data.auto_start).toBe(false);
    }
  });

  it("rejeita opacidade fora de 0–100", () => {
    expect(OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), opacity: 101 }).success).toBe(
      false,
    );
    expect(OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), opacity: -1 }).success).toBe(
      false,
    );
    expect(OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), opacity: 0 }).success).toBe(
      true,
    );
    expect(OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), opacity: 100 }).success).toBe(
      true,
    );
  });

  it("rejeita margem negativa e escala visual fora de 50–200", () => {
    expect(
      OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), margin_px: -1 }).success,
    ).toBe(false);
    expect(
      OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), visual_scale: 49 }).success,
    ).toBe(false);
    expect(
      OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), visual_scale: 201 }).success,
    ).toBe(false);
    expect(
      OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), visual_scale: 50 }).success,
    ).toBe(true);
    expect(
      OverlayConfigSchema.safeParse({ ...defaultOverlayConfig(), visual_scale: 200 }).success,
    ).toBe(true);
  });

  it("normaliza opacidade e escala fora dos limites (clamp explícito)", () => {
    expect(normalizeOverlayOpacity(150)).toBe(100);
    expect(normalizeOverlayOpacity(-20)).toBe(0);
    expect(normalizeOverlayOpacity(90)).toBe(90);
    const normalized = normalizeOverlayConfig({
      ...defaultOverlayConfig(),
      opacity: 250,
      visual_scale: 20,
      margin_px: -5,
    });
    expect(normalized.opacity).toBe(100);
    expect(normalized.visual_scale).toBe(50);
    expect(normalized.margin_px).toBe(0);
  });

  it("aceita geometria com coordenadas negativas (monitor à esquerda)", () => {
    const parsed = OverlayGeometrySchema.safeParse({ ...sampleGeometry, x: -1920, y: -100 });
    expect(parsed.success).toBe(true);
  });

  it("rejeita geometria com escala DPI inválida", () => {
    expect(OverlayGeometrySchema.safeParse({ ...sampleGeometry, scale_factor: 0 }).success).toBe(
      false,
    );
  });

  it("aceita o snapshot completo com Sequence e Generation", () => {
    expect(OverlaySnapshotSchema.safeParse(makeSnapshot()).success).toBe(true);
  });

  it("aceita métricas indisponíveis como null (nunca 0 inventado)", () => {
    const snapshot = makeSnapshot({
      hardware: {
        cpu_name: null,
        cpu_percent: null,
        gpu_name: null,
        gpu_percent: null,
        ram_percent: null,
        ram_used_mb: null,
        ram_total_mb: null,
        vram_used_mb: null,
        vram_total_mb: null,
        cpu_temperature_celsius: null,
        gpu_temperature_celsius: null,
      },
      capture: {
        capture_fps: null,
        processing_fps: null,
        preview_fps: null,
        capture_latency_ms: null,
        processing_latency_ms: null,
        frame_age_ms: null,
        buffer_usage: null,
        buffer_capacity: null,
      },
    });
    expect(OverlaySnapshotSchema.safeParse(snapshot).success).toBe(true);
  });

  it("rejeita snapshot sem Sequence monotônica (campo ausente)", () => {
    const { sequence: _sequence, ...withoutSequence } = makeSnapshot();
    expect(OverlaySnapshotSchema.safeParse(withoutSequence).success).toBe(false);
  });

  it("isStaleSnapshot descarta sequência igual ou menor na mesma geração", () => {
    const prev = makeSnapshot({ sequence: 5 });
    expect(isStaleSnapshot(prev, makeSnapshot({ sequence: 5 }))).toBe(true);
    expect(isStaleSnapshot(prev, makeSnapshot({ sequence: 4 }))).toBe(true);
    expect(isStaleSnapshot(prev, makeSnapshot({ sequence: 6 }))).toBe(false);
    expect(isStaleSnapshot(prev, makeSnapshot({ sequence: 1, generation: 2 }))).toBe(false);
    expect(isStaleSnapshot(prev, makeSnapshot({ sequence: 99, generation: 0 }))).toBe(true);
  });

  it("isStaleSnapshot ordena outra sessão por timestamp", () => {
    const prev = makeSnapshot({ sequence: 5, timestamp: "2026-12-09T10:00:05.000Z" });
    const olderOther = makeSnapshot({
      overlay_session_id: "ovl-2",
      sequence: 1,
      timestamp: "2026-12-09T10:00:01.000Z",
    });
    const newerOther = makeSnapshot({
      overlay_session_id: "ovl-2",
      sequence: 1,
      timestamp: "2026-12-09T10:00:09.000Z",
    });
    expect(isStaleSnapshot(prev, olderOther)).toBe(true);
    expect(isStaleSnapshot(prev, newerOther)).toBe(false);
  });

  it("isStaleGeometry descarta revisão menor ou igual", () => {
    expect(isStaleGeometry(3, 3)).toBe(true);
    expect(isStaleGeometry(3, 2)).toBe(true);
    expect(isStaleGeometry(3, 4)).toBe(false);
  });

  it("valida os oito eventos overlay://* e rejeita evento desconhecido", () => {
    const base = { session_id: "ovl-1", generation: 1, revision: 1, at: "2026-12-09T10:00:00Z" };
    expect(
      OverlayEventPayloadSchema.safeParse({
        ...base,
        event: "state-changed",
        state: "VISIBLE",
        reason: "ok",
      }).success,
    ).toBe(true);
    expect(
      OverlayEventPayloadSchema.safeParse({
        ...base,
        event: "snapshot-updated",
        sequence: 1,
        snapshot: makeSnapshot(),
      }).success,
    ).toBe(true);
    expect(
      OverlayEventPayloadSchema.safeParse({
        ...base,
        event: "geometry-changed",
        geometry: sampleGeometry,
      }).success,
    ).toBe(true);
    expect(
      OverlayEventPayloadSchema.safeParse({
        ...base,
        event: "configuration-changed",
        config: defaultOverlayConfig(),
      }).success,
    ).toBe(true);
    expect(
      OverlayEventPayloadSchema.safeParse({ ...base, event: "authorization-revoked", reason: "x" })
        .success,
    ).toBe(true);
    expect(
      OverlayEventPayloadSchema.safeParse({
        ...base,
        event: "resource-constrained",
        pressure: "CRITICAL",
        effective_update_hz: 1,
        reason: "x",
      }).success,
    ).toBe(true);
    expect(
      OverlayEventPayloadSchema.safeParse({ ...base, event: "session-ended", reason: "x" }).success,
    ).toBe(true);
    expect(
      OverlayEventPayloadSchema.safeParse({ ...base, event: "error", reason: "x" }).success,
    ).toBe(true);
    expect(OverlayEventPayloadSchema.safeParse({ ...base, event: "desconhecido" }).success).toBe(
      false,
    );
  });

  it("isAuthorizedForSnapshot exige sessão, geração, origem e seleção vigentes", () => {
    const identity = {
      overlay_session_id: "ovl-1",
      generation: 1,
      window_id: "win-1",
      selection_generation: 2,
      capture_session_id: "cap-1",
      capture_session_generation: 1,
      authorized: true,
    };
    const snapshot = makeSnapshot();
    expect(isAuthorizedForSnapshot(identity, snapshot, "win-1", 2)).toBe(true);
    expect(isAuthorizedForSnapshot({ ...identity, authorized: false }, snapshot, "win-1", 2)).toBe(
      false,
    );
    expect(isAuthorizedForSnapshot({ ...identity, generation: 2 }, snapshot, "win-1", 2)).toBe(
      false,
    );
    expect(isAuthorizedForSnapshot(identity, snapshot, "win-2", 2)).toBe(false);
    expect(isAuthorizedForSnapshot(identity, snapshot, "win-1", 3)).toBe(false);
  });

  it("frequência dentro do orçamento por perfil (seção 16)", () => {
    expect(maxOverlayUpdateHz("minimal")).toBe(1);
    expect(maxOverlayUpdateHz("low")).toBe(2);
    expect(maxOverlayUpdateHz("balanced")).toBe(4);
    expect(maxOverlayUpdateHz("high")).toBe(5);
    expect(maxOverlayUpdateHz("extreme")).toBe(10);
    expect(isUpdateHzWithinBudget("low", 2)).toBe(true);
    expect(isUpdateHzWithinBudget("low", 3)).toBe(false);
    expect(isUpdateHzWithinBudget("balanced", 10)).toBe(false);
  });

  it("valida sessão, status, capabilities e diagnóstico", () => {
    expect(OverlaySessionInfoSchema.safeParse(sampleSession).success).toBe(true);
    expect(
      OverlayStatusSchema.safeParse({
        state: "VISIBLE",
        session: sampleSession,
        config_requested: defaultOverlayConfig(),
        config_effective: defaultOverlayConfig(),
        geometry: sampleGeometry,
        visible: true,
        mode: "Informative",
        resource_pressure: "NORMAL",
        telemetry_unavailable: false,
        effective_update_hz: 2,
        state_reason: "ok",
        revision: 1,
      }).success,
    ).toBe(true);
    expect(
      OverlayCapabilitiesSchema.safeParse({
        supported: true,
        reason: null,
        multi_monitor: true,
        dpi_aware: true,
        transparent_window: true,
        max_update_hz: 10,
        vision_manager_enabled: false,
      }).success,
    ).toBe(true);
    expect(
      OverlayDiagnosticsSchema.safeParse({
        state: "VISIBLE",
        session: {
          session_id: "ovl-1",
          generation: 1,
          window_id: "win-1",
          window_title: "Nexa Test Window",
        },
        telemetry_available: true,
        telemetry_stale: false,
        snapshot_age_ms: 120,
        events_discarded: 0,
        last_error: null,
        monitors: [
          {
            monitor_id: "monitor-0",
            name: "Principal",
            scale_factor: 1,
            is_primary: true,
            work_area: { x: 0, y: 0, width: 1920, height: 1040 },
          },
        ],
        scale_factor: 1,
        effective_update_hz: 2,
        revision: 1,
      }).success,
    ).toBe(true);
  });
});

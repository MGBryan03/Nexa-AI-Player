import { describe, expect, it } from "vitest";
import {
  WINDOW_CONTRACT_VERSION,
  MonitorInfoSchema,
  SelectedWindowInfoSchema,
  WindowDiagnosticsSchema,
  WindowEventPayloadSchema,
  WindowInfoSchema,
  WindowListResponseSchema,
  WindowManagerStatusSchema,
} from "@/shared/windowContracts";

function validWindow(overrides: Record<string, unknown> = {}) {
  return {
    window_id: "w-100-111-0",
    hwnd: 100,
    pid: 111,
    title: "Bloco de Notas",
    class_name: "Notepad",
    process_name: "notepad.exe",
    visible: true,
    minimized: false,
    maximized: false,
    focused: true,
    cloaked: false,
    window_bounds: {
      x: 100,
      y: 100,
      width: 800,
      height: 600,
      unit: "physical_px",
      coordinate_system: "screen",
    },
    client_bounds: {
      x: 0,
      y: 0,
      width: 800,
      height: 560,
      unit: "physical_px",
      coordinate_system: "client",
    },
    monitor_id: "mon-0",
    dpi: 96,
    scale_factor: 1,
    last_updated: "2026-12-07T19:00:00Z",
    availability: "AVAILABLE",
    identity: { hwnd: 100, pid: 111, process_start_time: 133000000000000000, generation: 0 },
    ...overrides,
  };
}

describe("Fase 07 — contratos de janelas (Zod)", () => {
  it("aceita WindowInfo válido e rejeita versão, enums e geometria inválidos", () => {
    expect(WindowInfoSchema.safeParse(validWindow()).success).toBe(true);
    expect(WindowInfoSchema.safeParse(validWindow({ availability: "GHOST" })).success).toBe(false);
    expect(
      WindowInfoSchema.safeParse(
        validWindow({ window_bounds: { ...validWindow().window_bounds, width: -10 } }),
      ).success,
    ).toBe(false);
    expect(WindowInfoSchema.safeParse(validWindow({ dpi: 0 })).success).toBe(false);
    // Coordenadas negativas são válidas (monitor à esquerda/acima).
    expect(
      WindowInfoSchema.safeParse(
        validWindow({ window_bounds: { ...validWindow().window_bounds, x: -1920 } }),
      ).success,
    ).toBe(true);
    // Título duplicado é permitido: o título não é identidade.
    expect(
      WindowInfoSchema.safeParse(validWindow({ window_id: "w-101-111-0", hwnd: 101 })).success,
    ).toBe(true);
  });

  it("valida WindowListResponse e rejeita versão divergente do contrato", () => {
    const valid = {
      contract_version: WINDOW_CONTRACT_VERSION,
      revision: 3,
      timestamp: "2026-12-07T19:00:00Z",
      windows: [validWindow()],
      total: 1,
      truncated: false,
    };
    expect(WindowListResponseSchema.safeParse(valid).success).toBe(true);
    expect(
      WindowListResponseSchema.safeParse({ ...valid, contract_version: "0.6.2" }).success,
    ).toBe(false);
    expect(WindowListResponseSchema.safeParse({ ...valid, revision: -1 }).success).toBe(false);
  });

  it("valida monitores com coordenadas negativas e DPI 125/150/175/200%", () => {
    const base = {
      monitor_id: "mon-1",
      is_primary: false,
      x: -1920,
      y: 0,
      width: 1920,
      height: 1080,
      work_x: -1920,
      work_y: 0,
      work_width: 1920,
      work_height: 1040,
      dpi: 144,
      scale_factor: 1.5,
      orientation: "landscape",
      refresh_rate_hz: 60,
    };
    expect(MonitorInfoSchema.safeParse(base).success).toBe(true);
    for (const dpi of [120, 144, 168, 192]) {
      expect(MonitorInfoSchema.safeParse({ ...base, dpi, scale_factor: dpi / 96 }).success).toBe(
        true,
      );
    }
    expect(MonitorInfoSchema.safeParse({ ...base, dpi: 100 }).success).toBe(true);
    expect(MonitorInfoSchema.safeParse({ ...base, scale_factor: 0 }).success).toBe(false);
  });

  it("valida seleção, geometria, status, diagnósticos e eventos", () => {
    const selected = {
      selection: {
        window_id: "w-100-111-0",
        state: "TRACKING",
        validated_at: "2026-12-07T19:00:00Z",
        revision: 4,
      },
      window: validWindow(),
      state: "TRACKING",
    };
    expect(SelectedWindowInfoSchema.safeParse(selected).success).toBe(true);
    expect(SelectedWindowInfoSchema.safeParse({ ...selected, state: "FLYING" }).success).toBe(
      false,
    );

    const status = {
      contract_version: WINDOW_CONTRACT_VERSION,
      state: "TRACKING",
      revision: 4,
      tracked_window_id: "w-100-111-0",
      inventory_count: 3,
      monitors_count: 2,
      reconciliation_interval_ms: 2000,
      optional_discovery_suspended: false,
      hook_active: true,
      hook_shutdown_state: "idle",
      provider: "win32",
      last_error: null,
      dpi_awareness: "per_monitor_v2",
      hook_events_dropped: 0,
    };
    expect(WindowManagerStatusSchema.safeParse(status).success).toBe(true);
    expect(
      WindowDiagnosticsSchema.safeParse({
        contract_version: WINDOW_CONTRACT_VERSION,
        status,
        event_history: [],
        recent_errors: [],
        resource_profile: "Balanced",
      }).success,
    ).toBe(true);

    const event = {
      event: "geometry-changed",
      revision: 5,
      window_id: "w-100-111-0",
      state: "TRACKING",
      window: validWindow(),
      windows: null,
      monitors: null,
      at: "2026-12-07T19:00:01Z",
    };
    expect(WindowEventPayloadSchema.safeParse(event).success).toBe(true);
    expect(WindowEventPayloadSchema.safeParse({ ...event, event: "screen-captured" }).success).toBe(
      false,
    );
  });
});

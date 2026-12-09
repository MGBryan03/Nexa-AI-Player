import { afterEach, describe, expect, it, vi } from "vitest";
import {
  captureService,
  parsePreviewResponse,
  subscribeCaptureEvents,
} from "@/services/captureService";
import type { CaptureConfig } from "@/types/capture";

const { invoke, listen } = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

function native() {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
}

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  invoke.mockReset();
  listen.mockReset();
});

/** Metadados do cabeçalho JSON da prévia binária (Fase 08.1). */
function previewMetadata(overrides: Record<string, unknown> = {}) {
  return {
    sequence: 1,
    session_id: "cap-1",
    session_generation: 1,
    config_generation: 1,
    captured_at: "2026-12-08T00:00:00Z",
    received_at: "2026-12-08T00:00:00Z",
    processed_at: "2026-12-08T00:00:00Z",
    presented_at: null,
    dropped_frames: 0,
    invalid_frames: 0,
    capture_fps: 30,
    processing_fps: 30,
    capture_latency_ms: 12,
    processing_latency_ms: 2,
    allocated_memory_bytes: 2457600,
    transfer_latency_ms: 3,
    received_frames: 10,
    presented_frames: 9,
    ...overrides,
  };
}

/**
 * Monta uma resposta binária no layout do contrato:
 * `[u32 LE metadata_len][metadata JSON UTF-8][pixels BGRA8]`.
 */
function buildPreviewResponse(
  metadata: Record<string, unknown> = previewMetadata(),
  width = 2,
  height = 2,
  pixels?: Uint8Array,
): Uint8Array {
  const header = new TextEncoder().encode(
    JSON.stringify({ metadata, width, height, row_pitch: width * 4 }),
  );
  const body = pixels ?? new Uint8Array(width * height * 4).fill(255);
  const out = new Uint8Array(4 + header.length + body.length);
  new DataView(out.buffer).setUint32(0, header.length, true);
  out.set(header, 4);
  out.set(body, 4 + header.length);
  return out;
}

const statusPayload = {
  contract_version: "0.8.6",
  state: "CAPTURING",
  session: {
    session_id: "cap-1",
    window_id: "w-100-111-0",
    window_title: "App",
    state: "CAPTURING",
    generation: 1,
    started_at: "2026-12-08T00:00:00Z",
    source_revision: 3,
  },
  config_requested: {
    profile: "balanced",
    target_fps: 30,
    max_width: 640,
    max_height: 640,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  },
  config_effective: {
    profile: "balanced",
    target_fps: 30,
    max_width: 640,
    max_height: 640,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  },
  resource_state: "NORMAL",
  manual_paused: false,
  telemetry_unavailable: false,
  revision: 5,
};

describe("captureService — IPC tipado da Fase 08", () => {
  it("não chama Rust quando executado no navegador", async () => {
    await expect(captureService.getCapabilities()).rejects.toThrow(/indisponível/);
    await expect(captureService.getStatus()).rejects.toThrow(/indisponível/);
    await expect(captureService.getPreviewFrame()).rejects.toThrow(/indisponível/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("exige autorização explícita antes de invocar o Rust", async () => {
    native();
    await expect(
      captureService.startCapture("w-100-111-0", null, false, "adm-rust-1"),
    ).rejects.toThrow(/autorização explícita/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("rejeita identificador vazio antes de invocar o Rust", async () => {
    native();
    await expect(captureService.startCapture("  ", null, true, "adm-rust-1")).rejects.toThrow(
      /vazio/,
    );
    expect(invoke).not.toHaveBeenCalled();
  });

  it("invoca capture_start com os parâmetros exatos e valida a resposta", async () => {
    native();
    invoke.mockResolvedValue(statusPayload.session);
    const session = await captureService.startCapture("w-100-111-0", null, true, "adm-rust-1");
    expect(session.session_id).toBe("cap-1");
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      windowId: "w-100-111-0",
      config: null,
      authorized: true,
      admission_id: "adm-rust-1",
    });
  });

  it("rejeita payload nativo com versão divergente", async () => {
    native();
    invoke.mockResolvedValue({ ...statusPayload, contract_version: "0.7.2" });
    await expect(captureService.getStatus()).rejects.toThrow(/Resposta inválida/);
  });

  it("invoca capture_pause/capture_stop e valida a prévia binária", async () => {
    native();
    invoke.mockResolvedValueOnce(statusPayload.session);
    const paused = await captureService.pauseCapture();
    expect(paused.session_id).toBe("cap-1");
    expect(invoke).toHaveBeenCalledWith("capture_pause", {});

    invoke.mockResolvedValueOnce({ ok: true });
    await captureService.stopCapture();
    expect(invoke).toHaveBeenCalledWith("capture_stop", {});

    // Corpo vazio (0 bytes) = nenhum quadro disponível.
    invoke.mockResolvedValueOnce(new Uint8Array(0));
    await expect(captureService.getPreviewFrame()).resolves.toBeNull();
    expect(invoke).toHaveBeenCalledWith("capture_get_preview_frame", {});
  });

  it("decodifica a prévia binária (Uint8Array e ArrayBuffer) com bytes BGRA8", async () => {
    native();
    const bytes = buildPreviewResponse();
    invoke.mockResolvedValueOnce(bytes);
    const frame = await captureService.getPreviewFrame();
    expect(frame).not.toBeNull();
    expect(frame?.metadata.sequence).toBe(1);
    expect(frame?.metadata.session_id).toBe("cap-1");
    expect(frame?.metadata.config_generation).toBe(1);
    expect(frame?.width).toBe(2);
    expect(frame?.height).toBe(2);
    expect(frame?.row_pitch).toBe(8);
    expect(frame?.bytes).toBeInstanceOf(Uint8Array);
    expect(frame?.bytes.byteLength).toBe(16);

    // ArrayBuffer também é aceito (o invoke pode resolver com ele).
    invoke.mockResolvedValueOnce(bytes.buffer.slice(0) as ArrayBuffer);
    const fromBuffer = await captureService.getPreviewFrame();
    expect(fromBuffer?.bytes).toBeInstanceOf(Uint8Array);
    expect(fromBuffer?.bytes.byteLength).toBe(16);
  });

  it("rejeita prévia binária corrompida em vez de apresentar quadro inválido", async () => {
    native();
    const valid = buildPreviewResponse();
    // Cabeçalho menor que 4 bytes.
    expect(() => parsePreviewResponse(new Uint8Array([1, 2]))).toThrow(/menor que o cabeçalho/);
    // metadata_len acima do teto.
    const hugeLen = new Uint8Array(4);
    new DataView(hugeLen.buffer).setUint32(0, 70000, true);
    expect(() => parsePreviewResponse(hugeLen)).toThrow(/acima do teto/);
    // Resposta truncada (cabeçalho promete mais bytes do que vieram).
    expect(() => parsePreviewResponse(valid.slice(0, 6))).toThrow(/truncada/);
    // JSON do cabeçalho inválido.
    const badJson = new Uint8Array(4 + 5 + 16);
    new DataView(badJson.buffer).setUint32(0, 5, true);
    badJson.set(new TextEncoder().encode("xxxxx"), 4);
    expect(() => parsePreviewResponse(badJson)).toThrow(/JSON inválido/);
    // Metadados fora do contrato (falta config_generation).
    const withoutGeneration: Record<string, unknown> = previewMetadata();
    delete withoutGeneration["config_generation"];
    expect(() => parsePreviewResponse(buildPreviewResponse(withoutGeneration))).toThrow(
      /cabeçalho da prévia fora do contrato/,
    );
    // Comprimento total divergente (pixels a menos).
    const short = new Uint8Array(valid.length - 4);
    short.set(valid.subarray(0, valid.length - 4));
    expect(() => parsePreviewResponse(short)).toThrow(/comprimento/);
    // Tipo inesperado (não-binário).
    expect(() => parsePreviewResponse({ bytes: [0] })).toThrow(/resposta binária esperada/);
    // Pelo serviço, o erro também vira rejeição (nunca null silencioso).
    invoke.mockResolvedValueOnce(valid.slice(0, 6));
    await expect(captureService.getPreviewFrame()).rejects.toThrow(/truncada/);
  });

  it("invoca capture_note_preview_presented com a identidade completa do quadro (Fase 08.3, item 13)", async () => {
    native();
    invoke.mockResolvedValueOnce(null);
    await captureService.notePreviewPresented({
      sequence: 7,
      session_id: "cap-1",
      session_generation: 1,
      config_generation: 2,
    });
    expect(invoke).toHaveBeenCalledWith("capture_note_preview_presented", {
      sequence: 7,
      session_id: "cap-1",
      session_generation: 1,
      config_generation: 2,
    });

    invoke.mockResolvedValueOnce({ ok: true });
    await captureService.reportBackendUnavailable(true);
    expect(invoke).toHaveBeenCalledWith("capture_report_backend_unavailable", {
      unavailable: true,
    });

    invoke.mockResolvedValueOnce(null);
    await captureService.reportBackendUnavailable(false);
    expect(invoke).toHaveBeenCalledWith("capture_report_backend_unavailable", {
      unavailable: false,
    });
  });

  it("invoca capture_set_resource_budget com a concessão em bytes (Fase 08.3, item 10)", async () => {
    native();
    invoke.mockResolvedValueOnce(statusPayload);
    const result = await captureService.setResourceBudget(50 * 1024 * 1024, 12 * 1024 * 1024);
    expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
      ram_bytes: 52428800,
      vram_bytes: 12582912,
    });
    // Formato legado (CaptureStatus direto) → aplicado, com o status.
    expect(result.outcome).toBe("applied");
    expect(result.status?.state).toBe("CAPTURING");

    // Concessão desconhecida: null (nunca zero) é repassado como None.
    invoke.mockResolvedValueOnce(statusPayload);
    await captureService.setResourceBudget(null, null);
    expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
      ram_bytes: null,
      vram_bytes: null,
    });
  });

  it("setResourceBudget interpreta o resultado explícito do Rust (Fase 08.5, item 6)", async () => {
    native();
    // Formato real do comando Tauri na v0.8.4: Ack { ok: true } → aplicado.
    invoke.mockResolvedValueOnce({ ok: true });
    const ack = await captureService.setResourceBudget(1024, 1024);
    expect(ack).toEqual({ outcome: "applied", status: null, reason: null });

    // null (NativeResult<()>) → aplicado.
    invoke.mockResolvedValueOnce(null);
    await expect(captureService.setResourceBudget(1024, 1024)).resolves.toMatchObject({
      outcome: "applied",
    });

    // Formato novo da v0.8.5: outcome explícito + motivo.
    invoke.mockResolvedValueOnce({
      outcome: "discarded",
      status: null,
      reason: "revisão obsoleta",
    });
    const discarded = await captureService.setResourceBudget(1024, 1024);
    expect(discarded.outcome).toBe("discarded");
    expect(discarded.reason).toBe("revisão obsoleta");

    invoke.mockResolvedValueOnce({ result: "rejected", reason: "sessão divergente" });
    await expect(captureService.setResourceBudget(1024, 1024)).resolves.toMatchObject({
      outcome: "rejected",
      reason: "sessão divergente",
    });

    // String nua também é aceita.
    invoke.mockResolvedValueOnce("discarded");
    await expect(captureService.setResourceBudget(1024, 1024)).resolves.toMatchObject({
      outcome: "discarded",
    });

    // Formato novo com status junto: o outcome vale e o status é validado.
    invoke.mockResolvedValueOnce({ outcome: "applied", status: statusPayload });
    const withStatus = await captureService.setResourceBudget(1024, 1024);
    expect(withStatus.outcome).toBe("applied");
    expect(withStatus.status?.state).toBe("CAPTURING");

    // Fora de todos os formatos: erro de contrato, nunca presumido como aplicado.
    invoke.mockResolvedValueOnce({ foo: 1 });
    await expect(captureService.setResourceBudget(1024, 1024)).rejects.toThrow(/Resposta inválida/);
  });

  it("rejeita configuração inválida antes de invocar o Rust", async () => {
    native();
    await expect(
      captureService.updateConfig({
        profile: "balanced",
        target_fps: 0,
        max_width: 640,
        max_height: 640,
        max_buffers: 3,
        preserve_aspect_ratio: true,
      }),
    ).rejects.toThrow(/configuração inválida/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("preserva erros nativos tipados", async () => {
    native();
    invoke.mockRejectedValue({ code: "Unauthorized", message: "sem autorização" });
    await expect(
      captureService.startCapture("w-100-111-0", null, true, "adm-rust-1"),
    ).rejects.toMatchObject({
      message: "sem autorização",
    });
  });

  it("remove listeners parciais se a assinatura falhar no meio", async () => {
    native();
    const firstUnlisten = vi.fn();
    listen
      .mockResolvedValueOnce(firstUnlisten)
      .mockRejectedValueOnce(new Error("falha no segundo evento"));
    await expect(subscribeCaptureEvents(() => {})).rejects.toThrow(/falha no segundo evento/);
    expect(listen).toHaveBeenCalledTimes(2);
    expect(firstUnlisten).toHaveBeenCalledTimes(1);
  });
});

describe("captureService — Fase 08.6 (item 6)", () => {
  const lowConfig: CaptureConfig = {
    profile: "low",
    target_fps: 15,
    max_width: 416,
    max_height: 416,
    max_buffers: 3,
    preserve_aspect_ratio: true,
  };

  it("requestAdmission registra a tentativa no Rust e valida a resposta", async () => {
    native();
    invoke.mockResolvedValueOnce({
      admission_id: "adm-rust-1",
      window_id: "w-100-111-0",
      requested: lowConfig,
      ram_bytes: 6_000_000,
      vram_bytes: 30_000_000,
    });
    const info = await captureService.requestAdmission("w-100-111-0", lowConfig, true);
    expect(info.admission_id).toBe("adm-rust-1");
    expect(info.requested).toEqual(lowConfig);
    expect(invoke).toHaveBeenCalledWith("capture_request_admission", {
      windowId: "w-100-111-0",
      config: lowConfig,
      authorized: true,
    });

    // Resposta fora do contrato: rejeitada, nunca presumida como registrada.
    invoke.mockResolvedValueOnce({ admission_id: "adm-rust-2" });
    await expect(captureService.requestAdmission("w-100-111-0", lowConfig, true)).rejects.toThrow(
      /Resposta inválida/,
    );
  });

  it("requestAdmission exige janela e autorização antes do IPC", async () => {
    native();
    await expect(captureService.requestAdmission("  ", lowConfig, true)).rejects.toThrow(/vazio/);
    await expect(captureService.requestAdmission("w-100-111-0", lowConfig, false)).rejects.toThrow(
      /autorização explícita/,
    );
    await expect(
      captureService.requestAdmission("w-100-111-0", { ...lowConfig, target_fps: 0 }, true),
    ).rejects.toThrow(/configuração inválida/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("cancelAdmission invoca capture_cancel_admission com o Admission ID", async () => {
    native();
    invoke.mockResolvedValueOnce(null);
    await captureService.cancelAdmission("adm-rust-1");
    expect(invoke).toHaveBeenCalledWith("capture_cancel_admission", {
      admission_id: "adm-rust-1",
    });

    invoke.mockClear();
    await expect(captureService.cancelAdmission("  ")).rejects.toThrow(/não pode estar vazio/);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("startCapture envia admission_id quando a tentativa foi registrada no Rust", async () => {
    native();
    invoke.mockResolvedValueOnce(statusPayload.session);
    await captureService.startCapture("w-100-111-0", lowConfig, true, "adm-rust-1");
    expect(invoke).toHaveBeenCalledWith("capture_start", {
      windowId: "w-100-111-0",
      config: lowConfig,
      authorized: true,
      admission_id: "adm-rust-1",
    });
  });

  it("startCapture sem Admission ID é rejeitado antes do IPC (item 7.1)", async () => {
    // Auditoria Fase 08.6 (item 7.1): não existe mais início de
    // produção sem tentativa registrada no Rust — o IPC de produção
    // rejeita, então o serviço nem chega a invocá-lo.
    native();
    await expect(captureService.startCapture("w-100-111-0", lowConfig, true, "")).rejects.toThrow(
      /Admission ID/,
    );
    await expect(
      captureService.startCapture("w-100-111-0", lowConfig, true, "   "),
    ).rejects.toThrow(/Admission ID/);
    expect(invoke).not.toHaveBeenCalled();
  });
});

describe("captureService — Fase 08.4 (itens 7, 7.2, 13)", () => {
  it("estimateSessionCost invoca capture_estimate_session_cost com chaves snake_case", async () => {
    native();
    invoke.mockResolvedValueOnce({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
    const estimate = await captureService.estimateSessionCost(1920, 1080, 640, 640, 3);
    expect(estimate).toEqual({ ram_bytes: 6_000_000, vram_bytes: 30_000_000 });
    expect(invoke).toHaveBeenCalledWith("capture_estimate_session_cost", {
      width: 1920,
      height: 1080,
      max_width: 640,
      max_height: 640,
      max_buffers: 3,
    });
  });

  it("estimateSessionCost rejeita resposta fora do contrato e argumentos inválidos antes do IPC", async () => {
    native();
    invoke.mockResolvedValueOnce({ ram_bytes: 6_000_000 });
    await expect(captureService.estimateSessionCost(1920, 1080, 640, 640, 3)).rejects.toThrow(
      /Resposta inválida/,
    );
    invoke.mockClear();
    await expect(captureService.estimateSessionCost(-1, 1080, 640, 640, 3)).rejects.toThrow(
      /width/,
    );
    await expect(captureService.estimateSessionCost(1920, 1080, 640, 640, 0.5)).rejects.toThrow(
      /max_buffers/,
    );
    expect(invoke).not.toHaveBeenCalled();
  });

  it("setResourceBudget envia a identidade da concessão com chaves snake_case exatas", async () => {
    native();
    invoke.mockResolvedValueOnce(statusPayload);
    const applied = await captureService.setResourceBudget(50 * 1024 * 1024, 8 * 1024 * 1024, {
      session_id: "cap-1",
      session_generation: 2,
      budget_revision: 7,
      backend_session_id: "backend-inst-1",
      admission_id: "adm-1",
    });
    expect(applied.outcome).toBe("applied");
    expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
      ram_bytes: 52428800,
      vram_bytes: 8388608,
      session_id: "cap-1",
      session_generation: 2,
      budget_revision: 7,
      backend_session_id: "backend-inst-1",
      admission_id: "adm-1",
    });

    // Identidade parcial: só as chaves definidas são enviadas (a concessão
    // pré-sessão não tem sessão; sem revisão cunhada, sem backend).
    invoke.mockResolvedValueOnce(statusPayload);
    await captureService.setResourceBudget(50 * 1024 * 1024, 8 * 1024 * 1024, {
      budget_revision: 3,
    });
    expect(invoke).toHaveBeenCalledWith("capture_set_resource_budget", {
      ram_bytes: 52428800,
      vram_bytes: 8388608,
      budget_revision: 3,
    });

    // Identidade inválida: rejeitada antes do IPC.
    invoke.mockClear();
    await expect(captureService.setResourceBudget(1, 1, { budget_revision: -1 })).rejects.toThrow(
      /identidade da concessão inválida/,
    );
    await expect(captureService.setResourceBudget(1, 1, { session_id: "  " })).rejects.toThrow(
      /identidade da concessão inválida/,
    );
    expect(invoke).not.toHaveBeenCalled();
  });

  it("notePreviewPresented rejeita confirmação parcial antes do IPC (item 13)", async () => {
    native();
    // Falta session_id.
    await expect(
      captureService.notePreviewPresented({
        sequence: 7,
        session_generation: 1,
        config_generation: 2,
      } as never),
    ).rejects.toThrow(/confirmação parcial/);
    // Falta config_generation.
    await expect(
      captureService.notePreviewPresented({
        sequence: 7,
        session_id: "cap-1",
        session_generation: 1,
      } as never),
    ).rejects.toThrow(/confirmação parcial/);
    // Sequência inválida.
    await expect(
      captureService.notePreviewPresented({
        sequence: -1,
        session_id: "cap-1",
        session_generation: 1,
        config_generation: 2,
      }),
    ).rejects.toThrow(/confirmação parcial/);
    expect(invoke).not.toHaveBeenCalled();

    // Confirmação completa: IPC com os quatro campos.
    invoke.mockResolvedValueOnce(null);
    await captureService.notePreviewPresented({
      sequence: 7,
      session_id: "cap-1",
      session_generation: 1,
      config_generation: 2,
    });
    expect(invoke).toHaveBeenCalledWith("capture_note_preview_presented", {
      sequence: 7,
      session_id: "cap-1",
      session_generation: 1,
      config_generation: 2,
    });
  });
});

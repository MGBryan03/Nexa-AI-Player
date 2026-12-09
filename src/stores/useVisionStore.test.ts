import { beforeEach, describe, expect, it, vi } from "vitest";
import { useVisionStore } from "@/stores/useVisionStore";
import type {
  CaptureAuthorizationIdentity,
  VisionDiagnostics,
  VisionFrameResult,
  VisionStatus,
} from "@/types/vision";

const mocks = vi.hoisted(() => ({
  getStatus: vi.fn(),
  start: vi.fn(),
  stop: vi.fn(),
  pause: vi.fn(),
  resume: vi.fn(),
  getConfig: vi.fn(),
  updateConfig: vi.fn(),
  getLatestDetections: vi.fn(),
  getCaptureIdentity: vi.fn(),
  getDiagnostics: vi.fn(),
  reportBackendUnavailable: vi.fn(),
  applyResourceState: vi.fn(),
  setResourceBudget: vi.fn(),
  stateHandler: null as ((status: VisionStatus) => void) | null,
  detectionsHandler: null as ((result: VisionFrameResult) => void) | null,
}));

vi.mock("@/services/visionService", () => ({
  visionService: {
    getStatus: mocks.getStatus,
    start: mocks.start,
    stop: mocks.stop,
    pause: mocks.pause,
    resume: mocks.resume,
    getConfig: mocks.getConfig,
    updateConfig: mocks.updateConfig,
    getLatestDetections: mocks.getLatestDetections,
    getCaptureIdentity: mocks.getCaptureIdentity,
    getDiagnostics: mocks.getDiagnostics,
    reportBackendUnavailable: mocks.reportBackendUnavailable,
    applyResourceState: mocks.applyResourceState,
    setResourceBudget: mocks.setResourceBudget,
    onStateChanged: vi.fn((handler: (status: VisionStatus) => void) => {
      mocks.stateHandler = handler;
      return Promise.resolve(() => {});
    }),
    onDetectionsUpdated: vi.fn((handler: (result: VisionFrameResult) => void) => {
      mocks.detectionsHandler = handler;
      return Promise.resolve(() => {});
    }),
  },
}));

const sampleConfig = {
  mode: "NATIVE_SPATIAL_ANALYZER" as const,
  target_fps: 10,
  confidence_threshold: 0.45,
  max_detections: 16,
  enable_motion_detection: true,
  roi: { x: 0, y: 0, width: 1, height: 1 },
  model_id: null,
  model_label: null,
};

function makeStatus(
  sessionId: string | null,
  state: VisionStatus["state"] = "RUNNING",
): VisionStatus {
  return {
    state,
    session_id: sessionId,
    capture_session_id: "cap-1",
    state_reason: "Pipeline ativo.",
    config_requested: sampleConfig,
    config_effective: sampleConfig,
    resource_state: "NORMAL",
    telemetry_unavailable: false,
    frames_analyzed: 4,
    frames_skipped: 0,
    average_latency_ms: 1.25,
    inference_fps: 10,
    allocated_bytes: 2097152,
    revision: 3,
  };
}

function makeFrame(
  sessionId: string,
  overrides: Partial<VisionFrameResult> = {},
): VisionFrameResult {
  return {
    vision_session_id: sessionId,
    capture_session_id: "cap-1",
    capture_session_generation: 1,
    capture_generation: 1,
    frame_sequence: 7,
    source_width: 640,
    source_height: 360,
    mode: "NATIVE_SPATIAL_ANALYZER",
    model_label: "Analisador Espacial Nativo (CPU)",
    latency_ms: 1.5,
    inference_fps: 10,
    scene: { mean_luminance: 0.4, contrast_score: 0.3, motion_ratio: 0.1, edge_density: 0.2 },
    detections: [],
    analyzed_at: "2026-12-08T00:00:00Z",
    ...overrides,
  };
}

// Identidade de autorização vigente da captura correspondente ao quadro
// de `makeFrame` (sessão cap-1, geração 1, processada 1, sequência 7).
function makeIdentity(
  overrides: Partial<CaptureAuthorizationIdentity> = {},
): CaptureAuthorizationIdentity {
  return {
    capture_session_id: "cap-1",
    session_generation: 1,
    processed_generation: 1,
    frame_sequence: 7,
    authorized: true,
    ...overrides,
  };
}

function makeDiagnostics(): VisionDiagnostics {
  return {
    status: makeStatus("vis-1"),
    granted_budget: { ram_bytes: null, vram_bytes: null, max_inference_fps: null },
    estimated_memory_bytes: 2097152,
    recent_errors: [],
  };
}

const flush = async (rounds = 5) => {
  for (let i = 0; i < rounds; i += 1) {
    await new Promise<void>((resolve) => setTimeout(resolve, 0));
  }
};

beforeEach(() => {
  for (const fn of [
    mocks.getStatus,
    mocks.start,
    mocks.stop,
    mocks.pause,
    mocks.resume,
    mocks.getConfig,
    mocks.updateConfig,
    mocks.getLatestDetections,
    mocks.getCaptureIdentity,
    mocks.getDiagnostics,
    mocks.reportBackendUnavailable,
    mocks.applyResourceState,
    mocks.setResourceBudget,
  ]) {
    fn.mockReset();
  }
  mocks.stateHandler = null;
  mocks.detectionsHandler = null;
  mocks.getStatus.mockResolvedValue(makeStatus("vis-1"));
  mocks.getLatestDetections.mockResolvedValue(null);
  mocks.getCaptureIdentity.mockResolvedValue(makeIdentity());
  mocks.getDiagnostics.mockResolvedValue(makeDiagnostics());
  mocks.start.mockResolvedValue(makeStatus("vis-1"));
  mocks.stop.mockResolvedValue(makeStatus(null, "IDLE"));
  mocks.pause.mockResolvedValue(makeStatus("vis-1", "PAUSED"));
  mocks.resume.mockResolvedValue(makeStatus("vis-1"));
  mocks.updateConfig.mockResolvedValue(makeStatus("vis-1"));
  mocks.applyResourceState.mockResolvedValue(makeStatus("vis-1"));
  mocks.setResourceBudget.mockResolvedValue(undefined);
  useVisionStore.setState({
    status: null,
    latestFrame: null,
    diagnostics: null,
    loading: false,
    error: null,
  });
});

describe("useVisionStore (Fase 08.4, itens 9 e 10)", () => {
  it("refresh() e bindEvents() nunca iniciam o processamento", async () => {
    await useVisionStore.getState().refresh();
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    expect(mocks.start).not.toHaveBeenCalled();
    expect(mocks.getStatus).toHaveBeenCalled();
    unbind();
  });

  it("start() e o unico caminho que chama vision_start", async () => {
    await useVisionStore.getState().refresh();
    expect(mocks.start).not.toHaveBeenCalled();
    const ok = await useVisionStore.getState().start(sampleConfig);
    expect(ok).toBe(true);
    expect(mocks.start).toHaveBeenCalledTimes(1);
    expect(mocks.start).toHaveBeenCalledWith(sampleConfig);
  });

  it("resume/updateConfig/applyResourceState/setResourceBudget nao ativam o processamento", async () => {
    await useVisionStore.getState().resume();
    await useVisionStore.getState().updateConfig(sampleConfig);
    await useVisionStore.getState().applyResourceState("NORMAL");
    await useVisionStore.getState().setResourceBudget({
      ram_bytes: null,
      vram_bytes: null,
      max_inference_fps: null,
    });
    expect(mocks.start).not.toHaveBeenCalled();
    expect(mocks.resume).toHaveBeenCalledTimes(1);
    expect(mocks.updateConfig).toHaveBeenCalledWith(sampleConfig);
    expect(mocks.applyResourceState).toHaveBeenCalledWith("NORMAL");
    expect(mocks.setResourceBudget).toHaveBeenCalledTimes(1);
  });

  it("evento de deteccao de sessao revogada e descartado", async () => {
    useVisionStore.setState({ status: makeStatus("vis-1"), latestFrame: null });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    expect(mocks.detectionsHandler).not.toBeNull();
    // Evento tardio de uma sessão que já não é a vigente.
    mocks.detectionsHandler!(makeFrame("vis-99"));
    await flush();
    expect(useVisionStore.getState().latestFrame).toBeNull();
    // Evento da sessão vigente é aceito.
    mocks.detectionsHandler!(makeFrame("vis-1"));
    await flush();
    expect(useVisionStore.getState().latestFrame?.vision_session_id).toBe("vis-1");
    unbind();
  });

  it("evento de deteccao sem sessao conhecida e descartado", async () => {
    useVisionStore.setState({ status: null, latestFrame: null });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    mocks.detectionsHandler!(makeFrame("vis-1"));
    await flush();
    expect(useVisionStore.getState().latestFrame).toBeNull();
    unbind();
  });

  it("evento tardio apos stop() nao republica o quadro antigo", async () => {
    useVisionStore.setState({ status: makeStatus("vis-1"), latestFrame: makeFrame("vis-1") });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    const ok = await useVisionStore.getState().stop();
    expect(ok).toBe(true);
    expect(useVisionStore.getState().status?.state).toBe("IDLE");
    expect(useVisionStore.getState().latestFrame).toBeNull();
    mocks.detectionsHandler!(makeFrame("vis-1"));
    await flush();
    expect(useVisionStore.getState().latestFrame).toBeNull();
    unbind();
  });

  it("refresh() descarta quadro cuja sessao difere do status", async () => {
    mocks.getStatus.mockResolvedValue(makeStatus("vis-2"));
    mocks.getLatestDetections.mockResolvedValue(makeFrame("vis-1"));
    await useVisionStore.getState().refresh();
    expect(useVisionStore.getState().status?.session_id).toBe("vis-2");
    expect(useVisionStore.getState().latestFrame).toBeNull();
  });

  it("refresh() mantem quadro cuja sessao e a vigente", async () => {
    mocks.getStatus.mockResolvedValue(makeStatus("vis-2"));
    mocks.getLatestDetections.mockResolvedValue(makeFrame("vis-2"));
    await useVisionStore.getState().refresh();
    expect(useVisionStore.getState().latestFrame?.vision_session_id).toBe("vis-2");
  });
});

describe("useVisionStore — item 7.2 da auditoria da Fase 08.6 (autorizacao dos eventos visuais)", () => {
  it("evento com autorizacao vigente correspondente e aceito e carrega identidade verificavel", async () => {
    useVisionStore.setState({ status: makeStatus("vis-1"), latestFrame: null });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    const frame = makeFrame("vis-1");
    mocks.detectionsHandler!(frame);
    await flush();
    const accepted = useVisionStore.getState().latestFrame;
    expect(accepted?.vision_session_id).toBe("vis-1");
    // O resultado publicado carrega a identidade de autorização
    // verificável: geração da sessão de captura validada.
    expect(accepted?.capture_session_id).toBe("cap-1");
    expect(accepted?.capture_session_generation).toBe(1);
    expect(accepted?.capture_generation).toBe(1);
    expect(mocks.getCaptureIdentity).toHaveBeenCalled();
    unbind();
  });

  it("evento em transito com autorizacao expirada e descartado e invalida o quadro armazenado", async () => {
    useVisionStore.setState({ status: makeStatus("vis-1"), latestFrame: makeFrame("vis-1") });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    // Captura revogada entre a validação e a entrega: sem identidade
    // vigente, o evento em trânsito não pode ser aceito.
    mocks.getCaptureIdentity.mockResolvedValue(null);
    const inTransit = makeFrame("vis-1", {
      frame_sequence: 8,
      analyzed_at: "2026-12-08T00:00:01Z",
    });
    mocks.detectionsHandler!(inTransit);
    await flush();
    expect(useVisionStore.getState().latestFrame).toBeNull();
    unbind();
  });

  it("evento com identidade de autorizacao divergente e descartado", async () => {
    useVisionStore.setState({ status: makeStatus("vis-1"), latestFrame: null });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    // Nova geração da sessão de captura: a identidade carregada pelo
    // evento não corresponde mais à autorização vigente.
    mocks.getCaptureIdentity.mockResolvedValue(makeIdentity({ session_generation: 2 }));
    mocks.detectionsHandler!(makeFrame("vis-1"));
    await flush();
    expect(useVisionStore.getState().latestFrame).toBeNull();
    // Geração processada divergente (reconfiguração entre validação e
    // entrega) também descarta o evento.
    mocks.getCaptureIdentity.mockResolvedValue(makeIdentity({ processed_generation: 2 }));
    mocks.detectionsHandler!(makeFrame("vis-1"));
    await flush();
    expect(useVisionStore.getState().latestFrame).toBeNull();
    // Autorização vigente negada (`authorized: false`) descarta.
    mocks.getCaptureIdentity.mockResolvedValue(makeIdentity({ authorized: false }));
    mocks.detectionsHandler!(makeFrame("vis-1"));
    await flush();
    expect(useVisionStore.getState().latestFrame).toBeNull();
    unbind();
  });

  it("falha na verificacao da autorizacao nao aceita o evento nem limpa o quadro armazenado", async () => {
    const stored = makeFrame("vis-1");
    useVisionStore.setState({ status: makeStatus("vis-1"), latestFrame: stored });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    // IPC indisponível: a autorização não pôde ser verificada — falha
    // fechada para o evento, sem tocar no quadro armazenado (a falha
    // é da verificação, não da origem).
    mocks.getCaptureIdentity.mockRejectedValue(new Error("IPC indisponivel"));
    mocks.detectionsHandler!(
      makeFrame("vis-1", { frame_sequence: 8, analyzed_at: "2026-12-08T00:00:01Z" }),
    );
    await flush();
    expect(useVisionStore.getState().latestFrame).toBe(stored);
    unbind();
  });

  it("evento superado enquanto a verificacao estava pendente nao e republicado", async () => {
    useVisionStore.setState({ status: makeStatus("vis-1"), latestFrame: makeFrame("vis-1") });
    const unbind = useVisionStore.getState().bindEvents();
    await flush();
    // A verificação do evento mais antigo ainda está pendente quando
    // um quadro mais novo já foi aceito: a aceitação tardia não pode
    // republicar o evento superado.
    mocks.getCaptureIdentity.mockResolvedValue(makeIdentity({ frame_sequence: 10 }));
    mocks.detectionsHandler!(
      makeFrame("vis-1", { frame_sequence: 8, analyzed_at: "2026-12-08T00:00:01Z" }),
    );
    useVisionStore.setState({
      latestFrame: makeFrame("vis-1", {
        frame_sequence: 9,
        analyzed_at: "2026-12-08T00:00:02Z",
      }),
    });
    await flush();
    expect(useVisionStore.getState().latestFrame?.frame_sequence).toBe(9);
    unbind();
  });
});

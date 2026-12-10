import { create } from "zustand";
import { isTauriRuntime } from "@/shared/backendBridge";
import { resourcesApi } from "@/services/resourcesApi";
import { useBackendStore } from "@/stores/useBackendStore";
import type { VisualCaptureState } from "@/shared/backendBridge";
import type { ConsumerModuleEntry } from "@/types/resources";
import {
  OverlayContractError,
  overlayService,
  subscribeOverlayEvents,
} from "@/services/overlayService";
import {
  OverlayConfigSchema,
  OverlayPositionRequestSchema,
  isStaleGeometry,
  isStaleSnapshot,
} from "@/shared/overlayContracts";
import type { ResourcePressure } from "@/types/capture";
import type {
  OverlayCapabilities,
  OverlayConfig,
  OverlayDiagnostics,
  OverlayEventPayload,
  OverlayGeometry,
  OverlayMode,
  OverlayPositionRequest,
  OverlaySessionInfo,
  OverlaySnapshot,
  OverlayState,
  OverlayStatus,
} from "@/types/overlay";
import { defaultOverlayConfig } from "@/types/overlay";

/**
 * Fase 09.2 (§8) — estimativa de RAM do overlay (50 MiB): a mesma do
 * Rust (`ESTIMATED_OVERLAY_RAM_BYTES`). É estimativa, não medição — o
 * coletor corrigido (§12) deve confirmar se ela corresponde ao custo
 * real da segunda janela WebView.
 */
const ESTIMATED_OVERLAY_RAM_MB = 50;
const BYTES_PER_MIB = 1024 * 1024;

/** ID da sessão vigente do backend (mesma fonte da store de captura). */
function backendSessionId(): string | null {
  const backend = useBackendStore.getState();
  return backend.snapshot.instanceId ?? backend.telemetryChain.backendSessionId ?? null;
}

/** Última concessão aplicada (ordenação por revisão, §8.2). */
let lastOverlayBudgetRevision: number | null = null;
let lastOverlayBackendSessionId: string | null = null;

/**
 * Fase 09.2 (§8) — informa ao Resource Registry o estado real da sessão
 * de overlay (`POST /consumers/floating_overlay/state`). Fire-and-forget:
 * falha (backend fora do ar, web) nunca quebra o overlay. Só envia quando
 * o quarteto (estado, sessão, geração, valores) muda. A resposta é a
 * entrada do consumidor `floating_overlay` — com a concessão do engine
 * (`granted_ram_mb`, `budget_revision`).
 */
let lastReportedFloatingOverlayKey = "";
function reportFloatingOverlayState(
  state: VisualCaptureState,
  sessionId: string | null,
  sessionGeneration: number | null,
): void {
  const key = `${state}:${sessionId ?? ""}:${sessionGeneration ?? ""}`;
  if (key === lastReportedFloatingOverlayKey) return;
  lastReportedFloatingOverlayKey = key;
  void resourcesApi
    .reportFloatingOverlayState({
      state,
      ram_mb: ESTIMATED_OVERLAY_RAM_MB,
      vram_mb: 0,
      session_id: sessionId,
      vram_estimated: false,
      session_generation: sessionGeneration,
    })
    .catch(() => {});
}

/**
 * Fase 09.2 (§8) — negociação da concessão do overlay ANTES do início:
 * (1) INITIALIZING no Resource Registry com a estimativa (50 MiB);
 * (2) concessão aplicada ao Rust com identidade completa
 * (`backend_session_id` + `budget_revision` + `admission_id`);
 * (3) SÓ ENTÃO o IPC de início. Sem concessão conhecida que cubra a
 * estimativa, o início é recusado — nunca se cria janela sem orçamento
 * confiável. Backend indisponível → fallback local EXPLÍCITO (teto de
 * referência, marcado como LOCAL_FALLBACK, nunca como concessão real).
 */
async function negotiateOverlayStart(
  admissionId: string,
): Promise<{ ok: true } | { ok: false; reason: string }> {
  const originBackendSessionId = backendSessionId();
  let entry: ConsumerModuleEntry | null = null;
  try {
    entry = await resourcesApi.reportFloatingOverlayState({
      state: "INITIALIZING",
      ram_mb: ESTIMATED_OVERLAY_RAM_MB,
      vram_mb: 0,
      session_id: null,
      vram_estimated: false,
      session_generation: null,
    });
  } catch {
    entry = null;
  }
  if (entry === null) {
    // Backend indisponível: fallback local explícito (§7.2).
    try {
      const res = await overlayService.setResourceBudget({ local_fallback: true });
      if (res.outcome === "applied") {
        useOverlayStore.setState({ grantState: "LOCAL_FALLBACK" });
        return { ok: true };
      }
      useOverlayStore.setState({ grantState: "UNAVAILABLE" });
      return { ok: false, reason: "Backend indisponível e o fallback local não foi aplicado." };
    } catch (err) {
      useOverlayStore.setState({ grantState: "UNAVAILABLE" });
      return { ok: false, reason: extractErrorMessage(err, "Backend indisponível.") };
    }
  }
  const entryRevision =
    typeof entry.budget_revision === "number" && entry.budget_revision > 0
      ? entry.budget_revision
      : null;
  // Concessão obsoleta (§7.2): revisão menor que a última aplicada do
  // MESMO backend é resposta atrasada; de instância NOVA, a sequência
  // recomeçou e a revisão menor é aceita (mesmo padrão de
  // `isStaleBudgetGrant` da captura).
  const stale =
    lastOverlayBudgetRevision !== null &&
    entryRevision !== null &&
    !(
      originBackendSessionId !== null &&
      lastOverlayBackendSessionId !== null &&
      originBackendSessionId !== lastOverlayBackendSessionId
    ) &&
    entryRevision < lastOverlayBudgetRevision;
  if (stale) {
    useOverlayStore.setState({ grantState: "STALE" });
    return {
      ok: false,
      reason: "Concessão obsoleta: o backend reiniciou ou a revisão é menor que a última aplicada — negociação recusada.",
    };
  }
  if (entry.granted_ram_mb < ESTIMATED_OVERLAY_RAM_MB) {
    useOverlayStore.setState({ grantState: "REJECTED" });
    return {
      ok: false,
      reason:
        `Orçamento insuficiente para iniciar o overlay: estimados ${ESTIMATED_OVERLAY_RAM_MB} MiB de RAM, ` +
        `concedidos ${entry.granted_ram_mb} MiB.`,
    };
  }
  const res = await overlayService.setResourceBudget({
    ram_bytes: Math.round(entry.granted_ram_mb * BYTES_PER_MIB),
    vram_bytes: Math.round(entry.granted_vram_mb * BYTES_PER_MIB),
    budget_revision: entryRevision,
    backend_session_id: originBackendSessionId,
    admission_id: admissionId,
  });
  if (res.outcome !== "applied") {
    useOverlayStore.setState({ grantState: "REJECTED" });
    return {
      ok: false,
      reason: `Não foi possível aplicar o orçamento concedido ao Overlay Manager (resultado: ${res.outcome}); início recusado.`,
    };
  }
  lastOverlayBudgetRevision = entryRevision;
  lastOverlayBackendSessionId = originBackendSessionId;
  useOverlayStore.setState({ grantState: "NEGOTIATED" });
  return { ok: true };
}

function extractErrorMessage(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === "string" && err.trim()) return err;
  if (err && typeof err === "object") {
    const rec = err as Record<string, unknown>;
    if (typeof rec["message"] === "string" && rec["message"].trim()) {
      return typeof rec["code"] === "string"
        ? `[${rec["code"]}] ${rec["message"]}`
        : rec["message"];
    }
    if (typeof rec["error"] === "string" && rec["error"].trim()) return rec["error"];
  }
  return fallback;
}

/**
 * Frequência conservadora (seção 16/17.1): sem telemetria confiável, o
 * overlay opera no máximo a 1 Hz (perfil Minimal) — nunca presume
 * normalidade nem inventa taxa maior.
 */
const CONSERVATIVE_UPDATE_HZ = 1;

export interface OverlayStoreState {
  available: boolean;
  capabilities: OverlayCapabilities | null;
  status: OverlayStatus | null;
  session: OverlaySessionInfo | null;
  overlayState: OverlayState;
  configRequested: OverlayConfig;
  configEffective: OverlayConfig;
  latestSnapshot: OverlaySnapshot | null;
  geometry: OverlayGeometry | null;
  /** Visibilidade efetiva (confirmada pelo Rust). */
  visible: boolean;
  /** Visibilidade solicitada pelo usuário (intenção, para a recuperação). */
  visibilityRequested: boolean;
  /** Ocultação manual: recuperação de recursos NUNCA restaura sozinha. */
  manuallyHidden: boolean;
  interactionMode: OverlayMode;
  resourcePressure: ResourcePressure | null;
  /** Motivos de restrição ativos (histórico curto, para diagnóstico). */
  resourceRestrictions: string[];
  /** Frequência efetiva de atualização dos indicadores (Hz), nula quando indisponível. */
  effectiveUpdateHz: number | null;
  diagnostics: OverlayDiagnostics | null;
  error: string | null;
  lastError: string | null;
  revision: number;
  /** Eventos descartados por sessão/generation/sequência antiga. */
  discardedEvents: number;
  /**
   * Fase 09.2 (§7.2/§8) — estado da negociação da concessão do overlay:
   * UNKNOWN (nenhuma negociação), PENDING (negociando), NEGOTIATED
   * (concessão real aplicada), LOCAL_FALLBACK (backend indisponível —
   * teto de referência local, nunca apresentado como concessão real),
   * REJECTED (concessão recusada/descartada ou insuficiente),
   * STALE (resposta obsoleta de backend anterior ou revisão menor),
   * UNAVAILABLE (backend indisponível e sem fallback aplicável).
   */
  grantState:
    | "UNKNOWN"
    | "PENDING"
    | "NEGOTIATED"
    | "LOCAL_FALLBACK"
    | "REJECTED"
    | "STALE"
    | "UNAVAILABLE";
  /** Snapshots repetidos coalescidos (nunca republicados). */
  coalescedSnapshots: number;
  /** Telemetria defasada/indisponível → indicador de indisponibilidade, nunca 0%. */
  telemetryUnavailable: boolean;
  /** Backend Python desconectado → política conservadora local. */
  backendUnavailable: boolean;
  conservativePolicyActive: boolean;
  /** Origem autorizada disponível (falso quando minimizada/fechada). */
  sourceAvailable: boolean;
  loading: boolean;
  actionBusy: boolean;
  /** Sequência do último snapshot aceito (ordenação monotônica). */
  lastSnapshotSequence: number;

  applyOverlayEvent: (payload: OverlayEventPayload) => void;
  refreshAll: () => Promise<void>;
  refreshDiagnostics: () => Promise<void>;
  startOverlay: (
    windowId: string,
    config: OverlayConfig | null,
    authorized: boolean,
  ) => Promise<void>;
  stopOverlay: () => Promise<void>;
  showOverlay: () => Promise<boolean>;
  hideOverlay: () => Promise<boolean>;
  setMode: (mode: OverlayMode) => Promise<boolean>;
  updateConfig: (config: OverlayConfig) => Promise<boolean>;
  setPosition: (position: OverlayPositionRequest) => Promise<boolean>;
  /**
   * Revalida a sessão contra a identidade de autorização VIGENTE
   * (`overlay_get_authorization_identity`). Falha fechada: sem
   * identidade, com identidade divergente ou com autorização revogada,
   * a sessão local é invalidada e o retorno é `false`. Usado antes de
   * mostrar/restaurar o overlay e após eventos de revogação.
   */
  revalidateAuthorization: () => Promise<boolean>;
  /** Política local de pressão de recursos (seção 17.1). */
  applyResourcePressure: (pressure: ResourcePressure) => void;
  /** Backend desconectado → política conservadora (1 Hz, telemetria indisponível). */
  setBackendUnavailable: (unavailable: boolean) => void;
  clearError: () => void;
}

let subscriberCount = 0;
let activeUnsub: (() => void) | null = null;
let initGeneration = 0;
let loadInFlight = false;
/** Geração local de operações (start/stop): invalida IPC antigo em voo. */
let operationGeneration = 0;
/** Start em voo (single-flight): dois starts simultâneos → uma sessão. */
let startInFlight: Promise<void> | null = null;

function initialState(): Omit<
  OverlayStoreState,
  | "applyOverlayEvent"
  | "refreshAll"
  | "refreshDiagnostics"
  | "startOverlay"
  | "stopOverlay"
  | "showOverlay"
  | "hideOverlay"
  | "setMode"
  | "updateConfig"
  | "setPosition"
  | "revalidateAuthorization"
  | "applyResourcePressure"
  | "setBackendUnavailable"
  | "clearError"
> {
  return {
    available: false,
    capabilities: null,
    status: null,
    session: null,
    overlayState: "IDLE",
    configRequested: defaultOverlayConfig(),
    configEffective: defaultOverlayConfig(),
    latestSnapshot: null,
    geometry: null,
    visible: false,
    visibilityRequested: false,
    manuallyHidden: false,
    interactionMode: "Informative",
    resourcePressure: null,
    resourceRestrictions: [],
    effectiveUpdateHz: null,
    diagnostics: null,
    error: null,
    lastError: null,
    revision: 0,
    discardedEvents: 0,
    grantState: "UNKNOWN",
    coalescedSnapshots: 0,
    telemetryUnavailable: false,
    backendUnavailable: false,
    conservativePolicyActive: false,
    sourceAvailable: false,
    loading: false,
    actionBusy: false,
    lastSnapshotSequence: 0,
  };
}

/** Aplica um `OverlayStatus` do Rust ao estado (fonte de verdade). */
function applyStatus(
  set: (partial: Partial<OverlayStoreState>) => void,
  status: OverlayStatus,
  prev: OverlayStoreState,
): void {
  set({
    status,
    session: status.session,
    overlayState: status.state,
    configRequested: status.config_requested,
    configEffective: status.config_effective,
    geometry: status.geometry,
    visible: status.visible,
    interactionMode: status.mode,
    resourcePressure: status.resource_pressure,
    effectiveUpdateHz: status.effective_update_hz,
    telemetryUnavailable: status.telemetry_unavailable,
    sourceAvailable: status.session !== null,
    revision: Math.max(prev.revision, status.revision),
  });
}

export const useOverlayStore = create<OverlayStoreState>((set, get) => ({
  ...initialState(),

  applyOverlayEvent: (payload) => {
    const state = get();
    const discard = () => set((prev) => ({ discardedEvents: prev.discardedEvents + 1 }));

    // Resposta/evento antigo: descartado. A revisão só avança; um evento
    // com revisão menor que a atual nunca sobrescreve dados mais recentes.
    if (payload.revision < state.revision) {
      discard();
      return;
    }
    // Evento de outra sessão: a sessão anterior nunca afeta a atual —
    // nem um `session-ended` tardio da sessão anterior pode limpar a
    // sessão nova. Vale para TODOS os tipos de evento, inclusive os de
    // segurança: a revogação de uma sessão antiga não encerra a nova.
    if (
      payload.session_id !== null &&
      state.session !== null &&
      payload.session_id !== state.session.session_id
    ) {
      discard();
      return;
    }
    // Geração antiga da sessão vigente: descartado (operação anterior).
    if (state.session !== null && payload.generation < state.session.generation) {
      discard();
      return;
    }

    switch (payload.event) {
      case "state-changed": {
        set((prev) => {
          const next: Partial<OverlayStoreState> = {
            revision: Math.max(prev.revision, payload.revision),
            overlayState: payload.state,
          };
          if (payload.state === "VISIBLE" || payload.state === "INTERACTIVE") {
            next.visible = true;
            if (payload.state === "INTERACTIVE") next.interactionMode = "Interactive";
          } else if (
            payload.state === "HIDDEN" ||
            payload.state === "SUSPENDED" ||
            payload.state === "STOPPED" ||
            payload.state === "STOPPING"
          ) {
            next.visible = false;
            // Suspensão/ocultação desativa o modo interativo.
            if (prev.interactionMode === "Interactive") next.interactionMode = "Informative";
          }
          if (prev.session) {
            next.session = { ...prev.session, state: payload.state };
          }
          if (payload.state === "STOPPED" || payload.state === "ERROR") {
            // Encerramento confirmado: sem sessão, não há o que exibir.
            if (payload.state === "STOPPED") {
              next.session = null;
              next.latestSnapshot = null;
              next.geometry = null;
              next.lastSnapshotSequence = 0;
              next.sourceAvailable = false;
            }
          }
          return next;
        });
        break;
      }

      case "snapshot-updated": {
        // Sem sessão vigente, nenhum snapshot é aceito.
        if (state.session === null) {
          discard();
          return;
        }
        const snapshot = payload.snapshot;
        if (
          snapshot.overlay_session_id !== state.session.session_id ||
          snapshot.generation !== state.session.generation
        ) {
          discard();
          return;
        }
        // Snapshot repetido ou mais antigo: coalescido, nunca republicado.
        if (state.latestSnapshot !== null && isStaleSnapshot(state.latestSnapshot, snapshot)) {
          set((prev) => ({ coalescedSnapshots: prev.coalescedSnapshots + 1 }));
          return;
        }
        // Oculto ou suspenso: consumo reduzido — atualizações suspensas
        // enquanto a interface não está visível (seção 16/18).
        if (state.overlayState === "HIDDEN" || state.overlayState === "SUSPENDED") {
          set((prev) => ({ coalescedSnapshots: prev.coalescedSnapshots + 1 }));
          return;
        }
        set((prev) => {
          const next: Partial<OverlayStoreState> = {
            revision: Math.max(prev.revision, payload.revision),
            latestSnapshot: snapshot,
            lastSnapshotSequence: snapshot.sequence,
            resourcePressure: snapshot.resource_pressure,
            telemetryUnavailable: !snapshot.telemetry_available || snapshot.telemetry_stale,
            sourceAvailable: snapshot.source_status === "AVAILABLE",
          };
          // Origem minimizada: ocultar o overlay (a sessão é preservada
          // para revalidar antes de mostrar de novo).
          if (snapshot.source_status === "MINIMIZED") {
            next.visible = false;
            next.overlayState = "HIDDEN";
          }
          // Origem indisponível/fechada: desativa o modo interativo.
          if (snapshot.source_status !== "AVAILABLE" && prev.interactionMode === "Interactive") {
            next.interactionMode = "Informative";
          }
          if (snapshot.source_status === "CLOSED") {
            next.sourceAvailable = false;
          }
          return next;
        });
        break;
      }

      case "geometry-changed": {
        if (state.session === null) {
          discard();
          return;
        }
        // Geometria defasada: revisão menor ou igual à aceita é descartada.
        if (
          state.geometry !== null &&
          isStaleGeometry(state.geometry.revision, payload.geometry.revision)
        ) {
          discard();
          return;
        }
        set((prev) => ({
          revision: Math.max(prev.revision, payload.revision),
          geometry: payload.geometry,
        }));
        break;
      }

      case "configuration-changed": {
        set((prev) => ({
          revision: Math.max(prev.revision, payload.revision),
          configEffective: payload.config,
        }));
        break;
      }

      case "authorization-revoked": {
        // Evento de segurança: nunca descartado por agrupamento. A
        // sessão é invalidada IMEDIATAMENTE (ocultação + invalidação),
        // sem restauração automática.
        set((prev) => ({
          revision: Math.max(prev.revision, payload.revision),
          session: null,
          latestSnapshot: null,
          geometry: null,
          lastSnapshotSequence: 0,
          overlayState: "STOPPED",
          visible: false,
          visibilityRequested: false,
          sourceAvailable: false,
          interactionMode: "Informative",
          error: payload.reason,
          lastError: payload.reason,
        }));
        break;
      }

      case "resource-constrained": {
        set((prev) => {
          const next: Partial<OverlayStoreState> = {
            revision: Math.max(prev.revision, payload.revision),
            resourcePressure: payload.pressure,
            effectiveUpdateHz: payload.effective_update_hz,
            resourceRestrictions: [...prev.resourceRestrictions, payload.reason].slice(-20),
          };
          if (payload.pressure === "CRITICAL") {
            // Pressão crítica: suspender/ocultar (seção 17.1). A sessão é
            // preservada — a recuperação respeita a visibilidade solicitada.
            next.overlayState = "SUSPENDED";
            next.visible = false;
          } else if (
            (payload.pressure === "RECOVERING" || payload.pressure === "NORMAL") &&
            prev.overlayState === "SUSPENDED" &&
            prev.visibilityRequested &&
            !prev.manuallyHidden &&
            prev.session !== null
          ) {
            // Recuperação: respeita a visibilidade solicitada; nunca
            // restaura uma interface cuja ocultação foi manual.
            next.overlayState = "VISIBLE";
            next.visible = true;
          }
          return next;
        });
        break;
      }

      case "session-ended": {
        // Evento de segurança: nunca descartado por agrupamento.
        set((prev) => ({
          revision: Math.max(prev.revision, payload.revision),
          session: null,
          latestSnapshot: null,
          geometry: null,
          lastSnapshotSequence: 0,
          overlayState: "STOPPED",
          visible: false,
          visibilityRequested: false,
          sourceAvailable: false,
          interactionMode: "Informative",
        }));
        break;
      }

      case "error": {
        // Evento de segurança: nunca descartado por agrupamento.
        // Detalhes completos ficam na janela principal; aqui só o resumo.
        set((prev) => ({
          revision: Math.max(prev.revision, payload.revision),
          overlayState: "ERROR",
          error: payload.reason,
          lastError: payload.reason,
        }));
        break;
      }
    }
  },

  refreshAll: async () => {
    if (loadInFlight) return;
    loadInFlight = true;
    const capturedGen = initGeneration;
    set({ loading: true, error: null });
    try {
      // Fase 09.1 (§18): o `getStatus` já carrega as duas configs
      // (solicitada e efetiva) — o `getConfig` separado era descartado
      // e custava 1 IPC por refresh.
      const [capabilities, status] = await Promise.all([
        overlayService.getCapabilities(),
        overlayService.getStatus(),
      ]);
      if (capturedGen !== initGeneration) return;
      // Snapshot sob demanda e opcional: sem sessão ativa o Rust pode
      // não ter snapshot — a falha aqui não invalida o resto.
      let snapshot: OverlaySnapshot | null = null;
      try {
        snapshot = await overlayService.getSnapshot();
      } catch {
        snapshot = null;
      }
      if (capturedGen !== initGeneration) return;
      const prev = get();
      if (status.revision < prev.revision) {
        set({ loading: false });
        return;
      }
      set((prevState) => {
        const next: Partial<OverlayStoreState> = {
          available: capabilities.supported,
          capabilities,
          loading: false,
          revision: Math.max(prevState.revision, status.revision),
        };
        applyStatus((partial) => Object.assign(next, partial), status, prevState);
        if (snapshot !== null && status.session !== null) {
          if (
            snapshot.overlay_session_id === status.session.session_id &&
            snapshot.generation === status.session.generation &&
            (prevState.latestSnapshot === null ||
              !isStaleSnapshot(prevState.latestSnapshot, snapshot))
          ) {
            next.latestSnapshot = snapshot;
            next.lastSnapshotSequence = snapshot.sequence;
            next.telemetryUnavailable = !snapshot.telemetry_available || snapshot.telemetry_stale;
            next.sourceAvailable = snapshot.source_status === "AVAILABLE";
          }
        }
        return next;
      });
    } catch (err) {
      if (capturedGen !== initGeneration) return;
      set({
        loading: false,
        available: false,
        error: extractErrorMessage(err, "Erro ao carregar overlay."),
      });
    } finally {
      loadInFlight = false;
    }
  },

  refreshDiagnostics: async () => {
    try {
      const diagnostics = await overlayService.getDiagnostics();
      set((prev) => {
        if (diagnostics.revision < prev.revision) return {};
        return {
          diagnostics,
          revision: Math.max(prev.revision, diagnostics.revision),
        };
      });
    } catch (err) {
      set({ error: extractErrorMessage(err, "Erro ao carregar diagnósticos do overlay.") });
    }
  },

  startOverlay: async (windowId, config, authorized) => {
    // Single-flight: dois starts simultâneos compartilham a mesma
    // promise — uma única sessão (seção 26.1).
    if (startInFlight !== null) return startInFlight;
    const run = (async (): Promise<void> => {
      if (get().actionBusy) return;
      set({ actionBusy: true, error: null, overlayState: "VALIDATING" });
      const opGen = ++operationGeneration;
      // Validação local ANTES de qualquer IPC: início sem autorização
      // (ou sem janela, ou com configuração inválida) não cria sessão
      // nem reserva recursos.
      try {
        if (typeof windowId !== "string" || windowId.trim() === "") {
          throw new OverlayContractError(
            "overlay_start",
            "identificador da janela não pode estar vazio",
          );
        }
        if (!authorized) {
          throw new OverlayContractError(
            "overlay_start",
            "o overlay exige autorização explícita do usuário para a origem",
          );
        }
        if (config !== null) {
          const checked = OverlayConfigSchema.safeParse(config);
          if (!checked.success) {
            throw new OverlayContractError(
              "overlay_start",
              `configuração inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
            );
          }
        }
      } catch (err) {
        set({
          actionBusy: false,
          overlayState: "IDLE",
          error: extractErrorMessage(err, "Erro ao iniciar overlay."),
        });
        throw err;
      }
      const requested = config ?? defaultOverlayConfig();
      // Fase 09.2 (§8): admissão explícita ANTES de qualquer negociação
      // — o Admission ID é cunhado pelo Rust e vincula a concessão
      // pré-sessão e o início. Falha no registro aborta o início.
      let admissionId: string | null = null;
      try {
        set({ grantState: "PENDING" });
        admissionId = await overlayService.requestAdmission(windowId, authorized);
        const negotiation = await negotiateOverlayStart(admissionId);
        if (!negotiation.ok) {
          // Negociação recusada: invalida a tentativa (a reserva não
          // pode ser transferida) e recusa o início.
          await overlayService.cancelAdmission(admissionId).catch(() => {});
          throw new Error(negotiation.reason);
        }
        if (opGen !== operationGeneration) {
          await overlayService.cancelAdmission(admissionId).catch(() => {});
          return;
        }
      } catch (err) {
        if (opGen !== operationGeneration) return;
        set({
          actionBusy: false,
          overlayState: "ERROR",
          error: extractErrorMessage(err, "Erro ao negociar o overlay."),
          lastError: extractErrorMessage(err, "Erro ao negociar o overlay."),
        });
        throw err;
      }
      try {
        const session = await overlayService.start(windowId, requested, authorized, admissionId);
        // Outra operação (stop/start) aconteceu no meio: o resultado é
        // antigo e não pode ser aplicado à sessão vigente.
        if (opGen !== operationGeneration) return;
        set((prev) => ({
          session,
          overlayState: session.state,
          configRequested: requested,
          revision: Math.max(prev.revision, session.generation),
          visibilityRequested: true,
          manuallyHidden: false,
          sourceAvailable: true,
          actionBusy: false,
        }));
        // Sessão criada: a reserva é vinculada à sessão real (id +
        // geração) no registro.
        reportFloatingOverlayState("ACTIVE", session.session_id, session.generation);
        // Sincroniza status/config/geometria confirmados pelo Rust.
        await get().refreshAll();
        if (opGen !== operationGeneration) return;
        set({ actionBusy: false });
      } catch (err) {
        if (opGen !== operationGeneration) return;
        // Falha de criação da janela → limpeza completa (seção 26.1):
        // sem sessão parcial, sem snapshot, sem geometria. A tentativa
        // é invalidada e a reserva liberada (ENDED) — uma só vez.
        if (admissionId !== null) {
          await overlayService.cancelAdmission(admissionId).catch(() => {});
          reportFloatingOverlayState("ENDED", null, null);
        }
        set({
          actionBusy: false,
          session: null,
          latestSnapshot: null,
          geometry: null,
          lastSnapshotSequence: 0,
          overlayState: "ERROR",
          visible: false,
          visibilityRequested: false,
          sourceAvailable: false,
          error: extractErrorMessage(err, "Erro ao iniciar overlay."),
          lastError: extractErrorMessage(err, "Erro ao iniciar overlay."),
        });
        throw err;
      }
    })();
    startInFlight = run;
    try {
      await run;
    } finally {
      if (startInFlight === run) startInFlight = null;
    }
  },

  stopOverlay: async () => {
    if (get().actionBusy) return;
    set({ actionBusy: true, error: null, overlayState: "STOPPING" });
    const opGen = ++operationGeneration;
    const stopping = get().session;
    try {
      await overlayService.stop();
      if (opGen !== operationGeneration) return;
      // Encerramento libera os recursos: sessão, snapshot e geometria
      // são invalidados; listeners são removidos pela assinatura.
      // Fase 09.1 (§18): a revisão NÃO é incrementada localmente — a
      // revisão oficial do Rust é a única que avança.
      set((prev) => ({
        ...initialState(),
        available: prev.available,
        capabilities: prev.capabilities,
        configRequested: prev.configRequested,
        configEffective: prev.configEffective,
        overlayState: "STOPPED",
        revision: prev.revision,
        actionBusy: false,
      }));
      // Encerrou: libera a reserva no registro (ENDED) e volta o estado
      // da concessão para UNKNOWN.
      if (stopping !== null) {
        reportFloatingOverlayState("ENDED", stopping.session_id, stopping.generation);
      }
    } catch (err) {
      if (opGen !== operationGeneration) return;
      set({
        actionBusy: false,
        overlayState: get().session !== null ? get().overlayState : "ERROR",
        error: extractErrorMessage(err, "Erro ao encerrar overlay."),
      });
      throw err;
    }
  },

  showOverlay: async () => {
    const state = get();
    if (state.session === null) {
      set({ error: "Nenhuma sessão de overlay ativa para exibir." });
      return false;
    }
    if (state.manuallyHidden) {
      // Mostrar após ocultação manual é ação explícita: limpa o flag.
    }
    set({ actionBusy: true, error: null });
    const opGen = ++operationGeneration;
    try {
      // Revalidar a autorização vigente antes de mostrar: uma sessão
      // revogada entre a criação e a exibição não reaparece.
      const authorized = await get().revalidateAuthorization();
      if (!authorized || opGen !== operationGeneration) {
        set({ actionBusy: false });
        return false;
      }
      const status = await overlayService.show();
      if (opGen !== operationGeneration) return false;
      set((prev) => {
        const next: Partial<OverlayStoreState> = { actionBusy: false };
        applyStatus((partial) => Object.assign(next, partial), status, prev);
        next.visibilityRequested = true;
        next.manuallyHidden = false;
        return next;
      });
      return true;
    } catch (err) {
      if (opGen !== operationGeneration) return false;
      set({
        actionBusy: false,
        error: extractErrorMessage(err, "Erro ao exibir overlay."),
      });
      return false;
    }
  },

  hideOverlay: async () => {
    if (get().session === null) {
      set({ error: "Nenhuma sessão de overlay ativa para ocultar." });
      return false;
    }
    set({ actionBusy: true, error: null });
    const opGen = ++operationGeneration;
    try {
      const status = await overlayService.hide();
      if (opGen !== operationGeneration) return false;
      set((prev) => {
        const next: Partial<OverlayStoreState> = { actionBusy: false };
        applyStatus((partial) => Object.assign(next, partial), status, prev);
        // Ocultação manual: a recuperação de recursos nunca restaura.
        next.visibilityRequested = false;
        next.manuallyHidden = true;
        return next;
      });
      return true;
    } catch (err) {
      if (opGen !== operationGeneration) return false;
      set({
        actionBusy: false,
        error: extractErrorMessage(err, "Erro ao ocultar overlay."),
      });
      return false;
    }
  },

  setMode: async (mode) => {
    const state = get();
    if (state.session === null) {
      set({ error: "Nenhuma sessão de overlay ativa para alterar o modo." });
      return false;
    }
    // Modo interativo exige origem disponível (seção 8): quando a janela
    // autorizada deixa de estar disponível, o interativo é desativado.
    if (mode === "Interactive" && !state.sourceAvailable) {
      set({ error: "Modo interativo indisponível: a origem autorizada não está disponível." });
      return false;
    }
    set({ actionBusy: true, error: null });
    const opGen = ++operationGeneration;
    try {
      const status = await overlayService.setMode(mode);
      if (opGen !== operationGeneration) return false;
      set((prev) => {
        const next: Partial<OverlayStoreState> = { actionBusy: false };
        applyStatus((partial) => Object.assign(next, partial), status, prev);
        next.interactionMode = mode;
        return next;
      });
      return true;
    } catch (err) {
      if (opGen !== operationGeneration) return false;
      set({
        actionBusy: false,
        error: extractErrorMessage(err, "Erro ao alterar modo do overlay."),
      });
      return false;
    }
  },

  updateConfig: async (config) => {
    const checked = OverlayConfigSchema.safeParse(config);
    if (!checked.success) {
      set({
        error: `Configuração inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
      });
      return false;
    }
    set({ actionBusy: true, error: null });
    const opGen = ++operationGeneration;
    try {
      const effective = await overlayService.updateConfig(checked.data);
      if (opGen !== operationGeneration) return false;
      // Fase 09.1 (§18): a revisão NÃO é incrementada localmente — a
      // revisão oficial do Rust chega pelo evento
      // `configuration-changed` (Math.max no handler); um +1 local
      // faria o próximo evento legítimo ser descartado como antigo.
      set((prev) => ({
        actionBusy: false,
        configRequested: checked.data,
        configEffective: effective,
        revision: prev.revision,
      }));
      return true;
    } catch (err) {
      if (opGen !== operationGeneration) return false;
      set({
        actionBusy: false,
        error: extractErrorMessage(err, "Erro ao atualizar configuração do overlay."),
      });
      return false;
    }
  },

  setPosition: async (position) => {
    const checked = OverlayPositionRequestSchema.safeParse(position);
    if (!checked.success) {
      set({
        error: `Posição inválida: ${checked.error.issues.map((i) => i.message).join("; ")}`,
      });
      return false;
    }
    set({ actionBusy: true, error: null });
    const opGen = ++operationGeneration;
    try {
      const geometry = await overlayService.setPosition(checked.data);
      if (opGen !== operationGeneration) return false;
      set((prev) => ({
        actionBusy: false,
        geometry,
        revision: Math.max(prev.revision, geometry.revision),
      }));
      return true;
    } catch (err) {
      if (opGen !== operationGeneration) return false;
      set({
        actionBusy: false,
        error: extractErrorMessage(err, "Erro ao reposicionar overlay."),
      });
      return false;
    }
  },

  revalidateAuthorization: async () => {
    const state = get();
    if (state.session === null) return false;
    const sessionId = state.session.session_id;
    const generation = state.session.generation;
    const windowId = state.session.window_id;
    const selectionGeneration = state.session.selection_generation;
    let identity;
    try {
      identity = await overlayService.getAuthorizationIdentity();
    } catch {
      // Falha fechada: sem identidade vigente verificável, a sessão não
      // pode ser confirmada — invalida localmente.
      identity = null;
    }
    const now = get();
    if (now.session === null || now.session.session_id !== sessionId) return false;
    if (
      identity === null ||
      !identity.authorized ||
      identity.overlay_session_id !== sessionId ||
      identity.generation !== generation ||
      identity.window_id !== windowId ||
      identity.selection_generation !== selectionGeneration
    ) {
      set({
        session: null,
        latestSnapshot: null,
        geometry: null,
        lastSnapshotSequence: 0,
        overlayState: "STOPPED",
        visible: false,
        visibilityRequested: false,
        sourceAvailable: false,
        interactionMode: "Informative",
        error: "Autorização do overlay revogada ou inválida.",
        lastError: "Autorização do overlay revogada ou inválida.",
      });
      return false;
    }
    return true;
  },

  applyResourcePressure: (pressure) => {
    set((prev) => {
      const next: Partial<OverlayStoreState> = {
        resourcePressure: pressure,
        resourceRestrictions: [...prev.resourceRestrictions, `pressão ${pressure}`].slice(-20),
      };
      if (pressure === "CRITICAL") {
        next.overlayState = "SUSPENDED";
        next.visible = false;
      } else if (
        (pressure === "RECOVERING" || pressure === "NORMAL") &&
        prev.overlayState === "SUSPENDED" &&
        prev.visibilityRequested &&
        !prev.manuallyHidden &&
        prev.session !== null
      ) {
        next.overlayState = "VISIBLE";
        next.visible = true;
      }
      return next;
    });
  },

  setBackendUnavailable: (unavailable) => {
    set((prev) => {
      if (!unavailable) {
        return {
          backendUnavailable: false,
          conservativePolicyActive: false,
          telemetryUnavailable:
            prev.latestSnapshot !== null
              ? !prev.latestSnapshot.telemetry_available || prev.latestSnapshot.telemetry_stale
              : prev.telemetryUnavailable,
        };
      }
      // Backend desconectado → política conservadora (seção 17.1):
      // telemetria indisponível, frequência presa a 1 Hz, sem presumir
      // normalidade. A última confirmação de telemetria é invalidada.
      return {
        backendUnavailable: true,
        conservativePolicyActive: true,
        telemetryUnavailable: true,
        effectiveUpdateHz: CONSERVATIVE_UPDATE_HZ,
      };
    });
  },

  clearError: () => set({ error: null }),
}));

/**
 * Assinatura única dos eventos `overlay://*` (seção 20/24).
 *
 * Contagem de assinantes no módulo: montar/desmontar a página (ou
 * navegar na janela principal) não duplica listeners nem encerra a
 * sessão — o Rust é a fonte de verdade do ciclo de vida. O retorno
 * remove a assinatura quando o último assinante sai. Sem Tauri, nenhuma
 * assinatura é criada e a indisponibilidade é informada (nunca simulada).
 */
export function acquireOverlaySubscription(): () => void {
  subscriberCount += 1;
  if (subscriberCount === 1) {
    initGeneration += 1;
    const currentGen = initGeneration;
    void (async () => {
      if (!isTauriRuntime()) {
        useOverlayStore.setState({ available: false, loading: false });
        return;
      }
      try {
        const unsub = await subscribeOverlayEvents((payload) => {
          if (currentGen !== initGeneration || subscriberCount <= 0) return;
          useOverlayStore.getState().applyOverlayEvent(payload);
        });
        if (currentGen !== initGeneration || subscriberCount <= 0) {
          unsub();
          return;
        }
        activeUnsub = unsub;
        await useOverlayStore.getState().refreshAll();
      } catch (err) {
        if (currentGen !== initGeneration || subscriberCount <= 0) return;
        useOverlayStore.setState({
          available: false,
          loading: false,
          error: extractErrorMessage(err, "Erro ao assinar eventos do overlay."),
        });
      }
    })();
  }
  return () => {
    subscriberCount = Math.max(0, subscriberCount - 1);
    if (subscriberCount === 0) {
      initGeneration += 1;
      if (activeUnsub !== null) {
        activeUnsub();
        activeUnsub = null;
      }
    }
  };
}

/** Reseta singletons do módulo e o estado da store (só para testes). */
export function resetOverlayStoreForTests(): void {
  subscriberCount = 0;
  if (activeUnsub !== null) {
    activeUnsub();
    activeUnsub = null;
  }
  initGeneration += 1;
  loadInFlight = false;
  operationGeneration = 0;
  startInFlight = null;
  // Fase 09.2 (§8): rastreamento da concessão negociada — sem reset, um
  // teste herdaria a revisão do anterior e a negociação seguinte seria
  // marcada como obsoleta.
  lastOverlayBudgetRevision = null;
  lastOverlayBackendSessionId = null;
  lastReportedFloatingOverlayKey = "";
  useOverlayStore.setState(initialState());
}

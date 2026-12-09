import { create } from "zustand";
import { visionService } from "@/services/visionService";
import type { ResourcePressure } from "@/types/capture";
import type {
  CaptureAuthorizationIdentity,
  VisionConfig,
  VisionDiagnostics,
  VisionFrameResult,
  VisionResourceBudget,
  VisionStatus,
} from "@/types/vision";

// Fase 08.4, item 10: esta store NUNCA inicia o processamento por conta
// própria — `refresh()` e `bindEvents()` apenas leem o estado. A única
// ativação é `start()` (comando `vision_start`, ação explícita do
// usuário na página de visão). O Vision Manager nasce desabilitado no
// backend e permanece inerte até lá.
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

// Fase 08.6, item 8: comparação síncrona contra o último quadro aceito.
// Mesma sessão de captura: geração processada e sequência são
// monótonas — nada igual ou mais antigo que o último quadro aceito é
// republicado. Outra sessão de captura: só vale se foi analisado
// depois do último aceito (um evento atrasado da sessão anterior tem
// `analyzed_at` mais antigo). Não usamos `status.capture_session_id`
// aqui: ele só é atualizado quando um quadro é aceito, então um status
// defasado travaria o primeiro evento de uma sessão nova.
function isStaleAgainst(prev: VisionFrameResult, next: VisionFrameResult): boolean {
  if (prev.capture_session_id === next.capture_session_id) {
    if (next.capture_generation < prev.capture_generation) return true;
    if (
      next.capture_generation === prev.capture_generation &&
      next.frame_sequence <= prev.frame_sequence
    )
      return true;
    return false;
  }
  return Date.parse(next.analyzed_at) <= Date.parse(prev.analyzed_at);
}

// Item 7.2 da auditoria da Fase 08.6: a identidade de autorização
// CARREGADA pelo evento só vale contra a autorização VIGENTE da
// captura quando TODOS estes itens valem — mesma sessão de captura,
// mesma geração da sessão, mesma geração processada e sequência não à
// frente do fluxo vigente — e a autorização vigente afirma
// `authorized`. Espelha `snapshot_still_authorizes` /
// `snapshot_matches_result` do backend. Um evento cuja captura foi
// revogada, ou cuja geração mudou entre validação e entrega, é
// descartado no momento da entrega.
function isAuthorizedFor(
  identity: CaptureAuthorizationIdentity,
  frame: VisionFrameResult,
): boolean {
  if (!identity.authorized) return false;
  if (identity.capture_session_id !== frame.capture_session_id) return false;
  if (identity.session_generation !== frame.capture_session_generation) return false;
  if (identity.processed_generation !== frame.capture_generation) return false;
  if (identity.frame_sequence < frame.frame_sequence) return false;
  return true;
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
      // Fase 08.4, item 9: um quadro cuja sessão não é a sessão vigente
      // (revogada/encerrada, ou de geração antiga) é descartado — nunca
      // exibido como resultado atual.
      const frame =
        latestFrame && status.session_id !== latestFrame.vision_session_id ? null : latestFrame;
      set({ status, latestFrame: frame, diagnostics, error: null, loading: false });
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
        // Fase 08.4, item 9: resultados de sessão revogada/encerrada (ou
        // de geração antiga) são descartados — um evento tardio nunca
        // republica o quadro de uma sessão que já não é a vigente. Sem
        // sessão conhecida, nada é aceito.
        const currentSession = get().status?.session_id;
        if (currentSession == null || currentSession !== latestFrame.vision_session_id) return;
        // Fase 08.6, item 8: descartar eventos antigos já em trânsito
        // (pré-filtro síncrono contra o último quadro aceito).
        const prevAtReceipt = get().latestFrame;
        if (prevAtReceipt != null && isStaleAgainst(prevAtReceipt, latestFrame)) return;
        // Item 7.2 da auditoria da Fase 08.6: além da sessão de visão
        // e do último resultado, consultar DIRETAMENTE a autorização
        // vigente da captura (`vision_get_capture_identity`) e
        // revalidar a identidade de autorização CARREGADA pelo evento
        // antes de aceitá-lo. Um evento em trânsito cuja captura foi
        // revogada — ou cuja geração mudou — entre a validação e a
        // entrega é descartado, e o quadro armazenado dessa origem é
        // invalidado junto. A verificação é assíncrona (IPC): enquanto
        // ela está pendente, outro evento pode chegar — por isso a
        // aceitação repete as verificações síncronas contra o estado
        // ATUAL antes de aplicar, e nunca republica um evento superado
        // por outro já aceito.
        void visionService
          .getCaptureIdentity()
          .then((identity) => {
            if (!active) return;
            // Falha fechada: sem identidade vigente, ou com identidade
            // divergente da carregada pelo evento, o evento não pode
            // ser aceito. Se o quadro armazenado é da mesma origem do
            // evento descartado, ele também deixa de ser vigente e é
            // invalidado; um quadro de outra origem não é tocado.
            if (identity == null || !isAuthorizedFor(identity, latestFrame)) {
              set((prevState) => {
                const stored = prevState.latestFrame;
                if (
                  stored != null &&
                  stored.capture_session_id === latestFrame.capture_session_id &&
                  stored.capture_session_generation === latestFrame.capture_session_generation
                ) {
                  return { latestFrame: null };
                }
                return {};
              });
              return;
            }
            // A verificação demorou: repetir as verificações síncronas
            // contra o estado atual antes de aplicar.
            const sessionNow = get().status?.session_id;
            if (sessionNow == null || sessionNow !== latestFrame.vision_session_id) return;
            const prevNow = get().latestFrame;
            if (prevNow != null && isStaleAgainst(prevNow, latestFrame)) return;
            set({ latestFrame });
            void visionService
              .getStatus()
              .then((status) => {
                if (active) {
                  set((prev) => ({
                    status,
                    latestFrame:
                      prev.latestFrame && status.session_id !== prev.latestFrame.vision_session_id
                        ? null
                        : prev.latestFrame,
                  }));
                }
              })
              .catch(() => {});
          })
          .catch(() => {
            // IPC indisponível: a autorização não pôde ser verificada
            // — falha fechada para o evento (não aceito), sem tocar no
            // quadro armazenado: a falha é da verificação, não da
            // origem.
          });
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

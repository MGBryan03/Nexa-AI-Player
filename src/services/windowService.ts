import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";
import { isTauriRuntime } from "@/shared/backendBridge";
import {
  MonitorInfoSchema,
  SelectedWindowInfoSchema,
  WindowDiagnosticsSchema,
  WindowEventPayloadSchema,
  WindowFilterSchema,
  WindowGeometryResponseSchema,
  WindowListResponseSchema,
  WindowManagerStatusSchema,
} from "@/shared/windowContracts";
import type {
  MonitorInfo,
  SelectedWindowInfo,
  WindowDiagnostics,
  WindowEventPayload,
  WindowFilter,
  WindowGeometryResponse,
  WindowListResponse,
  WindowManagerStatus,
} from "@/types/windows";

/**
 * Fase 07 — sem fallback HTTP e sem comando genérico.
 *
 * Os nove comandos IPC (`window_list`, `window_select`, `window_deselect`,
 * `window_get_selected`, `window_refresh`, `window_get_geometry`,
 * `window_get_monitors`, `window_get_status`, `window_get_diagnostics`)
 * são os únicos pontos de entrada do Window Manager. No ambiente web o
 * backend nativo não existe: as chamadas falham explicitamente com
 * BackendUnavailableError em vez de tentar um HTTP sem autenticação.
 * Todas as respostas passam por validação Zod; payloads inválidos são
 * rejeitados em vez de sofrerem cast genérico (`as T`).
 */
export class BackendUnavailableError extends Error {
  constructor() {
    super(
      "Backend nativo indisponível neste ambiente (web). " +
        "O gerenciamento de janelas externas exige o aplicativo desktop no Windows.",
    );
    this.name = "BackendUnavailableError";
  }
}

export class WindowContractError extends Error {
  constructor(
    public readonly command: string,
    detail: string,
  ) {
    super(`Resposta inválida do backend em ${command}: ${detail}`);
    this.name = "WindowContractError";
  }
}

async function invokeWindowCommand<T>(
  command: string,
  params: Record<string, unknown>,
  schema: z.ZodType<T>,
): Promise<T> {
  if (!isTauriRuntime()) throw new BackendUnavailableError();
  const raw = await invoke<unknown>(command, params);
  const parsed = schema.safeParse(raw);
  if (!parsed.success) {
    throw new WindowContractError(command, parsed.error.issues.map((i) => i.message).join("; "));
  }
  return parsed.data;
}

function assertWindowId(windowId: string): void {
  if (typeof windowId !== "string" || windowId.trim() === "") {
    throw new WindowContractError("window_select", "identificador da janela não pode estar vazio");
  }
}

/**
 * Nomes dos eventos Tauri do Window Manager (item 21). O prefixo
 * `windows://` é fixo; nenhum evento fora desta lista é emitido.
 */
export const WINDOW_EVENT_NAMES = [
  "windows://inventory-changed",
  "windows://selection-changed",
  "windows://geometry-changed",
  "windows://state-changed",
  "windows://monitor-changed",
  "windows://target-lost",
] as const;

export type WindowEventName = (typeof WINDOW_EVENT_NAMES)[number];

export const windowService = {
  listWindows: (filter?: WindowFilter): Promise<WindowListResponse> => {
    const checked = WindowFilterSchema.safeParse(filter ?? {});
    if (!checked.success) {
      return Promise.reject(
        new WindowContractError(
          "window_list",
          `filtro inválido: ${checked.error.issues.map((i) => i.message).join("; ")}`,
        ),
      );
    }
    return invokeWindowCommand("window_list", { filter: checked.data }, WindowListResponseSchema);
  },

  selectWindow: async (windowId: string): Promise<SelectedWindowInfo> => {
    assertWindowId(windowId);
    return invokeWindowCommand("window_select", { window_id: windowId }, SelectedWindowInfoSchema);
  },

  deselectWindow: (): Promise<void> =>
    invokeWindowCommand(
      "window_deselect",
      {},
      z.object({ ok: z.boolean() }).transform(() => undefined),
    ),

  getSelectedWindow: (): Promise<SelectedWindowInfo | null> =>
    invokeWindowCommand("window_get_selected", {}, SelectedWindowInfoSchema.nullable()),

  refreshWindows: (options?: {
    profile?: string;
    suspend_optional_discovery?: boolean;
  }): Promise<WindowListResponse> =>
    invokeWindowCommand(
      "window_refresh",
      {
        profile: options?.profile ?? null,
        suspend_optional_discovery: options?.suspend_optional_discovery ?? null,
      },
      WindowListResponseSchema,
    ),

  getGeometry: async (windowId: string): Promise<WindowGeometryResponse> => {
    assertWindowId(windowId);
    return invokeWindowCommand(
      "window_get_geometry",
      { window_id: windowId },
      WindowGeometryResponseSchema,
    );
  },

  getMonitors: (): Promise<MonitorInfo[]> =>
    invokeWindowCommand("window_get_monitors", {}, z.array(MonitorInfoSchema)),

  getStatus: (): Promise<WindowManagerStatus> =>
    invokeWindowCommand("window_get_status", {}, WindowManagerStatusSchema),

  getDiagnostics: (): Promise<WindowDiagnostics> =>
    invokeWindowCommand("window_get_diagnostics", {}, WindowDiagnosticsSchema),
};

/**
 * Assinatura única dos seis eventos `windows://*`.
 *
 * Uma única chamada registra os seis listeners; o retorno remove todos.
 * Payloads inválidos são descartados (nunca quebram a assinatura). O
 * chamador deve chamar o retorno exatamente uma vez ao desmontar.
 */
export async function subscribeWindowEvents(
  handler: (payload: WindowEventPayload) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const unlisteners: UnlistenFn[] = [];
  for (const name of WINDOW_EVENT_NAMES) {
    unlisteners.push(
      await listen<unknown>(name, (event) => {
        const parsed = WindowEventPayloadSchema.safeParse(event.payload);
        if (parsed.success) handler(parsed.data);
      }),
    );
  }
  return () => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}

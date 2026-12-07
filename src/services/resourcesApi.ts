import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "@/shared/backendBridge";
import type {
  CustomProfileOverrides,
  OperationalProfileId,
  ProfileSelectionMode,
  ResourceBudgetResponse,
  ResourceDecisionsResponse,
  ResourcePolicyConfig,
  ResourceProfilesResponse,
  ResourceStatusResponse,
  ResourceWorkloadsResponse,
} from "../types/resources";

const FALLBACK_BASE_URL = "http://127.0.0";

async function requestGet<T>(subpath: string): Promise<T> {
  const endpoint = `/api/v1/resources${subpath}`;
  if (isTauriRuntime()) {
    return await invoke<T>("backend_fetch", { endpoint });
  }
  const response = await fetch(`${FALLBACK_BASE_URL}${subpath}`, {
    headers: { "Content-Type": "application/json" },
  });
  if (!response.ok) {
    const detail = await response.text();
    throw new Error(`Erro HTTP ${response.status}: ${detail}`);
  }
  return (await response.json()) as T;
}

async function requestPost<T>(subpath: string, body?: unknown): Promise<T> {
  const endpoint = `/api/v1/resources${subpath}`;
  if (isTauriRuntime()) {
    return await invoke<T>("backend_post", { endpoint, body: body ?? null });
  }
  const response = await fetch(`${FALLBACK_BASE_URL}${subpath}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (!response.ok) {
    const detail = await response.text();
    throw new Error(`Erro HTTP ${response.status}: ${detail}`);
  }
  return (await response.json()) as T;
}

export const resourcesApi = {
  getStatus: () => requestGet<ResourceStatusResponse>("/status"),
  getBudget: () => requestGet<ResourceBudgetResponse>("/budget"),
  getProfiles: () => requestGet<ResourceProfilesResponse>("/profiles"),
  getDecisions: (limit = 100) => requestGet<ResourceDecisionsResponse>(`/decisions?limit=${limit}`),
  getWorkloads: () => requestGet<ResourceWorkloadsResponse>("/workloads"),
  getPolicies: () => requestGet<ResourcePolicyConfig>("/policies"),

  selectProfile: (payload: {
    mode: ProfileSelectionMode;
    profile?: OperationalProfileId;
    custom_profile?: CustomProfileOverrides;
  }) => requestPost<ResourceStatusResponse>("/profile/select", payload),

  updatePolicies: (payload: {
    windows_ram_reserve_mb?: number;
    vram_reserve_mb?: number;
    custom_profile?: CustomProfileOverrides;
  }) => requestPost<ResourcePolicyConfig>("/policies", payload),

  pauseOptional: () => requestPost<ResourceStatusResponse>("/pause"),

  resumeOperation: () => requestPost<ResourceStatusResponse>("/resume"),
};
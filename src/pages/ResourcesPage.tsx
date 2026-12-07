import React, { useCallback, useEffect, useState } from 'react';
import { resourcesApi } from '../services/resourcesApi';
import { useBackendStore } from '../stores/useBackendStore';
import type {
  CustomProfileOverrides,
  OperationalProfileId,
  ProfileSelectionMode,
  ResourceBudgetResponse,
  ResourceDecisionsResponse,
  ResourceProfilesResponse,
  ResourceStatusResponse,
  ResourceWorkloadsResponse,
} from '../types/resources';

type ResourceTab = 'overview' | 'profiles' | 'budgets' | 'decisions' | 'workloads';

const STATE_BADGE: Record<string, string> = {
  NORMAL: 'bg-emerald-500/20 text-emerald-300 border-emerald-500/40',
  CONSTRAINED: 'bg-sky-500/20 text-sky-300 border-sky-500/40',
  DEGRADED: 'bg-amber-500/20 text-amber-300 border-amber-500/40',
  CRITICAL: 'bg-rose-500/20 text-rose-300 border-rose-500/40',
  RECOVERING: 'bg-indigo-500/20 text-indigo-300 border-indigo-500/40',
  PAUSED: 'bg-slate-500/20 text-slate-300 border-slate-500/40',
  INITIALIZING: 'bg-zinc-500/20 text-zinc-300 border-zinc-500/40',
  ERROR: 'bg-red-600/20 text-red-300 border-red-600/40',
};

function extractErrorMessage(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === 'string' && err.trim()) return err;
  if (err && typeof err === 'object' && 'message' in err && typeof (err as { message?: unknown }).message === 'string') {
    return (err as { message: string }).message;
  }
  return fallback;
}
export const ResourcesPage: React.FC = () => {
  const [activeTab, setActiveTab] = useState<ResourceTab>('overview');
  const [status, setStatus] = useState<ResourceStatusResponse | null>(null);
  const [budget, setBudget] = useState<ResourceBudgetResponse | null>(null);
  const [profiles, setProfiles] = useState<ResourceProfilesResponse | null>(null);
  const [decisions, setDecisions] = useState<ResourceDecisionsResponse | null>(null);
  const [workloads, setWorkloads] = useState<ResourceWorkloadsResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [busyAction, setBusyAction] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [customDraft, setCustomDraft] = useState<CustomProfileOverrides>({
    target_fps: 24,
    resolution_width: 512,
    resolution_height: 512,
    max_workers: 2,
  });

  const refreshAll = useCallback(async () => {
    try {
      const [st, bg, pr, dc, wl] = await Promise.all([
        resourcesApi.getStatus(),
        resourcesApi.getBudget(),
        resourcesApi.getProfiles(),
        resourcesApi.getDecisions(100),
        resourcesApi.getWorkloads(),
      ]);
      setStatus(st);
      setBudget(bg);
      setProfiles(pr);
      setDecisions(dc);
      setWorkloads(wl);
      setError(null);
    } catch (err) {
      setError(extractErrorMessage(err, 'Falha ao consultar gerenciamento de recursos.'));
    } finally {
      setLoading(false);
    }
  }, []);

  const wsConnected = useBackendStore((state) => state.snapshot.wsConnected);
  const resourceTelemetry = useBackendStore((state) => state.resourceTelemetry);

  useEffect(() => {
    void refreshAll();
  }, [refreshAll]);

  useEffect(() => {
    if (!resourceTelemetry) return;
    setStatus((prev) => (prev ? { ...prev, ...(resourceTelemetry as Partial<ResourceStatusResponse>) } : prev));
    setBudget((prev) =>
      prev
        ? {
            ...prev,
            operational_state: (resourceTelemetry.operational_state as ResourceBudgetResponse['operational_state']) ?? prev.operational_state,
            effective_profile: (resourceTelemetry.effective_profile as ResourceBudgetResponse['effective_profile']) ?? prev.effective_profile,
            target_fps: typeof resourceTelemetry.target_fps === 'number' ? resourceTelemetry.target_fps : prev.target_fps,
            processing_resolution:
              typeof resourceTelemetry.processing_resolution === 'string'
                ? resourceTelemetry.processing_resolution
                : prev.processing_resolution,
            allowed_workers:
              typeof resourceTelemetry.allowed_workers === 'number' ? resourceTelemetry.allowed_workers : prev.allowed_workers,
            optional_workloads_paused:
              typeof resourceTelemetry.optional_workloads_paused === 'boolean'
                ? resourceTelemetry.optional_workloads_paused
                : prev.optional_workloads_paused,
          }
        : prev,
    );
  }, [resourceTelemetry]);

  useEffect(() => {
    if (wsConnected) return;
    const fallbackTimer = window.setInterval(() => {
      void refreshAll();
    }, 8000);
    return () => window.clearInterval(fallbackTimer);
  }, [wsConnected, refreshAll]);

  const handleSelectProfile = async (mode: ProfileSelectionMode, profile?: OperationalProfileId) => {
    setBusyAction(true);
    try {
      const resolvedProfile =
        mode === 'Manual'
          ? (profile ?? status?.effective_profile ?? status?.requested_profile ?? 'Balanced')
          : profile;
      await resourcesApi.selectProfile({
        mode,
        profile: resolvedProfile,
        custom_profile: resolvedProfile === 'Custom' ? customDraft : undefined,
      });
      await refreshAll();
    } catch (err) {
      setError(extractErrorMessage(err, 'Erro ao alterar perfil.'));
    } finally {
      setBusyAction(false);
    }
  };

  const handleTogglePause = async () => {
    if (!status) return;
    setBusyAction(true);
    try {
      if (status.optional_workloads_paused) {
        await resourcesApi.resumeOperation();
      } else {
        await resourcesApi.pauseOptional();
      }
      await refreshAll();
    } catch (err) {
      setError(extractErrorMessage(err, 'Erro ao alternar pausa operacional.'));
    } finally {
      setBusyAction(false);
    }
  };
  if (loading && !status) {
    return (
      <div className="p-6 text-slate-300">
        Carregando motor adaptativo de gerenciamento de recursos...
      </div>
    );
  }

  return (
    <div className="p-6 space-y-6 text-slate-100">
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-slate-800 pb-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Gerenciamento de Recursos</h1>
          <p className="text-sm text-slate-400">
            Controle adaptativo local, orçamentos de CPU/RAM/VRAM, políticas térmicas e histórico de decisões.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-3">
          {status && (
            <span
              className={`px-3 py-1 rounded-full text-xs font-medium border ${
                STATE_BADGE[status.operational_state] ?? STATE_BADGE.NORMAL
              }`}
            >
              Estado: {status.operational_state}
            </span>
          )}
          <button
            type="button"
            disabled={busyAction}
            onClick={() => void handleSelectProfile('Automatic')}
            className="px-3 py-1.5 rounded-lg text-xs font-medium bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50"
          >
            Modo Automático
          </button>
          <button
            type="button"
            disabled={busyAction}
            onClick={() => void handleTogglePause()}
            className="px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 border border-slate-700 disabled:opacity-50"
          >
            {status?.optional_workloads_paused ? 'Retomar Cargas Opcionais' : 'Pausar Cargas Opcionais'}
          </button>
        </div>
      </div>

      {error && (
        <div className="p-3 rounded-lg bg-rose-950/60 border border-rose-700 text-rose-200 text-sm">
          {error}
        </div>
      )}

      <div className="flex flex-wrap gap-2 border-b border-slate-800 pb-2">
        {(
          [
            ['overview', 'Visão Geral'],
            ['profiles', 'Perfis Operacionais'],
            ['budgets', 'Orçamentos e Limites'],
            ['decisions', 'Histórico de Decisões'],
            ['workloads', 'Cargas e Agendador'],
          ] as [ResourceTab, string][]
        ).map(([tabKey, label]) => (
          <button
            key={tabKey}
            type="button"
            onClick={() => setActiveTab(tabKey)}
            className={`px-3 py-1.5 rounded-lg text-xs font-medium transition ${
              activeTab === tabKey
                ? 'bg-slate-800 text-white border border-slate-600'
                : 'text-slate-400 hover:text-slate-200'
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {activeTab === 'overview' && status && budget && (
        <div className="space-y-4">
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
            <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800">
              <div className="text-xs text-slate-400">Perfil Efetivo / Solicitado</div>
              <div className="mt-1 text-xl font-semibold text-white">
                {status.effective_profile}
                <span className="ml-2 text-xs font-normal text-slate-400">
                  ({status.selection_mode} • Tier {status.hardware_tier})
                </span>
              </div>
              <div className="mt-2 text-xs text-slate-400">
                Solicitado: {status.requested_profile} • Recomendado: {status.recommended_profile}
              </div>
            </div>

            <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800">
              <div className="text-xs text-slate-400">Alvos de Execução</div>
              <div className="mt-1 text-xl font-semibold text-white">
                {status.target_fps} FPS • {status.processing_resolution}
              </div>
              <div className="mt-2 text-xs text-slate-400">
                Workers Permitidos: {status.allowed_workers} • Opcionais:{' '}
                {status.optional_workloads_paused ? 'Pausadas' : 'Ativas'}
              </div>
            </div>

            <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800">
              <div className="text-xs text-slate-400">Orçamento RAM Nexa</div>
              <div className="mt-1 text-xl font-semibold text-white">
                {budget.ram.nexa_additional_budget_mb.toFixed(0)} MB
              </div>
              <div className="mt-2 text-xs text-slate-400">
                Disponível SO: {budget.ram.os_available_mb.toFixed(0)} MB • Reserva Windows:{' '}
                {budget.ram.windows_reserve_mb.toFixed(0)} MB
              </div>
            </div>

            <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800">
              <div className="text-xs text-slate-400">Térmica e Energia</div>
              <div className="mt-1 text-xl font-semibold text-white">
                {status.thermal.highest_celsius !== null
                  ? `${status.thermal.highest_celsius.toFixed(1)} °C`
                  : 'Sensor Indisponível'}
              </div>
              <div className="mt-2 text-xs text-slate-400">
                Térmica: {status.thermal.state} • Energia: {status.power.mode}
              </div>
            </div>
          </div>

          <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800">
            <h2 className="text-sm font-medium text-slate-200">Restrições e Condições Ativas</h2>
            {status.restriction_reasons.length === 0 ? (
              <p className="mt-2 text-xs text-emerald-300">
                Nenhuma restrição ativa. Recursos operando dentro dos limites seguros.
              </p>
            ) : (
              <ul className="mt-2 space-y-1 text-xs text-amber-300 list-disc list-inside">
                {status.restriction_reasons.map((item, idx) => (
                  <li key={idx}>{item}</li>
                ))}
              </ul>
            )}
          </div>
        </div>
      )}
      {activeTab === 'profiles' && profiles && (
        <div className="space-y-4">
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
            {profiles.profiles.map((prof) => {
              const isEffective = prof.profile === profiles.effective_profile;
              const isRequested = prof.profile === profiles.requested_profile;
              return (
                <div
                  key={prof.profile}
                  className={`p-4 rounded-xl border ${
                    isEffective
                      ? 'bg-indigo-950/30 border-indigo-500'
                      : 'bg-slate-900/80 border-slate-800'
                  }`}
                >
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-white">
                      {prof.label}
                      {prof.experimental && (
                        <span className="ml-2 px-2 py-0.5 text-[10px] rounded bg-amber-500/20 text-amber-300 border border-amber-500/40">
                          Experimental
                        </span>
                      )}
                    </span>
                    {isEffective && (
                      <span className="text-[11px] font-medium text-indigo-300">Efetivo</span>
                    )}
                    {!isEffective && isRequested && (
                      <span className="text-[11px] text-slate-400">Solicitado</span>
                    )}
                  </div>
                  <p className="mt-1 text-xs text-slate-400">{prof.description}</p>
                  <div className="mt-3 text-xs text-slate-300 space-y-1">
                    <div>FPS Alvo: {prof.target_fps} FPS</div>
                    <div>Resolução: {prof.processing_resolution}</div>
                    <div>
                      Workers: {prof.min_workers} a {prof.max_workers}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={busyAction}
                    onClick={() => void handleSelectProfile('Manual', prof.profile)}
                    className="mt-4 w-full py-1.5 rounded-lg text-xs font-medium bg-slate-800 hover:bg-slate-700 border border-slate-700 disabled:opacity-50"
                  >
                    Aplicar Perfil Manualmente
                  </button>
                </div>
              );
            })}
          </div>

          <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800 space-y-3">
            <h3 className="text-sm font-medium text-slate-200">Parâmetros do Perfil Custom</h3>
            <div className="grid grid-cols-2 md:grid-cols-4 gap-3 text-xs">
              <label className="space-y-1">
                <span className="text-slate-400">FPS Alvo (5-60)</span>
                <input
                  type="number"
                  min={5}
                  max={60}
                  value={customDraft.target_fps}
                  onChange={(e) =>
                    setCustomDraft({ ...customDraft, target_fps: Number(e.target.value) || 24 })
                  }
                  className="w-full px-2.5 py-1.5 rounded bg-slate-950 border border-slate-700 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-slate-400">Largura (px)</span>
                <input
                  type="number"
                  min={160}
                  max={1920}
                  step={32}
                  value={customDraft.resolution_width}
                  onChange={(e) =>
                    setCustomDraft({
                      ...customDraft,
                      resolution_width: Number(e.target.value) || 512,
                    })
                  }
                  className="w-full px-2.5 py-1.5 rounded bg-slate-950 border border-slate-700 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-slate-400">Altura (px)</span>
                <input
                  type="number"
                  min={160}
                  max={1920}
                  step={32}
                  value={customDraft.resolution_height}
                  onChange={(e) =>
                    setCustomDraft({
                      ...customDraft,
                      resolution_height: Number(e.target.value) || 512,
                    })
                  }
                  className="w-full px-2.5 py-1.5 rounded bg-slate-950 border border-slate-700 text-white"
                />
              </label>
              <label className="space-y-1">
                <span className="text-slate-400">Max Workers</span>
                <input
                  type="number"
                  min={1}
                  max={16}
                  value={customDraft.max_workers}
                  onChange={(e) =>
                    setCustomDraft({ ...customDraft, max_workers: Number(e.target.value) || 2 })
                  }
                  className="w-full px-2.5 py-1.5 rounded bg-slate-950 border border-slate-700 text-white"
                />
              </label>
            </div>
          </div>
        </div>
      )}

      {activeTab === 'budgets' && budget && (
        <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
          <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800 space-y-2 text-xs">
            <h3 className="text-sm font-medium text-white">Orçamento de CPU</h3>
            <div>Núcleos Lógicos: {budget.cpu.logical_cores}</div>
            <div>Uso Instantâneo: {budget.cpu.instant_usage_percent.toFixed(1)}%</div>
            <div>Média Móvel: {budget.cpu.moving_average_percent.toFixed(1)}%</div>
            <div>Pressão: {budget.cpu.pressure}</div>
            <div className="text-slate-400">{budget.cpu.reason}</div>
          </div>

          <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800 space-y-2 text-xs">
            <h3 className="text-sm font-medium text-white">Orçamento de RAM (Sistema)</h3>
            <div>Total: {budget.ram.total_mb.toFixed(0)} MB</div>
            <div>Disponível SO: {budget.ram.os_available_mb.toFixed(0)} MB</div>
            <div>Reserva Windows: {budget.ram.windows_reserve_mb.toFixed(0)} MB</div>
            <div>Orçamento Adicional Nexa: {budget.ram.nexa_additional_budget_mb.toFixed(0)} MB</div>
            <div className="text-slate-400">{budget.ram.reason}</div>
          </div>

          <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800 space-y-2 text-xs">
            <h3 className="text-sm font-medium text-white">Orçamento de VRAM Dedicada</h3>
            {budget.vram.available ? (
              <>
                <div>GPU: {budget.vram.adapter_name}</div>
                <div>
                  Livre / Total: {budget.vram.free_mb?.toFixed(0)} /{' '}
                  {budget.vram.total_dedicated_mb?.toFixed(0)} MB
                </div>
                <div>Orçamento Adicional Nexa: {budget.vram.nexa_additional_budget_mb.toFixed(0)} MB</div>
              </>
            ) : (
              <div className="text-amber-300">VRAM dedicada indisponível ({budget.vram.provider})</div>
            )}
            <div className="text-slate-400">{budget.vram.reason}</div>
          </div>
        </div>
      )}
      {activeTab === 'decisions' && decisions && (
        <div className="space-y-3">
          <div className="text-xs text-slate-400">
            Total registrado: {decisions.total_recorded} (retenção máxima: {decisions.max_history})
          </div>
          {decisions.decisions.length === 0 ? (
            <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800 text-xs text-slate-400">
              Nenhuma mudança de perfil registrada ainda; operação estável no perfil inicial.
            </div>
          ) : (
            <div className="space-y-2">
              {decisions.decisions.map((dec) => (
                <div
                  key={dec.decision_id}
                  className="p-4 rounded-xl bg-slate-900/80 border border-slate-800 text-xs space-y-1"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-semibold text-white">
                      {dec.decision_id} • {dec.origin}
                    </span>
                    <span className="text-slate-400">{dec.timestamp}</span>
                  </div>
                  <div className="text-slate-200">Motivo: {dec.reason}</div>
                  <div className="text-indigo-300">
                    Transição: {dec.previous_profile} → {dec.applied_profile} (Recomendado:{' '}
                    {dec.recommended_profile} • Status: {dec.outcome})
                  </div>
                  <div className="text-slate-400">
                    Resultado: {dec.result_summary} | Recuperação: {dec.recovery_condition}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {activeTab === 'workloads' && workloads && (
        <div className="space-y-4">
          <div className="p-4 rounded-xl bg-slate-900/80 border border-slate-800 text-xs grid grid-cols-2 md:grid-cols-4 gap-3">
            <div>Fila Atual: {workloads.scheduler.queued_tasks} / {workloads.scheduler.max_queue_size}</div>
            <div>Em Execução: {workloads.scheduler.running_tasks}</div>
            <div>Concluídas: {workloads.scheduler.completed_tasks}</div>
            <div>Rejeitadas (Contrapressão): {workloads.scheduler.rejected_backpressure_tasks}</div>
          </div>

          <div className="overflow-x-auto rounded-xl border border-slate-800">
            <table className="w-full text-left text-xs text-slate-300">
              <thead className="bg-slate-900 text-slate-400">
                <tr>
                  <th className="p-3">Módulo Consumidor</th>
                  <th className="p-3">Fase Prevista</th>
                  <th className="p-3">Prioridade</th>
                  <th className="p-3">Status</th>
                  <th className="p-3">RAM / VRAM Concedida</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800 bg-slate-950/60">
                {workloads.consumers.map((c) => (
                  <tr key={c.module_id}>
                    <td className="p-3 font-medium text-white">{c.display_name}</td>
                    <td className="p-3">Fase {c.planned_phase}</td>
                    <td className="p-3">{c.priority}</td>
                    <td className="p-3 text-slate-400">Não implementado nesta fase</td>
                    <td className="p-3">
                      {c.granted_ram_mb} MB / {c.granted_vram_mb} MB
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </div>
  );
};

export default ResourcesPage;
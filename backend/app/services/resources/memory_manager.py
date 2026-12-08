from __future__ import annotations

from app.schemas.hardware import HardwareMetricsResponse, CapabilityState
from app.schemas.resources import (
    RAMBudgetSnapshot,
    ResourcePolicyConfig,
    VRAMBudgetSnapshot,
    VRAMPressureLevel,
)


class MemoryManager:
    """Administra orçamento dinâmico de RAM (com reserva para o Windows) e orçamento separado de VRAM dedicada."""

    def evaluate_ram(
        self,
        metrics: HardwareMetricsResponse | None,
        policy: ResourcePolicyConfig,
        allocated_internal_mb: float = 0.0,
    ) -> RAMBudgetSnapshot:
        reserve_mb = float(policy.windows_ram_reserve_mb)
        if metrics is None or metrics.is_stale:
            return RAMBudgetSnapshot(
                total_mb=0.0,
                os_available_mb=0.0,
                used_total_mb=0.0,
                nexa_rss_mb=0.0,
                windows_reserve_mb=reserve_mb,
                nexa_additional_budget_mb=0.0,
                allocated_internal_mb=round(allocated_internal_mb, 2),
                remaining_internal_budget_mb=0.0,
                usage_percent=100.0,
                pressure="critical",
                can_allocate_heavy=False,
                reason="Telemetria de RAM indisponível ou desatualizada; novas cargas pesadas bloqueadas.",
            )

        total_mb = round(float(metrics.ram.total_mb), 2)
        used_mb = round(float(metrics.ram.used_mb), 2)
        raw_avail = getattr(metrics.ram, "available_mb", None)
        os_available_mb = round(float(raw_avail) if raw_avail is not None else max(0.0, total_mb - used_mb), 2)
        nexa_rss_mb = round(float(metrics.ram.nexa_processes.nexa_aggregate_rss_mb), 2)
        usage_percent = round(float(metrics.ram.usage_percent), 2)

        additional_budget = round(max(0.0, os_available_mb - reserve_mb), 2)
        remaining_budget = round(max(0.0, additional_budget - allocated_internal_mb), 2)

        effective_critical_mb = min(reserve_mb * 0.65, 512.0) if total_mb <= 8192.0 else (reserve_mb * 0.65)
        if os_available_mb < effective_critical_mb or usage_percent >= 92.0:
            pressure = "critical"
            can_heavy = False
            reason = f"RAM crítica: disponível ({os_available_mb:.0f} MB) abaixo da reserva ({reserve_mb:.0f} MB)."
        elif os_available_mb < reserve_mb or usage_percent >= policy.hysteresis.ram_reduce_threshold_percent:
            pressure = "high"
            can_heavy = False
            reason = f"Pressão elevada de RAM: disponível ({os_available_mb:.0f} MB) insuficiente frente à reserva ({reserve_mb:.0f} MB)."
        elif remaining_budget < 512.0 or usage_percent >= policy.hysteresis.ram_recover_threshold_percent:
            pressure = "moderate"
            can_heavy = remaining_budget >= 512.0
            reason = f"Margem moderada de RAM: {remaining_budget:.0f} MB de orçamento Nexa após reserva de {reserve_mb:.0f} MB."
        else:
            pressure = "low"
            can_heavy = True
            reason = f"RAM saudável: {remaining_budget:.0f} MB disponíveis para o Nexa preservando {reserve_mb:.0f} MB."

        return RAMBudgetSnapshot(
            total_mb=total_mb,
            os_available_mb=os_available_mb,
            used_total_mb=used_mb,
            nexa_rss_mb=nexa_rss_mb,
            windows_reserve_mb=reserve_mb,
            nexa_additional_budget_mb=additional_budget,
            allocated_internal_mb=round(allocated_internal_mb, 2),
            remaining_internal_budget_mb=remaining_budget,
            usage_percent=usage_percent,
            pressure=pressure,
            can_allocate_heavy=can_heavy,
            reason=reason,
        )

    def evaluate_vram(
        self,
        metrics: HardwareMetricsResponse | None,
        policy: ResourcePolicyConfig,
        allocated_internal_vram_mb: float = 0.0,
    ) -> VRAMBudgetSnapshot:
        reserve_mb = float(policy.vram_reserve_mb)
        if metrics is None or metrics.is_stale or not metrics.gpus:
            return VRAMBudgetSnapshot(
                available=False,
                provider="unavailable",
                adapter_name=None,
                total_dedicated_mb=None,
                used_mb=None,
                free_mb=None,
                reserve_mb=reserve_mb,
                nexa_additional_budget_mb=0.0,
                allocated_internal_mb=round(allocated_internal_vram_mb, 2),
                remaining_internal_budget_mb=0.0,
                pressure=VRAMPressureLevel.UNKNOWN,
                recommended_behavior="Aplicar política conservadora",
                conservative_policy_active=True,
                reason="Telemetria de VRAM indisponível ou desatualizada; política conservadora ativa.",
            )

        primary = next((g for g in metrics.gpus if g.adapter_id == metrics.primary_gpu_id), metrics.gpus[0])
        if (
            primary.adapter_type != "dedicated"
            or primary.state != CapabilityState.AVAILABLE
            or primary.vram_total_mb is None
            or primary.vram_used_mb is None
        ):
            return VRAMBudgetSnapshot(
                available=False,
                provider=primary.provider,
                adapter_name=primary.name,
                total_dedicated_mb=None,
                used_mb=None,
                free_mb=None,
                reserve_mb=reserve_mb,
                nexa_additional_budget_mb=0.0,
                allocated_internal_mb=round(allocated_internal_vram_mb, 2),
                remaining_internal_budget_mb=0.0,
                pressure=VRAMPressureLevel.UNKNOWN,
                recommended_behavior="Aplicar política conservadora",
                conservative_policy_active=True,
                reason=primary.state_reason or "VRAM dedicada indisponível; memória compartilhada não somada à VRAM.",
            )

        total_mb = round(float(primary.vram_total_mb), 2)
        used_mb = round(float(primary.vram_used_mb), 2)
        free_mb = round(max(0.0, total_mb - used_mb), 2)
        vram_pct = round((used_mb / total_mb) * 100.0, 2) if total_mb > 0 else 100.0
        additional_budget = round(max(0.0, free_mb - reserve_mb), 2)
        remaining_budget = round(max(0.0, additional_budget - allocated_internal_vram_mb), 2)

        if free_mb <= 128.0 or vram_pct >= 96.0:
            pressure = VRAMPressureLevel.EXHAUSTED
            behavior = "Acionar modo de recuperação"
            conservative = True
            reason = f"VRAM esgotada ({free_mb:.0f} MB livres de {total_mb:.0f} MB)."
        elif free_mb < reserve_mb or vram_pct >= 88.0:
            pressure = VRAMPressureLevel.CRITICAL
            behavior = "Suspender novas cargas pesadas"
            conservative = True
            reason = f"VRAM crítica ({free_mb:.0f} MB livres, abaixo da reserva de {reserve_mb:.0f} MB)."
        elif vram_pct >= 75.0:
            pressure = VRAMPressureLevel.ELEVATED
            behavior = "Reduzir buffers e tarefas opcionais"
            conservative = True
            reason = f"Pressão elevada de VRAM ({vram_pct:.1f}% em uso)."
        elif vram_pct >= 60.0:
            pressure = VRAMPressureLevel.MODERATE
            behavior = "Evitar novas alocações grandes"
            conservative = False
            reason = f"Pressão moderada de VRAM ({vram_pct:.1f}% em uso)."
        else:
            pressure = VRAMPressureLevel.NORMAL
            behavior = "Operação conforme perfil"
            conservative = False
            reason = f"VRAM dedicada normal ({remaining_budget:.0f} MB disponíveis para o Nexa)."

        return VRAMBudgetSnapshot(
            available=True,
            provider=primary.provider,
            adapter_name=primary.name,
            total_dedicated_mb=total_mb,
            used_mb=used_mb,
            free_mb=free_mb,
            reserve_mb=reserve_mb,
            nexa_additional_budget_mb=additional_budget,
            allocated_internal_mb=round(allocated_internal_vram_mb, 2),
            remaining_internal_budget_mb=remaining_budget,
            pressure=pressure,
            recommended_behavior=behavior,
            conservative_policy_active=conservative,
            reason=reason,
        )
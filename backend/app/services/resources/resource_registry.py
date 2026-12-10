from __future__ import annotations

from app.schemas.resources import ConsumerModuleEntry, TaskPriority


class ResourceRegistry:
    """Registro central dos futuros módulos consumidores de recursos (sem marcá-los como operacionais nesta fase)."""

    def __init__(self) -> None:
        self._consumers: dict[str, ConsumerModuleEntry] = {}
        self.reset()

    def reset(self) -> None:
        planned = [
            ("window_manager", "Gerenciamento de janelas", "07", TaskPriority.P1),
            ("visual_capture", "Captura visual", "08", TaskPriority.P2),
            ("floating_overlay", "Overlay", "09", TaskPriority.P3),
            ("preprocessing", "Pré-processamento", "10", TaskPriority.P2),
            ("computer_vision", "Visão computacional", "11", TaskPriority.P2),
            ("tracking", "Rastreamento", "14", TaskPriority.P2),
            ("simulator", "Simulador", "17", TaskPriority.P3),
            ("artificial_intelligence", "Inteligência artificial", "23-26", TaskPriority.P3),
        ]
        self._consumers = {
            mod_id: ConsumerModuleEntry(
                module_id=mod_id,
                display_name=name,
                planned_phase=phase,
                implemented=False,
                operational=False,
                priority=prio,
                state="PLANNED_NOT_IMPLEMENTED",
                requested_ram_mb=0.0,
                granted_ram_mb=0.0,
                requested_vram_mb=0.0,
                granted_vram_mb=0.0,
                supports_load_reduction=True,
                supports_cancellation=True,
            )
            for mod_id, name, phase, prio in planned
        }

    def list_consumers(self) -> list[ConsumerModuleEntry]:
        return [item.model_copy() for item in self._consumers.values()]

    def update_consumer(self, module_id: str, **changes: object) -> ConsumerModuleEntry:
        """Atualiza campos de um consumidor registrado (Fase 07.1, item 10).

        Devolve uma cópia da entrada atualizada. Levanta ``KeyError`` para
        um módulo desconhecido — nunca cria entradas fora da lista
        planejada.
        """
        current = self._consumers.get(module_id)
        if current is None:
            raise KeyError(f"consumidor de recursos desconhecido: {module_id}")
        updated = current.model_copy(update=changes)  # type: ignore[arg-type]
        self._consumers[module_id] = updated
        return updated.model_copy()

    def total_allocated_ram_mb(self) -> float:
        return round(sum(item.granted_ram_mb for item in self._consumers.values()), 2)

    def total_allocated_vram_mb(self) -> float:
        return round(sum(item.granted_vram_mb for item in self._consumers.values()), 2)
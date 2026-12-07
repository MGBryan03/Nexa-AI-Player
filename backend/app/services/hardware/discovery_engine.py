import os
import re
import time
from datetime import datetime, timezone
from pathlib import Path
import psutil
from app.core.config import PROJECT_ROOT, settings
from app.schemas.hardware import (
    AdvancedCPUInfo,
    CapabilityEntry,
    CapabilityState,
    GPUAdapterInfo,
    GPUAdapterType,
    HardwareInfoResponse,
    HardwareProfileAssessment,
    HardwareProfileTier,
    StorageVolumeInfo,
)
from app.services.hardware.provider_nvidia import NvidiaNVMLProvider
from app.services.hardware.providers_windows import (
    probe_power_and_battery,
    probe_windows_cim_bundle,
    probe_windows_cpu_static,
)
from app.services.hardware.registry import HardwareCapabilityRegistry


def classify_hardware_profile(
    ram_total_bytes: int,
    gpus: list[GPUAdapterInfo],
) -> HardwareProfileAssessment:
    ram_gb = round(ram_total_bytes / (1024**3), 2)
    dedicated_gpus = [
        g for g in gpus if g.adapter_type == GPUAdapterType.DEDICATED and g.dedicated_vram_bytes
    ]
    primary_gpu = dedicated_gpus[0] if dedicated_gpus else (gpus[0] if gpus else None)
    vram_gb = (
        round(primary_gpu.dedicated_vram_bytes / (1024**3), 2)
        if (primary_gpu and primary_gpu.dedicated_vram_bytes)
        else None
    )

    bottlenecks: list[str] = []
    if ram_gb < 8.5:
        bottlenecks.append(f"Memória RAM total ({ram_gb:.1f} GB) restringe modelos grandes e caches simultâneos.")
    if vram_gb is None:
        bottlenecks.append("Nenhuma GPU dedicada com VRAM própria detectada; inferência dependerá da CPU.")
    elif vram_gb <= 4.5:
        bottlenecks.append(f"VRAM dedicada ({vram_gb:.1f} GB) exige modelos compactos ou quantizados.")

    if ram_gb < 7.5 or (vram_gb is not None and vram_gb < 2.0):
        tier = HardwareProfileTier.MINIMAL
        guidance = "Hardware abaixo do patamar básico; priorizar modelos ultraleves em CPU ou quantização extrema."
    elif ram_gb <= 12.0 or (vram_gb is None or vram_gb <= 4.5):
        tier = HardwareProfileTier.LOW
        guidance = "Hardware apto para modelos leves/quantizados (FP16/INT8) com orçamento rigoroso de RAM e VRAM."
    elif ram_gb <= 24.0 or vram_gb <= 8.5:
        tier = HardwareProfileTier.BALANCED
        guidance = "Hardware equilibrado para inferência local moderada e pipelines multimodais compactos."
    elif ram_gb <= 48.0 or vram_gb <= 14.0:
        tier = HardwareProfileTier.HIGH
        guidance = "Hardware de alta capacidade para modelos intermediários e cargas paralelas."
    else:
        tier = HardwareProfileTier.EXTREME
        guidance = "Hardware de capacidade máxima para modelos pesados e cargas intensivas."

    return HardwareProfileAssessment(
        tier=tier,
        ram_total_gb=ram_gb,
        dedicated_vram_gb=vram_gb,
        primary_gpu_name=primary_gpu.name if primary_gpu else None,
        bottlenecks=bottlenecks,
        guidance=guidance,
        advisory_only=True,
    )


def _normalize_gpu_key(name: str) -> str:
    return re.sub(r"[^a-z0-9]+", "", name.lower())


def reconcile_gpu_adapters(
    nvml_adapters: list[GPUAdapterInfo],
    win_adapters: list[GPUAdapterInfo],
) -> list[GPUAdapterInfo]:
    """Reconcilia GPUs NVML e Windows CIM evitando duplicação e preservando metadados de driver/VRAM."""
    merged: list[GPUAdapterInfo] = []
    win_by_name: dict[str, GPUAdapterInfo] = {
        _normalize_gpu_key(w.name): w for w in win_adapters if w.vendor == "NVIDIA"
    }
    consumed_win_ids: set[str] = set()

    for nv in nvml_adapters:
        norm = _normalize_gpu_key(nv.name)
        matched_win = win_by_name.get(norm)
        if matched_win is not None:
            consumed_win_ids.add(matched_win.adapter_id)
            merged.append(
                nv.model_copy(
                    update={
                        "driver_version": nv.driver_version or matched_win.driver_version,
                        "dedicated_vram_bytes": nv.dedicated_vram_bytes or matched_win.dedicated_vram_bytes,
                        "dedicated_vram_mb": nv.dedicated_vram_mb or matched_win.dedicated_vram_mb,
                    }
                )
            )
        else:
            merged.append(nv)

    for win_gpu in win_adapters:
        if win_gpu.adapter_id in consumed_win_ids:
            continue
        if win_gpu.vendor == "NVIDIA" and nvml_adapters and _normalize_gpu_key(win_gpu.name) in {
            _normalize_gpu_key(n.name) for n in nvml_adapters
        }:
            continue
        merged.append(win_gpu)

    return merged

def _build_storage_volumes(project_root: Path, media_by_drive: dict[str, str]) -> list[StorageVolumeInfo]:
    volumes: list[StorageVolumeInfo] = []
    project_drive = os.path.splitdrive(str(project_root.resolve()))[0].lower()
    seen_mounts: set[str] = set()
    try:
        partitions = psutil.disk_partitions(all=False)
    except Exception:
        return []
    for part in partitions:
        if not part.mountpoint or part.mountpoint in seen_mounts:
            continue
        if "cdrom" in part.opts.lower():
            continue
        try:
            usage = psutil.disk_usage(part.mountpoint)
        except Exception:
            continue
        if usage.total <= 0:
            continue
        seen_mounts.add(part.mountpoint)
        drive_prefix = os.path.splitdrive(part.mountpoint)[0].lower()
        vol_id = re.sub(r"[^a-zA-Z0-9]+", "_", part.mountpoint.lower()).strip("_") or "root"
        volumes.append(
            StorageVolumeInfo(
                volume_id=f"vol_{vol_id}",
                mountpoint=part.mountpoint,
                device=part.device,
                filesystem=part.fstype or None,
                media_type=media_by_drive.get(drive_prefix),
                total_bytes=int(usage.total),
                used_bytes=int(usage.used),
                free_bytes=int(usage.free),
                usage_percent=round(float(usage.percent), 2),
                is_project_volume=(bool(project_drive) and drive_prefix == project_drive),
            )
        )
    return volumes


class HardwareDiscoveryEngine:
    def __init__(
        self,
        registry: HardwareCapabilityRegistry,
        nvidia_provider: NvidiaNVMLProvider,
    ) -> None:
        self._registry = registry
        self._nvidia = nvidia_provider
        self._cached_info: HardwareInfoResponse | None = None
        self._cached_media_by_drive: dict[str, str] = {}
        self._last_acpi_temp: tuple[float | None, CapabilityState, str | None] = (
            None,
            CapabilityState.UNAVAILABLE,
            "Zona térmica ACPI ainda não consultada.",
        )

    @property
    def cached_info(self) -> HardwareInfoResponse | None:
        return self._cached_info

    @property
    def cached_media_by_drive(self) -> dict[str, str]:
        return dict(self._cached_media_by_drive)

    @property
    def last_acpi_temp(self) -> tuple[float | None, CapabilityState, str | None]:
        return self._last_acpi_temp

    def discover(self) -> HardwareInfoResponse:
        t0 = time.perf_counter()
        staged_entries: list[CapabilityEntry] = []

        def stage(
            cap_id: str,
            category: str,
            display_name: str,
            state: CapabilityState,
            provider: str,
            reason: str | None = None,
        ) -> None:
            staged_entries.append(
                self._registry.build_entry(
                    capability_id=cap_id,
                    category=category,
                    display_name=display_name,
                    state=state,
                    provider=provider,
                    reason=reason,
                )
            )

        try:
            cpu_static = probe_windows_cpu_static()
            phys_cores = psutil.cpu_count(logical=False)
            log_cores = psutil.cpu_count(logical=True) or 1
            cpu_info = AdvancedCPUInfo(
                vendor=cpu_static.vendor,
                model=cpu_static.model,
                architecture=cpu_static.architecture,
                physical_cores=phys_cores,
                logical_cores=log_cores,
                max_freq_mhz=cpu_static.max_freq_mhz,
            )
            stage("cpu.monitoring", "cpu", "Monitoramento Avançado de CPU", CapabilityState.AVAILABLE, "psutil+winreg", f"{cpu_info.model} ({log_cores} núcleos lógicos)")

            nvml_ok = self._nvidia.initialize()
            nvml_adapters = self._nvidia.build_adapter_infos()
            win_adapters, media_by_drive, acpi_temp, acpi_state, acpi_reason = probe_windows_cim_bundle()

            merged_gpus = reconcile_gpu_adapters(nvml_adapters, win_adapters)
            has_nvidia_cim = any(a.vendor == "NVIDIA" for a in win_adapters)

            primary_gpu_id: str | None = None
            for gpu in merged_gpus:
                if gpu.adapter_type == GPUAdapterType.DEDICATED and gpu.vendor == "NVIDIA":
                    primary_gpu_id = gpu.adapter_id
                    break
            if primary_gpu_id is None:
                dedicated_any = [g for g in merged_gpus if g.adapter_type == GPUAdapterType.DEDICATED]
                if dedicated_any:
                    primary_gpu_id = dedicated_any[0].adapter_id
                elif merged_gpus:
                    primary_gpu_id = merged_gpus[0].adapter_id

            if nvml_ok and nvml_adapters:
                stage("gpu.nvidia.nvml", "gpu", "Telemetria GPU NVIDIA (NVML)", CapabilityState.AVAILABLE, "pynvml", f"{len(nvml_adapters)} GPU(s) NVIDIA ativa(s); driver {self._nvidia.driver_version or 'N/D'}")
            elif has_nvidia_cim:
                stage("gpu.nvidia.nvml", "gpu", "Telemetria GPU NVIDIA (NVML)", CapabilityState.DEGRADED, "windows_cim", self._nvidia.init_error or "GPU NVIDIA detectada, mas NVML não pôde ser inicializado.")
            else:
                stage("gpu.nvidia.nvml", "gpu", "Telemetria GPU NVIDIA (NVML)", CapabilityState.UNAVAILABLE, "pynvml", self._nvidia.init_error or "Nenhuma GPU NVIDIA detectada no equipamento.")

            integrated_gpus = [g for g in merged_gpus if g.adapter_type == GPUAdapterType.INTEGRATED]
            if integrated_gpus:
                stage("gpu.integrated", "gpu", "Adaptador Gráfico Integrado", CapabilityState.DEGRADED, "windows_cim", f"{integrated_gpus[0].name} (memória compartilhada com o sistema; métricas dinâmicas limitadas)")
            else:
                stage("gpu.integrated", "gpu", "Adaptador Gráfico Integrado", CapabilityState.UNAVAILABLE, "windows_cim", "Nenhum adaptador gráfico integrado ativo detectado.")

            cuda_info = self._nvidia.detect_cuda_capabilities(has_nvidia_cim_gpu=has_nvidia_cim)
            stage("compute.cuda", "compute", "Aceleração Computacional CUDA", cuda_info.state, "pynvml+env", cuda_info.validation_note)

            vm = psutil.virtual_memory()
            stage("memory.advanced", "memory", "Monitoramento Avançado de RAM e Processos Nexa", CapabilityState.AVAILABLE, "psutil", f"RAM física total: {round(vm.total / (1024**3), 2)} GB")

            volumes = _build_storage_volumes(PROJECT_ROOT, media_by_drive)
            stage("storage.volumes", "storage", "Diagnóstico de Volumes e I/O", CapabilityState.AVAILABLE if volumes else CapabilityState.UNAVAILABLE, "psutil+cim", f"{len(volumes)} volume(s) montado(s) detectado(s).")

            stage("thermal.cpu", "thermal", "Sensor Térmico da CPU (Package)", CapabilityState.UNAVAILABLE, "windows_cpu_package", "Sensor térmico interno do pacote da CPU indisponível sem driver OEM/kernel no Windows.")
            stage("thermal.acpi", "thermal", "Zona Térmica ACPI do Sistema", acpi_state, "windows_acpi", acpi_reason or "Zona térmica ACPI acessível.")

            gpu_temp_ok = any(m.metric_states.get("temperature") == CapabilityState.AVAILABLE for m in self._nvidia.collect_metrics())
            stage("thermal.gpu", "thermal", "Sensor Térmico da GPU NVIDIA", CapabilityState.AVAILABLE if gpu_temp_ok else CapabilityState.UNAVAILABLE, "pynvml", "Leitura térmica via NVML ativa." if gpu_temp_ok else "Sensor térmico da GPU indisponível.")
            stage("thermal.storage", "thermal", "Sensor Térmico de Armazenamento", CapabilityState.UNAVAILABLE, "windows_storage", "Leitura SMART térmica exige privilégios administrativos; não exigido nesta fase.")

            power_info = probe_power_and_battery()
            stage("power.battery", "power", "Monitoramento Energético e Bateria", power_info.state, power_info.provider, power_info.reason or f"Plano ativo: {power_info.power_plan or 'N/D'}")
            stage("runtime.adaptive_governor", "governance", "Gerenciamento Automático de Recursos", CapabilityState.NOT_IMPLEMENTED, "nexa_core", "Planejado para a Fase 06.")

            profile = classify_hardware_profile(int(vm.total), merged_gpus)
            duration_ms = round((time.perf_counter() - t0) * 1000.0, 2)

            new_rev = self._registry.replace_all(staged_entries)
            self._cached_media_by_drive = media_by_drive
            self._last_acpi_temp = (acpi_temp, acpi_state, acpi_reason)

            info = HardwareInfoResponse(
                contract_version=settings.protocol_version,
                revision=new_rev,
                is_stale=False,
                stale_reason=None,
                discovered_at=datetime.now(timezone.utc),
                discovery_duration_ms=duration_ms,
                cpu=cpu_info,
                gpus=merged_gpus,
                primary_gpu_id=primary_gpu_id,
                ram_total_bytes=int(vm.total),
                ram_total_mb=round(vm.total / (1024 * 1024), 2),
                storage_volumes=volumes,
                cuda=cuda_info,
                profile=profile,
            )
            self._cached_info = info
            return info
        except Exception as exc:
            err_reason = f"Falha ao atualizar inventário ({type(exc).__name__}); preservando snapshot anterior."
            self._registry.mark_stale(err_reason)
            if self._cached_info is not None:
                stale_info = self._cached_info.model_copy(update={"is_stale": True, "stale_reason": err_reason})
                self._cached_info = stale_info
                return stale_info
            raise

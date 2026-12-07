import time
from datetime import datetime, timezone
import psutil
from app.core.config import PROJECT_ROOT, settings
from app.schemas.hardware import (
    AdvancedCPUMetrics,
    AdvancedRAMMetrics,
    CapabilityState,
    GPUAdapterMetrics,
    HardwareDiagnosticsResponse,
    HardwareGPUsResponse,
    HardwareMetricsResponse,
    StorageMetrics,
    ThermalDiagnostics,
    ThermalSensorReading,
)
from app.services.hardware.discovery_engine import HardwareDiscoveryEngine, _build_storage_volumes
from app.services.hardware.provider_nvidia import NvidiaNVMLProvider
from app.services.hardware.providers_windows import (
    collect_nexa_process_memory,
    probe_power_and_battery,
    probe_windows_acpi_cpu_temp,
)
from app.services.hardware.registry import HardwareCapabilityRegistry

def _compute_memory_pressure(usage_percent: float) -> str:
    if usage_percent >= 92.0:
        return "critical"
    if usage_percent >= 85.0:
        return "high"
    if usage_percent >= 70.0:
        return "moderate"
    return "low"

class HardwareTelemetryEngine:
    def __init__(
        self,
        registry: HardwareCapabilityRegistry,
        nvidia_provider: NvidiaNVMLProvider,
        discovery_engine: HardwareDiscoveryEngine,
    ) -> None:
        self._registry = registry
        self._nvidia = nvidia_provider
        self._discovery = discovery_engine
        self._cached_metrics: HardwareMetricsResponse | None = None
        self._last_sample_monotonic: float = 0.0
        self._sequence: int = 0
        self._last_thermal_monotonic: float = 0.0
        self._cached_thermal: ThermalDiagnostics | None = None
        self._last_disk_io: tuple[float, int, int] | None = None

    @property
    def cached_metrics(self) -> HardwareMetricsResponse | None:
        return self._cached_metrics

    def reset(self) -> None:
        self._cached_metrics = None
        self._last_sample_monotonic = 0.0
        self._sequence = 0
        self._last_thermal_monotonic = 0.0
        self._cached_thermal = None
        self._last_disk_io = None

    def _collect_thermal(
        self,
        now_utc: datetime,
        now_mono: float,
        gpu_metrics: list[GPUAdapterMetrics],
        force: bool = False,
    ) -> ThermalDiagnostics:
        interval = settings.thermal_interval_seconds
        if (
            not force
            and self._cached_thermal is not None
            and (now_mono - self._last_thermal_monotonic) < interval
        ):
            age = now_mono - self._last_thermal_monotonic
            is_stale = age > (interval * settings.stale_sample_multiplier)
            return self._cached_thermal.model_copy(update={"is_stale": is_stale})

        sensors: list[ThermalSensorReading] = []
        any_throttling: bool | None = None

        # 1A. CPU Package (somente se houver driver OEM/kernel dedicado; nunca confundir com ACPI)
        sensors.append(
            ThermalSensorReading(
                sensor_id="thermal_cpu_package",
                label="CPU Package",
                component="cpu",
                source_type="cpu_package",
                state=CapabilityState.UNAVAILABLE,
                temperature_celsius=None,
                throttle_limit_celsius=None,
                throttling=None,
                provider="windows_cpu_package",
                reason="Temperatura interna do pacote da CPU indisponível sem driver OEM/kernel no Windows.",
            )
        )
        self._registry.register(
            "thermal.cpu",
            "thermal",
            "Sensor Térmico da CPU (Package)",
            CapabilityState.UNAVAILABLE,
            "windows_cpu_package",
            "Temperatura interna do pacote da CPU indisponível sem driver OEM/kernel no Windows.",
        )

        # 1B. ACPI Thermal Zone (zona térmica do sistema / placa-mãe)
        info = self._discovery.cached_info
        if info is not None and not force and self._last_thermal_monotonic == 0.0:
            acpi_temp, acpi_state, acpi_reason = self._discovery.last_acpi_temp
        else:
            acpi_temp, acpi_state, acpi_reason = probe_windows_acpi_cpu_temp()

        sensors.append(
            ThermalSensorReading(
                sensor_id="thermal_acpi_zone",
                label="ACPI Thermal Zone",
                component="system",
                source_type="acpi_thermal_zone",
                state=acpi_state,
                temperature_celsius=acpi_temp,
                throttle_limit_celsius=None,
                throttling=None,
                provider="windows_acpi",
                reason=acpi_reason,
            )
        )
        self._registry.register(
            "thermal.acpi",
            "thermal",
            "Zona Térmica ACPI do Sistema",
            acpi_state,
            "windows_acpi",
            acpi_reason or "Zona térmica ACPI acessível.",
        )

        # 2. GPU NVIDIA: temperatura + motivos reais de throttling (NVML)
        throttle_limits = {d.adapter_id: d.throttle_temp_celsius for d in self._nvidia.devices}
        for gm in gpu_metrics:
            if gm.vendor != "NVIDIA":
                continue
            limit_c = throttle_limits.get(gm.adapter_id)
            if gm.throttling is True:
                any_throttling = True
            elif gm.throttling is False and any_throttling is None:
                any_throttling = False

            if gm.temperature_celsius is not None:
                sensors.append(
                    ThermalSensorReading(
                        sensor_id=f"thermal_{gm.adapter_id}",
                        label=f"{gm.name} Core",
                        component="gpu",
                        source_type="gpu_core",
                        state=CapabilityState.AVAILABLE,
                        temperature_celsius=gm.temperature_celsius,
                        throttle_limit_celsius=limit_c,
                        throttling=gm.throttling,
                        throttle_reasons=list(gm.throttle_reasons),
                        provider="pynvml",
                        reason=None,
                    )
                )
            else:
                sensors.append(
                    ThermalSensorReading(
                        sensor_id=f"thermal_{gm.adapter_id}",
                        label=f"{gm.name} Core",
                        component="gpu",
                        source_type="gpu_core",
                        state=gm.metric_states.get("temperature", CapabilityState.UNAVAILABLE),
                        temperature_celsius=None,
                        throttle_limit_celsius=limit_c,
                        throttling=gm.throttling,
                        throttle_reasons=list(gm.throttle_reasons),
                        provider="pynvml",
                        reason="Sensor térmico da GPU não retornou leitura.",
                    )
                )

        # 3. Armazenamento SMART
        sensors.append(
            ThermalSensorReading(
                sensor_id="thermal_storage_primary",
                label="Armazenamento Principal (SMART)",
                component="storage",
                source_type="storage_smart",
                state=CapabilityState.UNAVAILABLE,
                temperature_celsius=None,
                throttle_limit_celsius=None,
                throttling=None,
                provider="windows_storage",
                reason="Temperatura SMART requer privilégios administrativos no Windows.",
            )
        )

        diag = ThermalDiagnostics(
            sampled_at=now_utc,
            sampling_interval_seconds=interval,
            is_stale=False,
            sensors=sensors,
            throttling_detected=any_throttling,
        )
        self._cached_thermal = diag
        self._last_thermal_monotonic = now_mono
        return diag

    def collect_sample(self, python_proc: psutil.Process, force_thermal: bool = False) -> HardwareMetricsResponse:
        now_utc = datetime.now(timezone.utc)
        now_mono = time.monotonic()

        info = self._discovery.cached_info
        if info is None:
            info = self._discovery.discover()

        nv_metrics = self._nvidia.collect_metrics()
        nv_by_id = {m.adapter_id: m for m in nv_metrics}
        all_gpu_metrics: list[GPUAdapterMetrics] = []

        for adapter in info.gpus:
            if adapter.adapter_id in nv_by_id:
                all_gpu_metrics.append(nv_by_id[adapter.adapter_id])
            else:
                all_gpu_metrics.append(
                    GPUAdapterMetrics(
                        adapter_id=adapter.adapter_id,
                        name=adapter.name,
                        vendor=adapter.vendor,
                        adapter_type=adapter.adapter_type,
                        provider=adapter.provider,
                        state=CapabilityState.DEGRADED,
                        state_reason="Adaptador integrado sem métricas dinâmicas dedicadas nesta fase.",
                        throttling=None,
                        throttle_reasons=[],
                        metric_states={"telemetry": CapabilityState.UNSUPPORTED},
                    )
                )

        thermal = self._collect_thermal(now_utc, now_mono, all_gpu_metrics, force=force_thermal)
        cpu_thermal = next((s for s in thermal.sensors if s.component == "cpu"), None)

        per_core = [round(float(v), 1) for v in psutil.cpu_percent(interval=None, percpu=True)]
        total_cpu = round(sum(per_core) / len(per_core), 1) if per_core else round(float(psutil.cpu_percent(interval=None)), 1)
        cur_freq: float | None = None
        max_freq: float | None = info.cpu.max_freq_mhz
        try:
            freq = psutil.cpu_freq()
            if freq:
                if freq.current and freq.current > 0:
                    cur_freq = round(float(freq.current), 1)
                if freq.max and freq.max > 0:
                    max_freq = round(float(freq.max), 1)
        except Exception:
            pass

        cpu_metrics = AdvancedCPUMetrics(
            usage_percent=min(100.0, max(0.0, total_cpu)),
            per_core_percent=per_core,
            current_freq_mhz=cur_freq,
            max_freq_mhz=max_freq,
            temperature_celsius=cpu_thermal.temperature_celsius if cpu_thermal else None,
            temperature_state=cpu_thermal.state if cpu_thermal else CapabilityState.UNAVAILABLE,
            power_watts=None,
            throttling=cpu_thermal.throttling if cpu_thermal else None,
            throttling_state=CapabilityState.UNAVAILABLE if (cpu_thermal is None or cpu_thermal.throttling is None) else CapabilityState.AVAILABLE,
        )

        vm = psutil.virtual_memory()
        swap = psutil.swap_memory()
        nexa_mem = collect_nexa_process_memory(python_proc)

        virt_total = int(vm.total + swap.total)
        virt_used = int(vm.used + swap.used)
        virt_pct = round((virt_used / virt_total) * 100.0, 2) if virt_total > 0 else None

        ram_metrics = AdvancedRAMMetrics(
            total_bytes=int(vm.total),
            available_bytes=int(vm.available),
            used_bytes=int(vm.used),
            usage_percent=round(float(vm.percent), 2),
            total_mb=round(vm.total / (1024 * 1024), 2),
            available_mb=round(vm.available / (1024 * 1024), 2),
            used_mb=round(vm.used / (1024 * 1024), 2),
            virtual_total_bytes=virt_total,
            virtual_used_bytes=virt_used,
            virtual_usage_percent=virt_pct,
            swap_total_bytes=int(swap.total),
            swap_used_bytes=int(swap.used),
            swap_usage_percent=round(float(swap.percent), 2),
            memory_pressure=_compute_memory_pressure(float(vm.percent)),
            nexa_processes=nexa_mem,
        )

        volumes = _build_storage_volumes(PROJECT_ROOT, self._discovery.cached_media_by_drive)
        read_bps: float | None = None
        write_bps: float | None = None
        io_state = CapabilityState.UNAVAILABLE
        try:
            counters = psutil.disk_io_counters()
            if counters is not None:
                io_state = CapabilityState.AVAILABLE
                if self._last_disk_io is not None:
                    prev_t, prev_r, prev_w = self._last_disk_io
                    dt = max(0.05, now_mono - prev_t)
                    read_bps = round(max(0, counters.read_bytes - prev_r) / dt, 1)
                    write_bps = round(max(0, counters.write_bytes - prev_w) / dt, 1)
                else:
                    read_bps = 0.0
                    write_bps = 0.0
                self._last_disk_io = (now_mono, int(counters.read_bytes), int(counters.write_bytes))
        except Exception:
            io_state = CapabilityState.ERROR

        storage_metrics = StorageMetrics(
            volumes=volumes,
            read_bytes_per_sec=read_bps,
            write_bytes_per_sec=write_bps,
            io_state=io_state,
        )

        power_metrics = probe_power_and_battery()

        self._sequence += 1
        self._last_sample_monotonic = now_mono

        sample = HardwareMetricsResponse(
            contract_version=settings.protocol_version,
            timestamp=now_utc,
            sample_sequence=self._sequence,
            sample_age_seconds=0.0,
            is_stale=False,
            cpu=cpu_metrics,
            gpus=all_gpu_metrics,
            primary_gpu_id=info.primary_gpu_id,
            ram=ram_metrics,
            storage=storage_metrics,
            thermal=thermal,
            power=power_metrics,
            profile=info.profile,
        )
        self._cached_metrics = sample
        return sample

    def get_latest_metrics(self) -> HardwareMetricsResponse | None:
        if self._cached_metrics is None:
            return None
        age = max(0.0, round(time.monotonic() - self._last_sample_monotonic, 3))
        is_stale = age > settings.stale_threshold_seconds
        return self._cached_metrics.model_copy(
            update={
                "sample_age_seconds": age,
                "is_stale": is_stale,
            }
        )

    def build_gpus_response(self) -> HardwareGPUsResponse | None:
        info = self._discovery.cached_info
        metrics = self.get_latest_metrics()
        if info is None or metrics is None:
            return None
        return HardwareGPUsResponse(
            contract_version=settings.protocol_version,
            updated_at=metrics.timestamp,
            primary_gpu_id=info.primary_gpu_id,
            adapters=info.gpus,
            metrics=metrics.gpus,
        )

    def build_diagnostics_response(self) -> HardwareDiagnosticsResponse | None:
        info = self._discovery.cached_info
        metrics = self.get_latest_metrics()
        if info is None or metrics is None:
            return None

        caps = self._registry.snapshot()
        has_error = caps.summary_by_state.get(CapabilityState.ERROR.value, 0) > 0
        has_degraded = caps.summary_by_state.get(CapabilityState.DEGRADED.value, 0) > 0
        overall = (
            CapabilityState.ERROR
            if has_error
            else (CapabilityState.DEGRADED if has_degraded else CapabilityState.AVAILABLE)
        )

        notes: list[str] = [
            f"Perfil preliminar de capacidade: {info.profile.tier.value} (apenas informativo; sem carregamento de modelos).",
            "VRAM dedicada e memória compartilhada de GPU integrada nunca são somadas.",
            "CPU Package e ACPI Thermal Zone são reportados como sensores distintos para evitar falsa atribuição.",
            "Throttling de GPU é derivado exclusivamente de flags reais do NVML (nunca inferido pela temperatura).",
        ]

        return HardwareDiagnosticsResponse(
            contract_version=settings.protocol_version,
            generated_at=datetime.now(timezone.utc),
            overall_state=overall,
            nvml_available=self._nvidia.library_available,
            nvml_initialized=self._nvidia.initialized,
            nvml_error=self._nvidia.init_error,
            capabilities=caps,
            thermal=metrics.thermal,
            cuda=info.cuda,
            power=metrics.power,
            profile=info.profile,
            notes=notes,
        )

import asyncio
from dataclasses import dataclass
import os
import platform
import threading
import time
import uuid
from datetime import datetime, timezone
from fastapi import HTTPException
import psutil
from app.core.config import settings
from app.core.logger import log_event
from app.schemas.hardware import (
    HardwareCapabilitiesResponse,
    HardwareDiagnosticsResponse,
    HardwareGPUsResponse,
    HardwareInfoResponse,
    HardwareMetricsResponse,
    HardwareRefreshResponse,
)
from app.schemas.system import (
    BackendRuntimeMetrics,
    CPUMetrics,
    CacheSampleMetadata,
    GPUImplementationStatus,
    OSInfo,
    ProcessMetrics,
    ProcessorInfo,
    PythonRuntimeInfo,
    RAMMetrics,
    ServiceStatus,
    SystemInfoResponse,
    SystemMetricsResponse,
)
from app.services.hardware.discovery_engine import HardwareDiscoveryEngine
from app.services.hardware.provider_nvidia import NvidiaNVMLProvider
from app.services.hardware.registry import HardwareCapabilityRegistry
from app.services.hardware.telemetry_engine import HardwareTelemetryEngine
from app.services.service_registry import service_registry

@dataclass
class _CachedSample:
    collected_monotonic: float
    data: SystemMetricsResponse
    advanced: HardwareMetricsResponse

class HardwareMonitorService:
    def __init__(self) -> None:
        self._instance_id = uuid.uuid4().hex
        self._started_monotonic = time.monotonic()
        self._process = psutil.Process(os.getpid())
        self._cached_sample: _CachedSample | None = None
        self._cached_system_info: SystemInfoResponse | None = None
        self._thread: threading.Thread | None = None
        self._stop_event = threading.Event()
        self._worker_thread_id: int | None = None
        self._consecutive_failures: int = 0
        self._sequence: int = 0
        self._refresh_lock = asyncio.Lock()

        self.capability_registry = HardwareCapabilityRegistry()
        self.nvidia_provider = NvidiaNVMLProvider()
        self.discovery_engine = HardwareDiscoveryEngine(
            registry=self.capability_registry,
            nvidia_provider=self.nvidia_provider,
        )
        self.telemetry_engine = HardwareTelemetryEngine(
            registry=self.capability_registry,
            nvidia_provider=self.nvidia_provider,
            discovery_engine=self.discovery_engine,
        )

    @property
    def instance_id(self) -> str:
        return self._instance_id

    @property
    def worker_thread_id(self) -> int | None:
        return self._worker_thread_id

    @property
    def is_sampler_running(self) -> bool:
        return self._thread is not None and self._thread.is_alive()

    @property
    def uptime_seconds(self) -> float:
        return round(time.monotonic() - self._started_monotonic, 2)

    def reset_state_for_tests(self) -> None:
        self._stop_event.set()
        if self._thread is not None and self._thread.is_alive():
            self._thread.join(timeout=1.5)
        self._thread = None
        self._stop_event.clear()
        self._worker_thread_id = None
        self._cached_sample = None
        self._cached_system_info = None
        self._consecutive_failures = 0
        self._sequence = 0
        self._started_monotonic = time.monotonic()
        self.telemetry_engine.reset()
        self.discovery_engine._cached_info = None

    def _build_gpu_status_legacy(self) -> GPUImplementationStatus:
        hw = self.discovery_engine.cached_info
        nv_gpus = [g for g in (hw.gpus if hw else []) if g.vendor == "NVIDIA"]
        if nv_gpus:
            g0 = nv_gpus[0]
            vram_txt = f"{int(g0.dedicated_vram_mb)} MB VRAM" if g0.dedicated_vram_mb else "VRAM N/D"
            return GPUImplementationStatus(
                implemented=True,
                monitored=True,
                status=ServiceStatus.AVAILABLE,
                target_phase="Fase 05",
                message=f"GPU dedicada {g0.name} ({vram_txt}) monitorada via NVML na Fase 05.",
            )
        return GPUImplementationStatus(
            implemented=True,
            monitored=False,
            status=ServiceStatus.DEGRADED,
            target_phase="Fase 05",
            message="Motor de GPU da Fase 05 ativo; nenhuma GPU dedicada NVML disponível.",
        )

    def _build_legacy_system_info(self) -> SystemInfoResponse:
        if self._cached_system_info is not None:
            return self._cached_system_info
        hw = self.discovery_engine.cached_info
        uname = platform.uname()
        cpu_model = hw.cpu.model if hw else (uname.processor or platform.processor() or "Unknown CPU")
        self._cached_system_info = SystemInfoResponse(
            os=OSInfo(
                system=uname.system,
                release=uname.release,
                version=uname.version,
                architecture=uname.machine,
                machine=uname.machine,
            ),
            processor=ProcessorInfo(
                name=cpu_model,
                physical_cores=psutil.cpu_count(logical=False),
                logical_cores=psutil.cpu_count(logical=True) or 1,
            ),
            python=PythonRuntimeInfo(
                version=platform.python_version(),
                implementation=platform.python_implementation(),
            ),
            gpu=self._build_gpu_status_legacy(),
            collected_at=datetime.now(timezone.utc),
        )
        return self._cached_system_info

    def get_system_info(self) -> SystemInfoResponse:
        return self._build_legacy_system_info()

    def get_hardware_info(self) -> HardwareInfoResponse:
        if self.discovery_engine.cached_info is None:
            self._cached_system_info = None
            return self.discovery_engine.discover()
        return self.discovery_engine.cached_info

    def get_capabilities(self) -> HardwareCapabilitiesResponse:
        if self.discovery_engine.cached_info is None:
            self.discovery_engine.discover()
        return self.capability_registry.snapshot()

    def _sync_legacy_from_advanced(self, adv: HardwareMetricsResponse) -> SystemMetricsResponse:
        try:
            proc_cpu = round(float(self._process.cpu_percent(interval=None)), 1)
            threads_count = max(1, int(self._process.num_threads()))
        except Exception:
            proc_cpu = 0.0
            threads_count = 1
        warnings: list[str] = []
        if adv.cpu.usage_percent > settings.max_cpu_percent_threshold:
            warnings.append(f"CPU acima do limite ({adv.cpu.usage_percent:.1f}% > {settings.max_cpu_percent_threshold:.1f}%).")
        if adv.ram.usage_percent > settings.max_ram_percent_threshold:
            warnings.append(f"RAM acima do limite ({adv.ram.usage_percent:.1f}% > {settings.max_ram_percent_threshold:.1f}%).")
        svc = service_registry.get("hardware_monitoring")
        runtime_status = svc.status if svc else ServiceStatus.RUNNING
        return SystemMetricsResponse(
            timestamp=adv.timestamp,
            cache=CacheSampleMetadata(
                sample_sequence=adv.sample_sequence,
                collected_at=adv.timestamp,
                sample_age_seconds=adv.sample_age_seconds,
                sampling_interval_seconds=settings.monitoring_interval_seconds,
                is_stale=adv.is_stale,
            ),
            cpu=CPUMetrics(
                usage_percent=adv.cpu.usage_percent,
                current_freq_mhz=adv.cpu.current_freq_mhz,
                min_freq_mhz=None,
                max_freq_mhz=adv.cpu.max_freq_mhz,
                per_core_percent=adv.cpu.per_core_percent,
            ),
            ram=RAMMetrics(
                total_bytes=adv.ram.total_bytes,
                used_bytes=adv.ram.used_bytes,
                available_bytes=adv.ram.available_bytes,
                total_mb=adv.ram.total_mb,
                used_mb=adv.ram.used_mb,
                available_mb=adv.ram.available_mb,
                usage_percent=adv.ram.usage_percent,
            ),
            process=ProcessMetrics(
                pid=os.getpid(),
                memory_rss_bytes=adv.ram.nexa_processes.python_backend_rss_bytes,
                memory_rss_mb=adv.ram.nexa_processes.python_backend_rss_mb,
                threads_count=threads_count,
                cpu_percent=proc_cpu,
            ),
            backend=BackendRuntimeMetrics(
                status=runtime_status,
                uptime_seconds=self.uptime_seconds,
                within_limits=len(warnings) == 0,
                warnings=warnings,
            ),
            gpu=self._build_gpu_status_legacy(),
        )

    def _read_raw_sample(self, sequence: int) -> _CachedSample:
        self.telemetry_engine._sequence = max(0, sequence - 1)
        adv = self.telemetry_engine.collect_sample(self._process)
        legacy = self._sync_legacy_from_advanced(adv)
        return _CachedSample(
            collected_monotonic=time.monotonic(),
            data=legacy,
            advanced=adv,
        )

    def collect_once(self) -> SystemMetricsResponse:
        self._sequence += 1
        sample = self._read_raw_sample(self._sequence)
        self._cached_sample = sample
        self._consecutive_failures = 0
        return sample.data

    async def refresh_hardware(self) -> HardwareRefreshResponse:
        async with self._refresh_lock:
            self._cached_system_info = None
            info = await asyncio.to_thread(self.discovery_engine.discover)
            if not info.is_stale:
                self._sequence += 1
                adv = await asyncio.to_thread(self.telemetry_engine.collect_sample, self._process, True)
                legacy = self._sync_legacy_from_advanced(adv)
                self._cached_sample = _CachedSample(
                    collected_monotonic=time.monotonic(),
                    data=legacy,
                    advanced=adv,
                )
            caps = self.capability_registry.snapshot()
            log_event("INFO", "hardware_monitor", "hardware_refreshed", f"Hardware atualizado (rev={info.revision}, stale={info.is_stale})")
            return HardwareRefreshResponse(
                revision=info.revision,
                is_stale=info.is_stale,
                stale_reason=info.stale_reason,
                discovered_at=info.discovered_at,
                discovery_duration_ms=info.discovery_duration_ms,
                capabilities_summary=caps.summary_by_state,
                profile_tier=info.profile.tier,
            )

    def _ensure_enabled(self) -> None:
        if not settings.enable_hardware_monitoring:
            raise HTTPException(status_code=503, detail="Monitoramento desabilitado.")

    async def get_system_metrics(self) -> SystemMetricsResponse:
        self._ensure_enabled()
        if self._cached_sample is None:
            return await asyncio.to_thread(self.collect_once)
        age = max(0.0, round(time.monotonic() - self._cached_sample.collected_monotonic, 3))
        is_stale = age > settings.stale_threshold_seconds
        updated_cache = self._cached_sample.data.cache.model_copy(
            update={"sample_age_seconds": age, "is_stale": is_stale}
        )
        return self._cached_sample.data.model_copy(update={"cache": updated_cache})

    async def get_hardware_metrics(self) -> HardwareMetricsResponse:
        self._ensure_enabled()
        if self._cached_sample is None:
            await asyncio.to_thread(self.collect_once)
        assert self._cached_sample is not None
        age = max(0.0, round(time.monotonic() - self._cached_sample.collected_monotonic, 3))
        is_stale = age > settings.stale_threshold_seconds
        return self._cached_sample.advanced.model_copy(
            update={"sample_age_seconds": age, "is_stale": is_stale}
        )

    async def get_hardware_gpus(self) -> HardwareGPUsResponse:
        self._ensure_enabled()
        if self.telemetry_engine.cached_metrics is None:
            await self.get_hardware_metrics()
        resp = self.telemetry_engine.build_gpus_response()
        assert resp is not None
        return resp

    async def get_hardware_diagnostics(self) -> HardwareDiagnosticsResponse:
        self._ensure_enabled()
        if self.telemetry_engine.cached_metrics is None:
            await self.get_hardware_metrics()
        resp = self.telemetry_engine.build_diagnostics_response()
        assert resp is not None
        return resp

    def _thread_worker(self) -> None:
        self._worker_thread_id = threading.get_ident()
        while not self._stop_event.wait(settings.monitoring_interval_seconds):
            try:
                next_seq = self._sequence + 1
                sample = self._read_raw_sample(next_seq)
                self._sequence = next_seq
                self._cached_sample = sample
                self._consecutive_failures = 0
                if settings.enable_hardware_monitoring:
                    svc = service_registry.get("hardware_monitoring")
                    if svc and svc.status != ServiceStatus.RUNNING:
                        service_registry.set_status("hardware_monitoring", ServiceStatus.RUNNING, "Ativo")
            except Exception as exc:
                self._consecutive_failures += 1
                log_event("ERROR", "hardware_monitor", "metrics_collection_error", f"Erro: {type(exc).__name__}", exc_info=True)
                if settings.enable_hardware_monitoring and self._consecutive_failures >= 3:
                    service_registry.set_status("hardware_monitoring", ServiceStatus.DEGRADED, f"Erro: {type(exc).__name__}")

    async def start(self) -> None:
        if not settings.enable_hardware_monitoring:
            service_registry.set_status("hardware_monitoring", ServiceStatus.DISABLED, "Desabilitado")
            return
        if self.is_sampler_running:
            return
        psutil.cpu_percent(interval=None)
        self._process.cpu_percent(interval=None)
        self.telemetry_engine.reset()
        self._cached_system_info = None
        self._consecutive_failures = 0
        self._stop_event.clear()
        info = await asyncio.to_thread(self.discovery_engine.discover)
        self._sequence = 1
        self._cached_sample = await asyncio.to_thread(self._read_raw_sample, 1)
        self._thread = threading.Thread(target=self._thread_worker, name="nexa-hw-sampler", daemon=True)
        self._thread.start()
        for _ in range(20):
            if self._worker_thread_id is not None:
                break
            await asyncio.sleep(0.01)
        service_registry.set_status("hardware_monitoring", ServiceStatus.RUNNING, f"Ativo ({len(info.gpus)} GPU)")

    async def stop(self) -> None:
        self._stop_event.set()
        if self._thread is not None and self._thread.is_alive():
            await asyncio.to_thread(self._thread.join, 2.0)
        self._thread = None
        self._worker_thread_id = None
        self.nvidia_provider.shutdown()
        svc = service_registry.get("hardware_monitoring")
        if svc and svc.implemented and svc.status != ServiceStatus.DISABLED:
            service_registry.set_status("hardware_monitoring", ServiceStatus.STOPPED, "Encerrado")

hardware_monitor = HardwareMonitorService()

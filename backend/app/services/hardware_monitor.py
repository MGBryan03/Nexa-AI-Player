import asyncio
from concurrent.futures import ThreadPoolExecutor
import contextlib
import os
import platform
import threading
import time
import uuid
from dataclasses import dataclass
from datetime import datetime, timezone
import psutil
from app.core.config import settings
from app.core.exceptions import MetricsCollectionError, ServiceUnavailableError
from app.core.logger import log_event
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
from app.services.service_registry import service_registry

@dataclass(slots=True)
class _CachedSample:
    sequence: int
    collected_at_utc: datetime
    collected_monotonic: float
    cpu: CPUMetrics
    ram: RAMMetrics
    process: ProcessMetrics
    warnings: list[str]

class HardwareMonitorService:
    def __init__(self) -> None:
        self._instance_id: str = str(uuid.uuid4())
        self._start_monotonic = time.monotonic()
        self._process: psutil.Process | None = None
        self._cached_sample: _CachedSample | None = None
        self._sample_lock = asyncio.Lock()
        self._lifecycle_lock = asyncio.Lock()
        self._sampler_task: asyncio.Task[None] | None = None
        self._executor: ThreadPoolExecutor | None = None
        self._worker_thread_id: int | None = None
        self._running = False
        self._stopping = False
        self._calibrated = False
        self._consecutive_failures = 0

    @property
    def instance_id(self) -> str:
        return self._instance_id

    @property
    def worker_thread_id(self) -> int | None:
        return self._worker_thread_id

    @property
    def uptime_seconds(self) -> float:
        return round(max(0.0, time.monotonic() - self._start_monotonic), 3)

    @property
    def is_sampler_running(self) -> bool:
        return self._running and self._sampler_task is not None and not self._sampler_task.done()

    def _get_or_create_executor(self) -> ThreadPoolExecutor:
        if self._executor is None:
            self._executor = ThreadPoolExecutor(
                max_workers=1,
                thread_name_prefix="nexa-hw-monitor",
            )
        return self._executor

    def _ensure_enabled(self) -> None:
        svc = service_registry.get("hardware_monitoring")
        if not settings.enable_hardware_monitoring or (svc and svc.status == ServiceStatus.DISABLED):
            raise ServiceUnavailableError(
                "hardware_monitoring",
                "O serviço de monitoramento de hardware está desabilitado.",
            )

    def _calibrate_and_read_first_sample(self, sequence: int) -> _CachedSample:
        self._worker_thread_id = threading.get_ident()
        if self._process is None:
            self._process = psutil.Process(os.getpid())

        psutil.cpu_percent(interval=None)
        psutil.cpu_percent(interval=None, percpu=True)
        self._process.cpu_percent(interval=None)

        time.sleep(0.05)
        self._calibrated = True
        return self._read_raw_sample(sequence)

    def _read_raw_sample(self, sequence: int) -> _CachedSample:
        current_tid = threading.get_ident()
        if self._worker_thread_id is None:
            self._worker_thread_id = current_tid

        if self._process is None:
            self._process = psutil.Process(os.getpid())

        if not self._calibrated:
            psutil.cpu_percent(interval=None)
            psutil.cpu_percent(interval=None, percpu=True)
            self._process.cpu_percent(interval=None)
            time.sleep(0.05)
            self._calibrated = True

        cpu_percent = min(100.0, max(0.0, float(psutil.cpu_percent(interval=None))))
        per_core = [min(100.0, max(0.0, float(val))) for val in psutil.cpu_percent(interval=None, percpu=True)]

        freq = psutil.cpu_freq()
        current_freq = round(freq.current, 2) if freq and freq.current is not None else None
        min_freq = round(freq.min, 2) if freq and freq.min is not None else None
        max_freq = round(freq.max, 2) if freq and freq.max is not None else None

        vm = psutil.virtual_memory()
        bytes_per_mb = 1024 * 1024

        mem_info = self._process.memory_info()
        proc_rss_mb = round(mem_info.rss / bytes_per_mb, 2)
        proc_cpu = round(max(0.0, float(self._process.cpu_percent(interval=None))), 2)

        warnings: list[str] = []
        if cpu_percent > settings.max_cpu_percent_threshold:
            warnings.append(
                f"Uso total de CPU ({cpu_percent}%) acima do limite ({settings.max_cpu_percent_threshold}%)."
            )
        if vm.percent > settings.max_ram_percent_threshold:
            warnings.append(
                f"Uso total de RAM ({vm.percent}%) acima do limite ({settings.max_ram_percent_threshold}%)."
            )

        return _CachedSample(
            sequence=sequence,
            collected_at_utc=datetime.now(timezone.utc),
            collected_monotonic=time.monotonic(),
            cpu=CPUMetrics(
                usage_percent=round(cpu_percent, 2),
                current_freq_mhz=current_freq,
                min_freq_mhz=min_freq,
                max_freq_mhz=max_freq,
                per_core_percent=per_core,
            ),
            ram=RAMMetrics(
                total_bytes=vm.total,
                used_bytes=vm.used,
                available_bytes=vm.available,
                total_mb=round(vm.total / bytes_per_mb, 2),
                used_mb=round(vm.used / bytes_per_mb, 2),
                available_mb=round(vm.available / bytes_per_mb, 2),
                usage_percent=round(float(vm.percent), 2),
            ),
            process=ProcessMetrics(
                pid=self._process.pid,
                memory_rss_bytes=mem_info.rss,
                memory_rss_mb=proc_rss_mb,
                threads_count=self._process.num_threads(),
                cpu_percent=proc_cpu,
            ),
            warnings=warnings,
        )

    async def collect_sample_once(self, force: bool = False, initial_calibration: bool = False) -> _CachedSample:
        self._ensure_enabled()
        if self._stopping:
            raise ServiceUnavailableError("hardware_monitoring", "Monitoramento em processo de encerramento.")

        async with self._sample_lock:
            if self._stopping:
                raise ServiceUnavailableError("hardware_monitoring", "Monitoramento em processo de encerramento.")

            now_mono = time.monotonic()
            if (
                not force
                and self._cached_sample is not None
                and (now_mono - self._cached_sample.collected_monotonic) < settings.monitoring_interval_seconds
            ):
                return self._cached_sample

            next_seq = 1 if self._cached_sample is None else self._cached_sample.sequence + 1
            reader = self._calibrate_and_read_first_sample if initial_calibration else self._read_raw_sample
            loop = asyncio.get_running_loop()
            executor = self._get_or_create_executor()

            try:
                sample = await loop.run_in_executor(executor, reader, next_seq)

                if self._stopping:
                    raise ServiceUnavailableError("hardware_monitoring", "Monitoramento encerrado durante a coleta.")

                self._cached_sample = sample

                if self._consecutive_failures > 0:
                    self._consecutive_failures = 0
                    log_event("INFO", "hardware_monitor", "collection_recovered", "Coleta de hardware recuperada.")

                if sample.warnings:
                    service_registry.set_status(
                        "hardware_monitoring",
                        ServiceStatus.DEGRADED,
                        "; ".join(sample.warnings),
                    )
                else:
                    service_registry.set_status(
                        "hardware_monitoring",
                        ServiceStatus.RUNNING,
                        "Monitoramento periódico ativo",
                    )
                return sample
            except ServiceUnavailableError:
                raise
            except Exception as exc:
                if self._stopping:
                    raise ServiceUnavailableError("hardware_monitoring", "Monitoramento encerrado.") from exc

                self._consecutive_failures += 1
                target_status = ServiceStatus.DEGRADED if self._cached_sample is not None else ServiceStatus.ERROR
                service_registry.set_status(
                    "hardware_monitoring",
                    target_status,
                    f"Falha na coleta de hardware ({self._consecutive_failures}x): {type(exc).__name__}",
                )
                log_event(
                    "ERROR",
                    "hardware_monitor",
                    "sample_collection_failed",
                    f"Erro ao amostrar hardware: {type(exc).__name__}",
                    data={
                        "consecutive_failures": self._consecutive_failures,
                        "has_cached_sample": self._cached_sample is not None,
                    },
                    exc_info=True,
                )
                if self._cached_sample is not None:
                    return self._cached_sample
                raise MetricsCollectionError("Falha ao coletar métricas reais do hardware.") from exc

    async def _sampler_loop(self) -> None:
        while self._running and not self._stopping:
            try:
                await asyncio.sleep(settings.monitoring_interval_seconds)
                if not self._running or self._stopping:
                    break
                await self.collect_sample_once(force=True)
            except asyncio.CancelledError:
                break
            except Exception:
                continue

    async def start(self) -> None:
        async with self._lifecycle_lock:
            self._instance_id = str(uuid.uuid4())
            self._start_monotonic = time.monotonic()
            if not settings.enable_hardware_monitoring:
                service_registry.set_status("hardware_monitoring", ServiceStatus.DISABLED, "Desabilitado via configuração")
                return

            if self.is_sampler_running:
                return

            self._cached_sample = None
            self._consecutive_failures = 0
            self._calibrated = False
            self._worker_thread_id = None
            self._stopping = False
            self._get_or_create_executor()

            service_registry.set_status(
                "hardware_monitoring",
                ServiceStatus.INITIALIZING,
                "Calibrando sensores de hardware em thread dedicada",
            )
            self._running = True
            await self.collect_sample_once(force=True, initial_calibration=True)
            self._sampler_task = asyncio.create_task(self._sampler_loop(), name="nexa-hardware-sampler")

    async def stop(self) -> None:
        async with self._lifecycle_lock:
            self._stopping = True
            self._running = False
            task = self._sampler_task
            self._sampler_task = None
            if task is not None:
                task.cancel()
                with contextlib.suppress(asyncio.CancelledError):
                    await task

            async with self._sample_lock:
                self._cached_sample = None
                self._calibrated = False
                self._worker_thread_id = None

            if self._executor is not None:
                self._executor.shutdown(wait=True, cancel_futures=True)
                self._executor = None

            svc = service_registry.get("hardware_monitoring")
            if svc and svc.status not in {ServiceStatus.DISABLED, ServiceStatus.NOT_IMPLEMENTED}:
                service_registry.set_status("hardware_monitoring", ServiceStatus.STOPPED, "Monitoramento encerrado")

    def reset_state_for_tests(self) -> None:
        self._instance_id = str(uuid.uuid4())
        self._start_monotonic = time.monotonic()
        self._cached_sample = None
        self._consecutive_failures = 0
        self._calibrated = False
        self._worker_thread_id = None
        self._running = False
        self._stopping = False
        if self._sampler_task and not self._sampler_task.done():
            self._sampler_task.cancel()
        self._sampler_task = None
        if self._executor is not None:
            self._executor.shutdown(wait=False, cancel_futures=True)
            self._executor = None

    def get_system_info(self) -> SystemInfoResponse:
        uname = platform.uname()
        proc_name = uname.processor or platform.processor() or "Desconhecido"
        logical_cores = psutil.cpu_count(logical=True) or 1
        physical_cores = psutil.cpu_count(logical=False)

        return SystemInfoResponse(
            os=OSInfo(
                system=uname.system,
                release=uname.release,
                version=uname.version,
                architecture=platform.architecture()[0],
                machine=uname.machine,
            ),
            processor=ProcessorInfo(
                name=proc_name,
                physical_cores=physical_cores,
                logical_cores=logical_cores,
            ),
            python=PythonRuntimeInfo(
                version=platform.python_version(),
                implementation=platform.python_implementation(),
            ),
            gpu=GPUImplementationStatus(),
            collected_at=datetime.now(timezone.utc),
        )

    async def get_system_metrics(self) -> SystemMetricsResponse:
        self._ensure_enabled()
        sample = self._cached_sample
        if sample is None:
            sample = await self.collect_sample_once(force=True)

        age_seconds = round(max(0.0, time.monotonic() - sample.collected_monotonic), 3)
        is_stale = age_seconds > settings.stale_threshold_seconds

        warnings = list(sample.warnings)
        if is_stale:
            warnings.append(
                f"Amostra em cache desatualizada ({age_seconds}s > limite de {settings.stale_threshold_seconds}s)."
            )
            svc = service_registry.get("hardware_monitoring")
            if svc and svc.status == ServiceStatus.RUNNING:
                service_registry.set_status(
                    "hardware_monitoring",
                    ServiceStatus.DEGRADED,
                    f"Amostra desatualizada ({age_seconds}s)",
                )

        backend_svc = service_registry.get("backend")
        backend_status = backend_svc.status if backend_svc else ServiceStatus.RUNNING

        return SystemMetricsResponse(
            timestamp=datetime.now(timezone.utc),
            cache=CacheSampleMetadata(
                sample_sequence=sample.sequence,
                collected_at=sample.collected_at_utc,
                sample_age_seconds=age_seconds,
                sampling_interval_seconds=settings.monitoring_interval_seconds,
                is_stale=is_stale,
            ),
            cpu=sample.cpu,
            ram=sample.ram,
            process=sample.process,
            backend=BackendRuntimeMetrics(
                status=backend_status,
                uptime_seconds=self.uptime_seconds,
                within_limits=len(warnings) == 0,
                warnings=warnings,
            ),
            gpu=GPUImplementationStatus(),
        )

hardware_monitor = HardwareMonitorService()

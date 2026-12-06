import os
import platform
import sys
import time
from datetime import datetime, timezone
import psutil
from app.core.config import settings
from app.core.exceptions import MetricsCollectionError, ServiceUnavailableError
from app.core.logger import log_event
from app.schemas.system import (
    BackendRuntimeMetrics,
    CPUMetrics,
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


class HardwareMonitorService:
    def __init__(self) -> None:
        self._start_monotonic = time.monotonic()
        self._process = psutil.Process(os.getpid())
        # Primeira leitura para calibrar o delta sem bloquear requisições
        psutil.cpu_percent(interval=None)
        self._process.cpu_percent(interval=None)

    def reset_uptime(self) -> None:
        self._start_monotonic = time.monotonic()

    @property
    def uptime_seconds(self) -> float:
        return round(max(0.0, time.monotonic() - self._start_monotonic), 3)

    def _ensure_enabled(self) -> None:
        svc = service_registry.get("hardware_monitoring")
        if not settings.enable_hardware_monitoring or (svc and svc.status == ServiceStatus.DISABLED):
            raise ServiceUnavailableError("hardware_monitoring", "O serviço de monitoramento de hardware está desabilitado.")

    def get_system_info(self) -> SystemInfoResponse:
        self._ensure_enabled()
        try:
            uname = platform.uname()
            cpu_name = uname.processor or platform.processor() or "Processador não identificado pelo SO"

            return SystemInfoResponse(
                os=OSInfo(
                    system=uname.system,
                    release=uname.release,
                    version=uname.version,
                    architecture=platform.architecture()[0],
                    machine=uname.machine,
                ),
                processor=ProcessorInfo(
                    name=cpu_name,
                    physical_cores=psutil.cpu_count(logical=False),
                    logical_cores=psutil.cpu_count(logical=True) or 1,
                ),
                python=PythonRuntimeInfo(
                    version=platform.python_version(),
                    implementation=platform.python_implementation(),
                    executable=sys.executable,
                ),
                gpu=GPUImplementationStatus(),
                collected_at=datetime.now(timezone.utc),
            )
        except Exception as exc:
            log_event("ERROR", "hardware_monitor", "system_info_error", str(exc), exc_info=True)
            raise MetricsCollectionError("Não foi possível obter as informações estáticas do sistema.") from exc

    def get_system_metrics(self) -> SystemMetricsResponse:
        self._ensure_enabled()
        try:
            cpu_percent = float(psutil.cpu_percent(interval=None))
            per_core = [float(val) for val in psutil.cpu_percent(interval=None, percpu=True)]

            freq = psutil.cpu_freq()
            current_freq = round(freq.current, 2) if freq and freq.current is not None else None
            min_freq = round(freq.min, 2) if freq and freq.min is not None else None
            max_freq = round(freq.max, 2) if freq and freq.max is not None else None

            vm = psutil.virtual_memory()
            bytes_per_mb = 1024 * 1024

            mem_info = self._process.memory_info()
            proc_rss_mb = round(mem_info.rss / bytes_per_mb, 2)
            proc_cpu = round(float(self._process.cpu_percent(interval=None)), 2)

            warnings: list[str] = []
            if cpu_percent > settings.max_cpu_percent_threshold:
                warnings.append(f"Uso total de CPU ({cpu_percent}%) acima do limite ({settings.max_cpu_percent_threshold}%).")
            if vm.percent > settings.max_ram_percent_threshold:
                warnings.append(f"Uso total de RAM ({vm.percent}%) acima do limite ({settings.max_ram_percent_threshold}%).")

            backend_svc = service_registry.get("backend")
            backend_status = backend_svc.status if backend_svc else ServiceStatus.RUNNING

            return SystemMetricsResponse(
                timestamp=datetime.now(timezone.utc),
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
                backend=BackendRuntimeMetrics(
                    status=backend_status,
                    uptime_seconds=self.uptime_seconds,
                    within_limits=len(warnings) == 0,
                    warnings=warnings,
                ),
                gpu=GPUImplementationStatus(),
            )
        except ServiceUnavailableError:
            raise
        except Exception as exc:
            log_event("ERROR", "hardware_monitor", "metrics_collection_error", str(exc), exc_info=True)
            raise MetricsCollectionError("Falha ao coletar métricas em tempo real do hardware.") from exc


hardware_monitor = HardwareMonitorService()


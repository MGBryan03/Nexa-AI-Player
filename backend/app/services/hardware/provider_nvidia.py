import importlib
import importlib.util
import os
import re
import shutil
from dataclasses import dataclass
from typing import Any
from app.schemas.hardware import (
    CUDACapabilitiesInfo,
    CapabilityState,
    GPUAdapterInfo,
    GPUAdapterMetrics,
    GPUAdapterType,
)


def _decode_str(value: Any) -> str:
    if isinstance(value, bytes):
        return value.decode("utf-8", errors="replace").strip()
    return str(value).strip()


def _decode_nvml_throttle_reasons(nvml_mod: Any, raw_mask: int) -> tuple[bool, list[str]]:
    flag_specs = [
        ("NVML_CLOCKS_THROTTLE_REASON_SW_POWER_CAP", 0x0000000000000004, "sw_power_cap"),
        ("NVML_CLOCKS_THROTTLE_REASON_HW_SLOWDOWN", 0x0000000000000008, "hw_slowdown"),
        ("NVML_CLOCKS_THROTTLE_REASON_SYNC_BOOST", 0x0000000000000010, "sync_boost"),
        ("NVML_CLOCKS_THROTTLE_REASON_SW_THERMAL_SLOWDOWN", 0x0000000000000020, "sw_thermal_slowdown"),
        ("NVML_CLOCKS_THROTTLE_REASON_HW_THERMAL_SLOWDOWN", 0x0000000000000040, "hw_thermal_slowdown"),
        ("NVML_CLOCKS_THROTTLE_REASON_HW_POWER_BRAKE_SLOWDOWN", 0x0000000000000080, "hw_power_brake_slowdown"),
    ]
    active: list[str] = []
    for attr_name, default_bit, label in flag_specs:
        bit = int(getattr(nvml_mod, attr_name, default_bit))
        if raw_mask & bit:
            active.append(label)
    return (len(active) > 0), active


@dataclass(slots=True)
class NVMLDeviceRecord:
    index: int
    adapter_id: str
    name: str
    uuid: str | None
    pci_bus_id: str | None
    driver_version: str | None
    compute_capability: str | None
    total_vram_bytes: int | None
    throttle_temp_celsius: float | None


class NvidiaNVMLProvider:
    def __init__(self, nvml_module: Any | None = None) -> None:
        self._injected_module = nvml_module
        self._nvml: Any | None = None
        self._library_available: bool = False
        self._initialized: bool = False
        self._init_error: str | None = None
        self._driver_version: str | None = None
        self._cuda_driver_version: str | None = None
        self._devices: list[NVMLDeviceRecord] = []

    @property
    def library_available(self) -> bool:
        return self._library_available

    @property
    def initialized(self) -> bool:
        return self._initialized

    @property
    def init_error(self) -> str | None:
        return self._init_error

    @property
    def driver_version(self) -> str | None:
        return self._driver_version

    @property
    def devices(self) -> list[NVMLDeviceRecord]:
        return list(self._devices)

    def initialize(self) -> bool:
        self.shutdown()
        self._init_error = None
        self._devices = []
        self._driver_version = None
        self._cuda_driver_version = None

        if self._injected_module is not None:
            self._nvml = self._injected_module
            self._library_available = True
        else:
            try:
                self._nvml = importlib.import_module("pynvml")
                self._library_available = True
            except Exception as exc:
                self._nvml = None
                self._library_available = False
                self._init_error = f"Biblioteca pynvml indisponível: {type(exc).__name__}"
                return False

        try:
            self._nvml.nvmlInit()
            self._initialized = True
        except Exception as exc:
            self._initialized = False
            self._init_error = f"Falha ao inicializar NVML: {exc}"
            return False

        try:
            self._driver_version = _decode_str(self._nvml.nvmlSystemGetDriverVersion())
        except Exception:
            self._driver_version = None

        try:
            raw_cuda = int(self._nvml.nvmlSystemGetCudaDriverVersion())
            major = raw_cuda // 1000
            minor = (raw_cuda % 1000) // 10
            if major > 0:
                self._cuda_driver_version = f"{major}.{minor}"
        except Exception:
            self._cuda_driver_version = None

        try:
            count = int(self._nvml.nvmlDeviceGetCount())
        except Exception as exc:
            self._init_error = f"Falha ao enumerar GPUs NVML: {exc}"
            return True

        for idx in range(count):
            try:
                handle = self._nvml.nvmlDeviceGetHandleByIndex(idx)
                name = _decode_str(self._nvml.nvmlDeviceGetName(handle))
            except Exception:
                continue

            uuid: str | None = None
            try:
                uuid = _decode_str(self._nvml.nvmlDeviceGetUUID(handle))
            except Exception:
                uuid = None

            pci_bus: str | None = None
            try:
                pci_info = self._nvml.nvmlDeviceGetPciInfo(handle)
                pci_bus = _decode_str(getattr(pci_info, "busId", "")) or None
            except Exception:
                pci_bus = None

            cc_str: str | None = None
            try:
                major, minor = self._nvml.nvmlDeviceGetCudaComputeCapability(handle)
                cc_str = f"{int(major)}.{int(minor)}"
            except Exception:
                cc_str = None

            total_vram: int | None = None
            try:
                mem = self._nvml.nvmlDeviceGetMemoryInfo(handle)
                total_vram = int(mem.total)
            except Exception:
                total_vram = None

            throttle_temp: float | None = None
            try:
                threshold_enum = getattr(self._nvml, "NVML_TEMPERATURE_THRESHOLD_SLOWDOWN", 1)
                t_val = self._nvml.nvmlDeviceGetTemperatureThreshold(handle, threshold_enum)
                if isinstance(t_val, (int, float)) and 30 <= t_val <= 130:
                    throttle_temp = float(t_val)
            except Exception:
                throttle_temp = None

            stable_raw = uuid or pci_bus or f"nvidia_gpu_{idx}"
            clean_id = re.sub(r"[^a-zA-Z0-9_-]+", "_", stable_raw.lower()).strip("_")
            adapter_id = f"nv_{clean_id[:48]}"

            self._devices.append(
                NVMLDeviceRecord(
                    index=idx,
                    adapter_id=adapter_id,
                    name=name,
                    uuid=uuid,
                    pci_bus_id=pci_bus,
                    driver_version=self._driver_version,
                    compute_capability=cc_str,
                    total_vram_bytes=total_vram,
                    throttle_temp_celsius=throttle_temp,
                )
            )

        return True

    def shutdown(self) -> None:
        if self._initialized and self._nvml is not None:
            try:
                self._nvml.nvmlShutdown()
            except Exception:
                pass
        self._initialized = False

    def build_adapter_infos(self) -> list[GPUAdapterInfo]:
        infos: list[GPUAdapterInfo] = []
        for dev in self._devices:
            vram_mb = round(dev.total_vram_bytes / (1024 * 1024), 2) if dev.total_vram_bytes is not None else None
            infos.append(
                GPUAdapterInfo(
                    adapter_id=dev.adapter_id,
                    name=dev.name,
                    vendor="NVIDIA",
                    adapter_type=GPUAdapterType.DEDICATED,
                    device_id=dev.uuid,
                    pci_bus_id=dev.pci_bus_id,
                    driver_version=dev.driver_version,
                    dedicated_vram_bytes=dev.total_vram_bytes,
                    dedicated_vram_mb=vram_mb,
                    shared_system_memory_bytes=None,
                    shared_system_memory_mb=None,
                    vram_source="pynvml",
                    provider="pynvml",
                    state=CapabilityState.AVAILABLE if dev.total_vram_bytes is not None else CapabilityState.DEGRADED,
                    state_reason="GPU dedicada NVIDIA monitorada via NVML",
                    inference_candidate=True,
                )
            )
        return infos

    def collect_metrics(self) -> list[GPUAdapterMetrics]:
        if not self._initialized or self._nvml is None:
            return []

        results: list[GPUAdapterMetrics] = []
        for dev in self._devices:
            metric_states: dict[str, CapabilityState] = {}
            try:
                handle = self._nvml.nvmlDeviceGetHandleByIndex(dev.index)
            except Exception as exc:
                results.append(
                    GPUAdapterMetrics(
                        adapter_id=dev.adapter_id,
                        name=dev.name,
                        vendor="NVIDIA",
                        adapter_type=GPUAdapterType.DEDICATED,
                        provider="pynvml",
                        state=CapabilityState.ERROR,
                        state_reason=f"Handle NVML inacessível: {exc}",
                        metric_states={"device": CapabilityState.ERROR},
                    )
                )
                continue

            vram_total: int | None = None
            vram_used: int | None = None
            vram_free: int | None = None
            vram_pct: float | None = None
            try:
                mem = self._nvml.nvmlDeviceGetMemoryInfo(handle)
                vram_total = int(mem.total)
                vram_used = int(mem.used)
                vram_free = int(mem.free)
                if vram_total > 0:
                    vram_pct = round((vram_used / vram_total) * 100.0, 2)
                metric_states["vram"] = CapabilityState.AVAILABLE
            except Exception:
                metric_states["vram"] = CapabilityState.UNSUPPORTED

            gpu_util: float | None = None
            try:
                util = self._nvml.nvmlDeviceGetUtilizationRates(handle)
                gpu_util = round(float(util.gpu), 1)
                metric_states["utilization"] = CapabilityState.AVAILABLE
            except Exception:
                metric_states["utilization"] = CapabilityState.UNSUPPORTED

            temp_c: float | None = None
            try:
                sensor_gpu = getattr(self._nvml, "NVML_TEMPERATURE_GPU", 0)
                t_raw = self._nvml.nvmlDeviceGetTemperature(handle, sensor_gpu)
                temp_c = round(float(t_raw), 1)
                metric_states["temperature"] = CapabilityState.AVAILABLE
            except Exception:
                metric_states["temperature"] = CapabilityState.UNSUPPORTED

            gfx_clock: float | None = None
            try:
                clk_gfx = getattr(self._nvml, "NVML_CLOCK_GRAPHICS", 0)
                gfx_clock = round(float(self._nvml.nvmlDeviceGetClockInfo(handle, clk_gfx)), 1)
                metric_states["graphics_clock"] = CapabilityState.AVAILABLE
            except Exception:
                metric_states["graphics_clock"] = CapabilityState.UNSUPPORTED

            mem_clock: float | None = None
            try:
                clk_mem = getattr(self._nvml, "NVML_CLOCK_MEM", 2)
                mem_clock = round(float(self._nvml.nvmlDeviceGetClockInfo(handle, clk_mem)), 1)
                metric_states["memory_clock"] = CapabilityState.AVAILABLE
            except Exception:
                metric_states["memory_clock"] = CapabilityState.UNSUPPORTED

            power_w: float | None = None
            try:
                mw = float(self._nvml.nvmlDeviceGetPowerUsage(handle))
                power_w = round(mw / 1000.0, 2)
                metric_states["power"] = CapabilityState.AVAILABLE
            except Exception:
                metric_states["power"] = CapabilityState.UNSUPPORTED

            fan_pct: float | None = None
            try:
                fan_pct = round(float(self._nvml.nvmlDeviceGetFanSpeed(handle)), 1)
                metric_states["fan_speed"] = CapabilityState.AVAILABLE
            except Exception:
                metric_states["fan_speed"] = CapabilityState.UNSUPPORTED

            throttling_flag: bool | None = None
            throttle_reasons: list[str] = []
            try:
                raw_reasons = int(self._nvml.nvmlDeviceGetCurrentClocksThrottleReasons(handle))
                throttling_flag, throttle_reasons = _decode_nvml_throttle_reasons(self._nvml, raw_reasons)
                metric_states["throttling"] = CapabilityState.AVAILABLE
            except Exception:
                throttling_flag = None
                throttle_reasons = []
                metric_states["throttling"] = CapabilityState.UNSUPPORTED

            has_core = metric_states.get("vram") == CapabilityState.AVAILABLE
            has_unsupported = any(s != CapabilityState.AVAILABLE for s in metric_states.values())
            adapter_state = (
                CapabilityState.DEGRADED
                if (has_core and has_unsupported)
                else (CapabilityState.AVAILABLE if has_core else CapabilityState.ERROR)
            )
            reason = (
                "Operacional; sensores não suportados pelo hardware/driver marcados individualmente"
                if adapter_state == CapabilityState.DEGRADED
                else None
            )

            results.append(
                GPUAdapterMetrics(
                    adapter_id=dev.adapter_id,
                    name=dev.name,
                    vendor="NVIDIA",
                    adapter_type=GPUAdapterType.DEDICATED,
                    provider="pynvml",
                    state=adapter_state,
                    state_reason=reason,
                    vram_total_bytes=vram_total,
                    vram_used_bytes=vram_used,
                    vram_available_bytes=vram_free,
                    vram_total_mb=round(vram_total / (1024 * 1024), 2) if vram_total is not None else None,
                    vram_used_mb=round(vram_used / (1024 * 1024), 2) if vram_used is not None else None,
                    vram_available_mb=round(vram_free / (1024 * 1024), 2) if vram_free is not None else None,
                    vram_usage_percent=vram_pct,
                    gpu_utilization_percent=gpu_util,
                    temperature_celsius=temp_c,
                    graphics_clock_mhz=gfx_clock,
                    memory_clock_mhz=mem_clock,
                    power_watts=power_w,
                    fan_speed_percent=fan_pct,
                    throttling=throttling_flag,
                    throttle_reasons=throttle_reasons,
                    metric_states=metric_states,
                )
            )

        return results

    def detect_cuda_capabilities(self, has_nvidia_cim_gpu: bool) -> CUDACapabilitiesInfo:
        nvidia_detected = bool(self._devices) or has_nvidia_cim_gpu
        driver_available = self._driver_version is not None or has_nvidia_cim_gpu
        cuda_driver_compat = bool(self._cuda_driver_version)
        primary_cc = self._devices[0].compute_capability if self._devices else None

        cuda_path = os.environ.get("CUDA_PATH")
        nvcc_bin = shutil.which("nvcc")
        toolkit_installed = bool((cuda_path and os.path.isdir(cuda_path)) or nvcc_bin)
        toolkit_location = cuda_path if (cuda_path and os.path.isdir(cuda_path)) else nvcc_bin

        found_runtimes: list[str] = []
        for mod_name, label in (("onnxruntime", "ONNX Runtime"), ("torch", "PyTorch")):
            if importlib.util.find_spec(mod_name) is not None:
                found_runtimes.append(label)

        runtime_available = len(found_runtimes) > 0
        runtime_details = (
            f"Detectado(s): {', '.join(found_runtimes)}"
            if runtime_available
            else "Nenhum runtime de inferência instalado nesta fase (planejado para fases futuras)"
        )

        if not nvidia_detected:
            state = CapabilityState.UNAVAILABLE
        elif self._initialized and cuda_driver_compat:
            state = CapabilityState.DEGRADED if not runtime_available else CapabilityState.AVAILABLE
        else:
            state = CapabilityState.DEGRADED

        return CUDACapabilitiesInfo(
            state=state,
            nvidia_gpu_detected=nvidia_detected,
            nvidia_driver_available=driver_available,
            driver_version=self._driver_version,
            nvml_operational=self._initialized,
            cuda_driver_compatible=cuda_driver_compat,
            cuda_driver_version=self._cuda_driver_version,
            compute_capability=primary_cc,
            cuda_toolkit_installed=toolkit_installed,
            cuda_toolkit_path=toolkit_location,
            inference_runtime_available=runtime_available,
            inference_runtime_details=runtime_details,
            cuda_execution_validated=False,
            validation_note="Capacidade estrutural diagnosticada; execução real de kernels CUDA ainda não validada nesta fase.",
        )

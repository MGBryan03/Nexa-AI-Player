from types import SimpleNamespace
import psutil
from app.schemas.hardware import CapabilityState, GPUAdapterInfo, GPUAdapterType
from app.services.hardware.discovery_engine import HardwareDiscoveryEngine, reconcile_gpu_adapters
from app.services.hardware.provider_nvidia import NvidiaNVMLProvider
from app.services.hardware.registry import HardwareCapabilityRegistry
from app.services.hardware.telemetry_engine import HardwareTelemetryEngine


class _MockNVMLModule:
    NVML_TEMPERATURE_GPU = 0
    NVML_TEMPERATURE_THRESHOLD_SLOWDOWN = 1
    NVML_CLOCK_GRAPHICS = 0
    NVML_CLOCK_MEM = 2
    NVML_CLOCKS_THROTTLE_REASON_SW_POWER_CAP = 0x0000000000000004
    NVML_CLOCKS_THROTTLE_REASON_HW_THERMAL_SLOWDOWN = 0x0000000000000040

    def __init__(self, temp_c: int = 89, throttle_mask: int = 0, support_throttle: bool = True) -> None:
        self.temp_c = temp_c
        self.throttle_mask = throttle_mask
        self.support_throttle = support_throttle

    def nvmlInit(self) -> None:
        pass

    def nvmlShutdown(self) -> None:
        pass

    def nvmlSystemGetDriverVersion(self) -> bytes:
        return b"560.94"

    def nvmlSystemGetCudaDriverVersion(self) -> int:
        return 12060

    def nvmlDeviceGetCount(self) -> int:
        return 1

    def nvmlDeviceGetHandleByIndex(self, idx: int) -> str:
        return f"handle_{idx}"

    def nvmlDeviceGetName(self, handle: str) -> bytes:
        return b"NVIDIA GeForce GTX 1650"

    def nvmlDeviceGetUUID(self, handle: str) -> bytes:
        return b"GPU-12345678-1111-2222-3333-444455556666"

    def nvmlDeviceGetPciInfo(self, handle: str) -> SimpleNamespace:
        return SimpleNamespace(busId=b"00000000:01:00.0")

    def nvmlDeviceGetCudaComputeCapability(self, handle: str) -> tuple[int, int]:
        return (7, 5)

    def nvmlDeviceGetMemoryInfo(self, handle: str) -> SimpleNamespace:
        return SimpleNamespace(total=4 * 1024**3, used=1 * 1024**3, free=3 * 1024**3)

    def nvmlDeviceGetTemperatureThreshold(self, handle: str, enum_val: int) -> int:
        return 85

    def nvmlDeviceGetUtilizationRates(self, handle: str) -> SimpleNamespace:
        return SimpleNamespace(gpu=42, memory=25)

    def nvmlDeviceGetTemperature(self, handle: str, sensor: int) -> int:
        return self.temp_c

    def nvmlDeviceGetClockInfo(self, handle: str, clock_type: int) -> int:
        return 1650 if clock_type == 0 else 4001

    def nvmlDeviceGetPowerUsage(self, handle: str) -> int:
        return 48500

    def nvmlDeviceGetFanSpeed(self, handle: str) -> int:
        return 55

    def nvmlDeviceGetCurrentClocksThrottleReasons(self, handle: str) -> int:
        if not self.support_throttle:
            raise RuntimeError("Not Supported")
        return self.throttle_mask

def test_nvml_real_throttling_ignores_temperature_heuristic():
    # Temperatura 89C (> limite 85C), mas NVML reporta throttle_mask = 0 -> throttling deve ser False
    mock_no_throt = _MockNVMLModule(temp_c=89, throttle_mask=0, support_throttle=True)
    prov = NvidiaNVMLProvider(nvml_module=mock_no_throt)
    assert prov.initialize() is True
    metrics = prov.collect_metrics()
    assert len(metrics) == 1
    assert metrics[0].temperature_celsius == 89.0
    assert metrics[0].throttling is False
    assert metrics[0].throttle_reasons == []

    # Agora NVML reporta SW_POWER_CAP (0x4) + HW_THERMAL_SLOWDOWN (0x40)
    mock_throt = _MockNVMLModule(temp_c=72, throttle_mask=0x44, support_throttle=True)
    prov2 = NvidiaNVMLProvider(nvml_module=mock_throt)
    assert prov2.initialize() is True
    m2 = prov2.collect_metrics()[0]
    assert m2.throttling is True
    assert "sw_power_cap" in m2.throttle_reasons
    assert "hw_thermal_slowdown" in m2.throttle_reasons

    # Quando NVML não suporta consulta de throttling -> throttling deve ser None
    mock_unsup = _MockNVMLModule(temp_c=90, support_throttle=False)
    prov3 = NvidiaNVMLProvider(nvml_module=mock_unsup)
    assert prov3.initialize() is True
    m3 = prov3.collect_metrics()[0]
    assert m3.throttling is None
    assert m3.metric_states["throttling"] == CapabilityState.UNSUPPORTED


def test_thermal_separates_cpu_package_from_acpi_zone(monkeypatch):
    reg = HardwareCapabilityRegistry()
    prov = NvidiaNVMLProvider(nvml_module=_MockNVMLModule(temp_c=60, throttle_mask=0))
    disc = HardwareDiscoveryEngine(registry=reg, nvidia_provider=prov)
    telem = HardwareTelemetryEngine(registry=reg, nvidia_provider=prov, discovery_engine=disc)

    monkeypatch.setattr(
        "app.services.hardware.telemetry_engine.probe_windows_acpi_cpu_temp",
        lambda: (44.5, CapabilityState.AVAILABLE, "Zona ACPI ativa"),
    )
    sample = telem.collect_sample(psutil.Process(), force_thermal=True)

    # CPU Package deve continuar UNAVAILABLE e sem poluir cpu.temperature_celsius com ACPI
    assert sample.cpu.temperature_celsius is None
    assert sample.cpu.temperature_state == CapabilityState.UNAVAILABLE

    cpu_sensor = next(s for s in sample.thermal.sensors if s.sensor_id == "thermal_cpu_package")
    acpi_sensor = next(s for s in sample.thermal.sensors if s.sensor_id == "thermal_acpi_zone")
    assert cpu_sensor.component == "cpu"
    assert cpu_sensor.source_type == "cpu_package"
    assert cpu_sensor.state == CapabilityState.UNAVAILABLE
    assert cpu_sensor.temperature_celsius is None

    assert acpi_sensor.component == "system"
    assert acpi_sensor.source_type == "acpi_thermal_zone"
    assert acpi_sensor.state == CapabilityState.AVAILABLE
    assert acpi_sensor.temperature_celsius == 44.5


def test_atomic_registry_and_stale_fallback_on_discovery_error(monkeypatch):
    reg = HardwareCapabilityRegistry()
    prov = NvidiaNVMLProvider(nvml_module=_MockNVMLModule())
    disc = HardwareDiscoveryEngine(registry=reg, nvidia_provider=prov)

    info1 = disc.discover()
    assert info1.revision == 1
    assert info1.is_stale is False
    snap1 = reg.snapshot()
    assert snap1.revision == 1
    assert snap1.is_stale is False
    assert len(snap1.capabilities) >= 10

    # Simula falha crítica na segunda descoberta: deve preservar inventário anterior e marcar stale
    monkeypatch.setattr(
        "app.services.hardware.discovery_engine.probe_windows_cpu_static",
        lambda: (_ for _ in ()).throw(RuntimeError("CIM timeout")),
    )
    info2 = disc.discover()
    assert info2.is_stale is True
    assert info2.stale_reason is not None
    assert info2.revision == 1
    snap2 = reg.snapshot()
    assert snap2.is_stale is True
    assert len(snap2.capabilities) == len(snap1.capabilities)


def test_reconcile_multiple_gpus_without_duplication():
    nv = [
        GPUAdapterInfo(
            adapter_id="nv_gpu_0",
            name="NVIDIA GeForce GTX 1650",
            vendor="NVIDIA",
            adapter_type=GPUAdapterType.DEDICATED,
            dedicated_vram_bytes=4 * 1024**3,
            dedicated_vram_mb=4096.0,
            provider="pynvml",
            state=CapabilityState.AVAILABLE,
        )
    ]
    win = [
        GPUAdapterInfo(
            adapter_id="win_nv_0",
            name="NVIDIA GeForce GTX 1650",
            vendor="NVIDIA",
            adapter_type=GPUAdapterType.DEDICATED,
            driver_version="32.0.15.6094",
            dedicated_vram_bytes=4 * 1024**3,
            provider="windows_cim+reg",
            state=CapabilityState.AVAILABLE,
        ),
        GPUAdapterInfo(
            adapter_id="win_intel_0",
            name="Intel(R) UHD Graphics",
            vendor="Intel",
            adapter_type=GPUAdapterType.INTEGRATED,
            dedicated_vram_bytes=None,
            shared_system_memory_bytes=128 * 1024**2,
            provider="windows_cim",
            state=CapabilityState.DEGRADED,
        ),
    ]
    merged = reconcile_gpu_adapters(nv, win)
    assert len(merged) == 2
    assert merged[0].adapter_id == "nv_gpu_0"
    assert merged[0].driver_version == "32.0.15.6094"
    assert merged[1].adapter_id == "win_intel_0"
    assert merged[1].dedicated_vram_bytes is None

import sys
from pathlib import Path
from types import SimpleNamespace
from fastapi.testclient import TestClient

BACKEND_DIR = Path(__file__).resolve().parents[1]
if str(BACKEND_DIR) not in sys.path:
    sys.path.insert(0, str(BACKEND_DIR))

from app.core.security import get_session_token  # noqa: E402
from app.main import create_app  # noqa: E402
from app.schemas.hardware import (  # noqa: E402
    CapabilityState,  # noqa: E402
    GPUAdapterInfo,  # noqa: E402
    GPUAdapterType,  # noqa: E402
    HardwareProfileTier,  # noqa: E402
)  # noqa: E402
from app.services.hardware.discovery_engine import classify_hardware_profile  # noqa: E402
from app.services.hardware.provider_nvidia import NvidiaNVMLProvider  # noqa: E402

def test_hardware_endpoints_require_auth() -> None:
    app = create_app()
    with TestClient(app) as client:
        for path in (
            "/api/v1/hardware/info",
            "/api/v1/hardware/capabilities",
            "/api/v1/hardware/metrics",
            "/api/v1/hardware/gpus",
            "/api/v1/hardware/diagnostics",
        ):
            resp = client.get(path)
            assert resp.status_code == 401

        resp_post = client.post("/api/v1/hardware/refresh")
        assert resp_post.status_code == 401

def test_hardware_info_capabilities_metrics_gpus_diagnostics() -> None:
    app = create_app()
    with TestClient(app) as client:
        auth_headers = {"X-Nexa-Token": get_session_token()}

        r_info = client.get("/api/v1/hardware/info", headers=auth_headers)
        assert r_info.status_code == 200
        info = r_info.json()
        assert info["cpu"]["logical_cores"] >= 1
        assert info["ram_total_bytes"] > 0
        assert info["profile"]["advisory_only"] is True
        assert info["profile"]["tier"] in {t.value for t in HardwareProfileTier}
        assert isinstance(info["storage_volumes"], list)

        r_caps = client.get("/api/v1/hardware/capabilities", headers=auth_headers)
        assert r_caps.status_code == 200
        caps = r_caps.json()
        assert len(caps["capabilities"]) >= 8
        caps_by_id = {item["capability_id"]: item for item in caps["capabilities"]}
        assert "gpu.nvidia.nvml" in caps_by_id
        assert "runtime.adaptive_governor" in caps_by_id
        assert caps_by_id["runtime.adaptive_governor"]["state"] == CapabilityState.NOT_IMPLEMENTED.value

        r_metrics = client.get("/api/v1/hardware/metrics", headers=auth_headers)
        assert r_metrics.status_code == 200
        metrics = r_metrics.json()
        assert metrics["sample_sequence"] >= 1
        assert 0.0 <= metrics["cpu"]["usage_percent"] <= 100.0
        assert len(metrics["cpu"]["per_core_percent"]) >= 1
        assert metrics["ram"]["total_bytes"] > 0
        assert metrics["ram"]["nexa_processes"]["python_backend_rss_bytes"] > 0
        assert "thermal" in metrics
        assert "power" in metrics

        r_gpus = client.get("/api/v1/hardware/gpus", headers=auth_headers)
        assert r_gpus.status_code == 200
        gpus_payload = r_gpus.json()
        assert isinstance(gpus_payload["adapters"], list)
        assert isinstance(gpus_payload["metrics"], list)
        assert len(gpus_payload["adapters"]) == len(gpus_payload["metrics"])

        r_diag = client.get("/api/v1/hardware/diagnostics", headers=auth_headers)
        assert r_diag.status_code == 200
        diag = r_diag.json()
        assert diag["overall_state"] in {s.value for s in CapabilityState}
        assert "cuda" in diag
        assert diag["cuda"]["cuda_execution_validated"] is False

        r_ref = client.post("/api/v1/hardware/refresh", headers=auth_headers)
        assert r_ref.status_code == 200
        ref = r_ref.json()
        assert ref["discovery_duration_ms"] >= 0.0
        assert ref["profile_tier"] in {t.value for t in HardwareProfileTier}

def test_ws_telemetry_includes_phase5_hardware_payload() -> None:
    app = create_app()
    with TestClient(app) as client:
        auth_headers = {"X-Nexa-Token": get_session_token()}
        with client.websocket_connect("/api/v1/ws/telemetry", headers=auth_headers) as ws:
            msg = ws.receive_json()
            assert msg["type"] == "telemetry"
            assert "metrics" in msg
            assert "hardware" in msg
            assert "cpu" in msg["hardware"]
            assert "gpus" in msg["hardware"]
            assert "ram" in msg["hardware"]
            assert "thermal" in msg["hardware"]
            assert "power" in msg["hardware"]

def test_nvml_provider_graceful_degradation_on_init_failure() -> None:
    class BrokenNVML:
        @staticmethod
        def nvmlInit() -> None:
            raise RuntimeError("Driver NVIDIA não carregado")

    provider = NvidiaNVMLProvider(nvml_module=BrokenNVML())
    assert provider.initialize() is False
    assert provider.initialized is False
    assert provider.init_error is not None
    assert provider.build_adapter_infos() == []
    assert provider.collect_metrics() == []
    cuda = provider.detect_cuda_capabilities(has_nvidia_cim_gpu=False)
    assert cuda.state == CapabilityState.UNAVAILABLE
    provider.shutdown()

def test_nvml_provider_partial_sensor_support() -> None:
    class PartialNotebookNVML:
        NVML_TEMPERATURE_GPU = 0
        NVML_CLOCK_GRAPHICS = 0
        NVML_CLOCK_MEM = 2
        NVML_TEMPERATURE_THRESHOLD_SLOWDOWN = 1

        @staticmethod
        def nvmlInit() -> None:
            return None

        @staticmethod
        def nvmlShutdown() -> None:
            return None

        @staticmethod
        def nvmlSystemGetDriverVersion() -> bytes:
            return b"551.86"

        @staticmethod
        def nvmlSystemGetCudaDriverVersion() -> int:
            return 12040

        @staticmethod
        def nvmlDeviceGetCount() -> int:
            return 1

        @staticmethod
        def nvmlDeviceGetHandleByIndex(idx: int) -> object:
            return object()

        @staticmethod
        def nvmlDeviceGetName(handle: object) -> bytes:
            return b"NVIDIA GeForce GTX 1650"

        @staticmethod
        def nvmlDeviceGetUUID(handle: object) -> bytes:
            return b"GPU-TEST-1650"

        @staticmethod
        def nvmlDeviceGetPciInfo(handle: object) -> object:
            return SimpleNamespace(busId=b"00000000:01:00.0")

        @staticmethod
        def nvmlDeviceGetCudaComputeCapability(handle: object) -> tuple[int, int]:
            return (7, 5)

        @staticmethod
        def nvmlDeviceGetMemoryInfo(handle: object) -> object:
            return SimpleNamespace(total=4 * 1024**3, used=1 * 1024**3, free=3 * 1024**3)

        @staticmethod
        def nvmlDeviceGetTemperatureThreshold(handle: object, kind: int) -> int:
            return 94

        @staticmethod
        def nvmlDeviceGetUtilizationRates(handle: object) -> object:
            return SimpleNamespace(gpu=22)

        @staticmethod
        def nvmlDeviceGetTemperature(handle: object, sensor: int) -> int:
            return 48

        @staticmethod
        def nvmlDeviceGetClockInfo(handle: object, clock_type: int) -> int:
            return 1395 if clock_type == 0 else 4001

        @staticmethod
        def nvmlDeviceGetPowerUsage(handle: object) -> int:
            raise RuntimeError("Not Supported on Mobile")

        @staticmethod
        def nvmlDeviceGetFanSpeed(handle: object) -> int:
            raise RuntimeError("Not Supported on Mobile")

    provider = NvidiaNVMLProvider(nvml_module=PartialNotebookNVML())
    assert provider.initialize() is True
    metrics = provider.collect_metrics()
    assert len(metrics) == 1
    m = metrics[0]
    assert m.state == CapabilityState.DEGRADED
    assert m.vram_total_mb == 4096.0
    assert m.temperature_celsius == 48.0
    assert m.metric_states["vram"] == CapabilityState.AVAILABLE
    assert m.metric_states["power"] == CapabilityState.UNSUPPORTED
    assert m.metric_states["fan_speed"] == CapabilityState.UNSUPPORTED
    provider.shutdown()

def test_hardware_profile_tier_classification() -> None:
    gtx1650 = GPUAdapterInfo(
        adapter_id="nv_1650",
        name="NVIDIA GeForce GTX 1650",
        vendor="NVIDIA",
        adapter_type=GPUAdapterType.DEDICATED,
        dedicated_vram_bytes=4 * 1024**3,
        dedicated_vram_mb=4096.0,
        provider="pynvml",
        state=CapabilityState.AVAILABLE,
        inference_candidate=True,
    )
    low_prof = classify_hardware_profile(8 * 1024**3, [gtx1650])
    assert low_prof.tier == HardwareProfileTier.LOW
    assert low_prof.advisory_only is True

    minimal_prof = classify_hardware_profile(4 * 1024**3, [])
    assert minimal_prof.tier == HardwareProfileTier.MINIMAL



def test_storage_volumes_enumeration_scenarios(monkeypatch) -> None:
    import app.services.hardware.discovery_engine as de
    from app.services.hardware.discovery_engine import HardwareDiscoveryEngine
    from app.services.hardware.registry import HardwareCapabilityRegistry

    # Cenario 1: Armazenamento disponivel -> inventario preenchido corretamente
    monkeypatch.setattr(
        de.psutil,
        "disk_partitions",
        lambda all=False: [
            SimpleNamespace(device="C:\\", mountpoint="C:\\", fstype="NTFS", opts="rw,fixed"),
        ],
    )
    monkeypatch.setattr(
        de.psutil,
        "disk_usage",
        lambda mount: SimpleNamespace(total=512 * 1024**3, used=200 * 1024**3, free=312 * 1024**3, percent=39.1),
    )
    reg_ok = HardwareCapabilityRegistry()
    eng_ok = HardwareDiscoveryEngine(reg_ok, NvidiaNVMLProvider())
    info_ok = eng_ok.discover()
    assert len(info_ok.storage_volumes) == 1
    assert info_ok.storage_volumes[0].mountpoint == "C:\\"
    assert info_ok.storage_volumes[0].total_bytes == 512 * 1024**3
    caps_ok = {c.capability_id: c for c in reg_ok.snapshot().capabilities}
    assert caps_ok["storage.volumes"].state == CapabilityState.AVAILABLE

    # Cenario 2: Nenhum volume enumerado -> lista vazia aceita
    monkeypatch.setattr(de.psutil, "disk_partitions", lambda all=False: [])
    reg_empty = HardwareCapabilityRegistry()
    eng_empty = HardwareDiscoveryEngine(reg_empty, NvidiaNVMLProvider())
    info_empty = eng_empty.discover()
    assert info_empty.storage_volumes == []
    caps_empty = {c.capability_id: c for c in reg_empty.snapshot().capabilities}
    assert caps_empty["storage.volumes"].state == CapabilityState.UNAVAILABLE
    assert "0 volume" in (caps_empty["storage.volumes"].reason or "")

    # Cenario 3: Falha do provedor -> diagnostico de indisponibilidade sem crash
    def _broken_partitions(all=False):
        raise OSError("Falha simulada no provedor de volumes")

    monkeypatch.setattr(de.psutil, "disk_partitions", _broken_partitions)
    reg_err = HardwareCapabilityRegistry()
    eng_err = HardwareDiscoveryEngine(reg_err, NvidiaNVMLProvider())
    info_err = eng_err.discover()
    assert info_err.storage_volumes == []
    caps_err = {c.capability_id: c for c in reg_err.snapshot().capabilities}
    assert caps_err["storage.volumes"].state == CapabilityState.UNAVAILABLE
    assert caps_err["storage.volumes"].reason is not None

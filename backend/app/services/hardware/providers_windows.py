import json
import os
import platform
import re
import subprocess
try:
    import winreg
except ImportError:
    winreg = None
from dataclasses import dataclass
import psutil
from app.schemas.hardware import (
    CapabilityState,
    GPUAdapterInfo,
    GPUAdapterType,
    NexaProcessMemoryBreakdown,
    PowerBatteryMetrics,
)


@dataclass(slots=True)
class WindowsCPUStaticData:
    vendor: str
    model: str
    architecture: str
    max_freq_mhz: float | None


def _run_powershell_json(command: str, timeout: float = 3.5) -> object | None:
    if os.name != "nt":
        return None
    try:
        completed = subprocess.run(
            ["powershell", "-NoProfile", "-NonInteractive", "-Command", command],
            capture_output=True,
            text=True,
            timeout=timeout,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
        if completed.returncode != 0:
            return None
        raw = completed.stdout.strip()
        if not raw:
            return None
        return json.loads(raw)
    except Exception:
        return None


def probe_windows_cpu_static() -> WindowsCPUStaticData:
    arch = platform.machine() or "AMD64"
    vendor = "Unknown"
    model = platform.processor() or "Unknown CPU"
    max_freq_mhz: float | None = None

    if os.name == "nt" and winreg is not None:
        try:
            with winreg.OpenKey(
                winreg.HKEY_LOCAL_MACHINE,
                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            ) as key:
                reg_name, _ = winreg.QueryValueEx(key, "ProcessorNameString")
                if isinstance(reg_name, str) and reg_name.strip():
                    model = reg_name.strip()
                reg_vendor, _ = winreg.QueryValueEx(key, "VendorIdentifier")
                if isinstance(reg_vendor, str) and reg_vendor.strip():
                    vendor = reg_vendor.strip()
                reg_mhz, _ = winreg.QueryValueEx(key, "~MHz")
                if isinstance(reg_mhz, int) and reg_mhz > 0:
                    max_freq_mhz = float(reg_mhz)
        except Exception:
            pass

    lower_model = model.lower()
    if "intel" in lower_model or "genuineintel" in vendor.lower():
        vendor = "Intel"
    elif "amd" in lower_model or "authenticamd" in vendor.lower():
        vendor = "AMD"

    try:
        freq = psutil.cpu_freq()
        if freq and freq.max and freq.max > 0:
            max_freq_mhz = round(float(freq.max), 1)
    except Exception:
        pass

    return WindowsCPUStaticData(
        vendor=vendor,
        model=model,
        architecture=arch,
        max_freq_mhz=max_freq_mhz,
    )

def _read_registry_gpu_vram_map() -> dict[str, int]:
    """Lê HardwareInformation.qwMemorySize (64-bit) na chave de classe de vídeo do Windows."""
    vram_map: dict[str, int] = {}
    if os.name != "nt" or winreg is None:
        return vram_map
    class_path = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, class_path) as base_key:
            idx = 0
            while True:
                try:
                    sub_name = winreg.EnumKey(base_key, idx)
                except OSError:
                    break
                idx += 1
                if not sub_name.isdigit():
                    continue
                try:
                    with winreg.OpenKey(base_key, sub_name) as sub_key:
                        raw_qw, _ = winreg.QueryValueEx(sub_key, "HardwareInformation.qwMemorySize")
                        if isinstance(raw_qw, bytes):
                            qw_bytes = int.from_bytes(raw_qw, byteorder="little", signed=False)
                        elif isinstance(raw_qw, int):
                            qw_bytes = int(raw_qw)
                        else:
                            continue
                        if qw_bytes <= 0:
                            continue
                        try:
                            match_id, _ = winreg.QueryValueEx(sub_key, "MatchingDeviceId")
                            if isinstance(match_id, str) and match_id.strip():
                                vram_map[match_id.strip().lower()] = qw_bytes
                        except Exception:
                            pass
                        try:
                            desc, _ = winreg.QueryValueEx(sub_key, "DriverDesc")
                            if isinstance(desc, str) and desc.strip():
                                vram_map[f"name:{desc.strip().lower()}"] = qw_bytes
                        except Exception:
                            pass
                except Exception:
                    continue
    except Exception:
        pass
    return vram_map


def _lookup_registry_vram(vram_map: dict[str, int], name: str, pnp_id: str | None) -> int | None:
    if not vram_map:
        return None
    by_name = vram_map.get(f"name:{name.strip().lower()}")
    if by_name and by_name > 0:
        return by_name
    if pnp_id:
        pnp_lower = pnp_id.lower()
        for key, val in vram_map.items():
            if not key.startswith("name:") and key in pnp_lower and val > 0:
                return val
    return None


def _classify_gpu_vendor(name: str, pnp_id: str | None) -> str:
    combined = f"{name} {pnp_id or ''}".lower()
    if "nvidia" in combined or "ven_10de" in combined:
        return "NVIDIA"
    if "intel" in combined or "ven_8086" in combined:
        return "Intel"
    if "amd" in combined or "radeon" in combined or "ven_1002" in combined:
        return "AMD"
    if "microsoft" in combined or "basic render" in combined:
        return "Microsoft"
    return "Unknown"


def _classify_gpu_type(name: str, vendor: str, dedicated_bytes: int | None) -> GPUAdapterType:
    lower = name.lower()
    if "microsoft basic" in lower or "virtual" in lower or "hyper-v" in lower:
        return GPUAdapterType.VIRTUAL
    if vendor == "Intel" and ("uhd" in lower or "iris" in lower or "hd graphics" in lower or "arc" not in lower):
        return GPUAdapterType.INTEGRATED
    if vendor == "NVIDIA":
        return GPUAdapterType.DEDICATED
    if vendor == "AMD" and ("radeon(tm) graphics" in lower or "vega" in lower) and (dedicated_bytes or 0) <= 512 * 1024 * 1024:
        return GPUAdapterType.INTEGRATED
    if (dedicated_bytes or 0) >= 1024 * 1024 * 1024:
        return GPUAdapterType.DEDICATED
    return GPUAdapterType.UNKNOWN


def _build_windows_gpu_adapter(
    idx: int,
    item: dict,
    reg_vram_map: dict[str, int],
) -> GPUAdapterInfo | None:
    name = str(item.get("Name") or f"Display Adapter {idx}").strip()
    pnp_id = str(item.get("PNPDeviceID") or "").strip() or None
    driver_version = str(item.get("DriverVersion") or "").strip() or None
    raw_ram = item.get("AdapterRAM")
    cim_adapter_ram = int(raw_ram) if isinstance(raw_ram, (int, float)) and raw_ram > 0 else None

    reg_qw_vram = _lookup_registry_vram(reg_vram_map, name, pnp_id)
    vendor = _classify_gpu_vendor(name, pnp_id)
    effective_probe_bytes = reg_qw_vram if reg_qw_vram is not None else cim_adapter_ram
    adapter_type = _classify_gpu_type(name, vendor, effective_probe_bytes)
    if adapter_type == GPUAdapterType.VIRTUAL:
        return None

    stable_key = re.sub(r"[^a-zA-Z0-9_-]+", "_", (pnp_id or f"{vendor}_{name}_{idx}").lower()).strip("_")
    adapter_id = f"win_{stable_key[:48]}"

    if adapter_type == GPUAdapterType.INTEGRATED:
        dedicated_bytes = None
        shared_bytes = reg_qw_vram or cim_adapter_ram
        vram_source = "windows_registry_shared" if reg_qw_vram else ("windows_cim_auxiliary" if cim_adapter_ram else None)
        state = CapabilityState.DEGRADED
        state_reason = "GPU integrada detectada; memória compartilhada com o sistema (sem VRAM dedicada)"
    elif reg_qw_vram is not None:
        dedicated_bytes = reg_qw_vram
        shared_bytes = None
        vram_source = "windows_registry_qwMemorySize"
        state = CapabilityState.AVAILABLE
        state_reason = "Adaptador gráfico detectado com VRAM dedicada via Registro Windows (64-bit)"
    else:
        # AdapterRAM do CIM é uint32 e não garante VRAM dedicada real
        dedicated_bytes = None
        shared_bytes = cim_adapter_ram
        vram_source = "windows_cim_adapter_ram_auxiliary" if cim_adapter_ram else None
        state = CapabilityState.DEGRADED
        state_reason = "VRAM dedicada não confirmada (apenas AdapterRAM auxiliar do CIM disponível)"

    return GPUAdapterInfo(
        adapter_id=adapter_id,
        name=name,
        vendor=vendor,
        adapter_type=adapter_type,
        device_id=pnp_id,
        driver_version=driver_version,
        dedicated_vram_bytes=dedicated_bytes,
        dedicated_vram_mb=round(dedicated_bytes / (1024 * 1024), 2) if dedicated_bytes is not None else None,
        shared_system_memory_bytes=shared_bytes,
        shared_system_memory_mb=round(shared_bytes / (1024 * 1024), 2) if shared_bytes is not None else None,
        vram_source=vram_source,
        provider="windows_cim+reg" if reg_qw_vram is not None else "windows_cim",
        state=state,
        state_reason=state_reason,
        inference_candidate=(adapter_type == GPUAdapterType.DEDICATED and vendor == "NVIDIA"),
    )

def probe_windows_display_adapters() -> list[GPUAdapterInfo]:
    if os.name != "nt":
        return []

    ps_script = (
        "Get-CimInstance Win32_VideoController | "
        "Select-Object Name,PNPDeviceID,DriverVersion,AdapterRAM,Status | "
        "ConvertTo-Json -Compress"
    )
    payload = _run_powershell_json(ps_script, timeout=4.0)
    if payload is None:
        return []

    reg_vram_map = _read_registry_gpu_vram_map()
    items = payload if isinstance(payload, list) else [payload]
    adapters: list[GPUAdapterInfo] = []

    for idx, item in enumerate(items):
        if not isinstance(item, dict):
            continue
        built = _build_windows_gpu_adapter(idx, item, reg_vram_map)
        if built is not None:
            adapters.append(built)

    return adapters


def probe_power_and_battery() -> PowerBatteryMetrics:
    power_plan: str | None = None
    if os.name == "nt" and winreg is not None:
        try:
            with winreg.OpenKey(
                winreg.HKEY_LOCAL_MACHINE,
                r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes",
            ) as schemes_key:
                active_guid, _ = winreg.QueryValueEx(schemes_key, "ActivePowerScheme")
                if isinstance(active_guid, str) and active_guid.strip():
                    guid = active_guid.strip()
                    known_plans = {
                        "381b4222-f694-41f0-9685-ff5bb260df2e": "Equilibrado",
                        "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c": "Alto desempenho",
                        "a1841308-3541-4fab-bc81-f71556f20b4a": "Economia de energia",
                        "e9a42b02-d5df-448d-aa00-03f14749eb61": "Desempenho m?ximo",
                    }
                    power_plan = known_plans.get(guid.lower(), guid)
        except Exception:
            pass

    try:
        batt = psutil.sensors_battery()
    except Exception as exc:
        return PowerBatteryMetrics(
            state=CapabilityState.ERROR,
            power_plan=power_plan,
            provider="psutil.sensors_battery",
            reason=f"Falha ao consultar bateria: {type(exc).__name__}",
        )

    if batt is None:
        return PowerBatteryMetrics(
            state=CapabilityState.UNAVAILABLE,
            on_ac_power=True,
            battery_present=False,
            power_plan=power_plan,
            provider="psutil.sensors_battery",
            reason="Nenhuma bateria detectada (desktop ou sensor ausente).",
        )

    secs_left = batt.secsleft
    est_minutes: int | None = None
    if isinstance(secs_left, (int, float)) and 0 < secs_left < 86400 * 7:
        est_minutes = int(round(secs_left / 60.0))

    return PowerBatteryMetrics(
        state=CapabilityState.AVAILABLE,
        on_ac_power=bool(batt.power_plugged) if batt.power_plugged is not None else None,
        battery_present=True,
        battery_percent=round(float(batt.percent), 1) if batt.percent is not None else None,
        estimated_minutes_remaining=est_minutes,
        power_plan=power_plan,
        provider="psutil.sensors_battery",
        reason=None,
    )


def probe_windows_acpi_cpu_temp() -> tuple[float | None, CapabilityState, str | None]:
    if os.name != "nt":
        return None, CapabilityState.UNSUPPORTED, "Provedor ACPI exclusivo do Windows."

    ps_cmd = (
        "Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction Stop | "
        "Select-Object -First 1 CurrentTemperature | ConvertTo-Json -Compress"
    )
    data = _run_powershell_json(ps_cmd, timeout=1.5)
    if isinstance(data, dict) and isinstance(data.get("CurrentTemperature"), (int, float)):
        raw_tenths_kelvin = float(data["CurrentTemperature"])
        celsius = round((raw_tenths_kelvin / 10.0) - 273.15, 1)
        if 0.0 < celsius < 130.0:
            return celsius, CapabilityState.AVAILABLE, "Leitura da zona térmica ACPI do sistema (não equivale a CPU Package)."

    return (
        None,
        CapabilityState.UNAVAILABLE,
        "Zona térmica ACPI indisponível sem privilégios administrativos ou driver OEM no Windows.",
    )


def collect_nexa_process_memory(python_proc: psutil.Process) -> NexaProcessMemoryBreakdown:
    py_rss = 0
    try:
        py_rss = int(python_proc.memory_info().rss)
    except Exception:
        py_rss = 0

    rust_rss: int | None = None
    webview_count = 0
    webview_rss = 0
    host_pid: int | None = None

    try:
        parent = python_proc.parent()
        if parent is not None and parent.is_running():
            parent_name = (parent.name() or "").lower()
            is_shell = any(s in parent_name for s in ("python", "powershell", "pwsh", "cmd", "wt.exe", "explorer"))
            if "nexa" in parent_name or not is_shell:
                host_pid = parent.pid
                rust_rss = int(parent.memory_info().rss)
                for child in parent.children(recursive=True):
                    if child.pid == python_proc.pid:
                        continue
                    cname = (child.name() or "").lower()
                    if "webview2" in cname or "msedgewebview2" in cname:
                        webview_count += 1
                        try:
                            webview_rss += int(child.memory_info().rss)
                        except Exception:
                            pass
    except Exception:
        pass

    aggregate = py_rss + (rust_rss or 0) + webview_rss
    note = (
        f"Contabilizados exclusivamente PID Python ({python_proc.pid})"
        + (f", host nativo Rust (PID {host_pid})" if host_pid else " (modo standalone sem host Tauri pai)")
        + (f" e {webview_count} processo(s) WebView2 filhos." if webview_count > 0 else ".")
    )

    return NexaProcessMemoryBreakdown(
        python_backend_rss_bytes=py_rss,
        python_backend_rss_mb=round(py_rss / (1024 * 1024), 2),
        rust_host_rss_bytes=rust_rss,
        rust_host_rss_mb=round(rust_rss / (1024 * 1024), 2) if rust_rss is not None else None,
        webview_processes_count=webview_count,
        webview_rss_bytes=webview_rss if webview_count > 0 else None,
        webview_rss_mb=round(webview_rss / (1024 * 1024), 2) if webview_count > 0 else None,
        nexa_aggregate_rss_bytes=aggregate,
        nexa_aggregate_rss_mb=round(aggregate / (1024 * 1024), 2),
        attribution_note=note,
    )


def probe_windows_cim_bundle() -> tuple[list[GPUAdapterInfo], dict[str, str], float | None, CapabilityState, str | None]:
    """Executa consulta consolidada Windows CIM + Registro para GPUs, discos e zona térmica ACPI."""
    if os.name != "nt":
        return [], {}, None, CapabilityState.UNSUPPORTED, "Provedor exclusivo do Windows."

    ps_script = """
$gpus = @(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | Select-Object Name,PNPDeviceID,DriverVersion,AdapterRAM)
$disks = @(Get-Partition -ErrorAction SilentlyContinue | Where-Object DriveLetter | ForEach-Object {
    $d = Get-PhysicalDisk -ErrorAction SilentlyContinue | Where-Object DeviceId -eq $_.DiskNumber
    [PSCustomObject]@{ Drive = ($_.DriveLetter + ':'); MediaType = $d.MediaType; BusType = $d.BusType }
})
$temp = $null
try {
    $tz = Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction Stop | Select-Object -First 1
    if ($tz) { $temp = $tz.CurrentTemperature }
} catch {}
[PSCustomObject]@{ gpus = $gpus; disks = $disks; acpi_temp = $temp } | ConvertTo-Json -Depth 4 -Compress
"""
    payload = _run_powershell_json(ps_script, timeout=4.0)
    if not isinstance(payload, dict):
        return [], {}, None, CapabilityState.UNAVAILABLE, "Zona térmica ACPI indisponível sem privilégios administrativos."

    reg_vram_map = _read_registry_gpu_vram_map()
    adapters: list[GPUAdapterInfo] = []
    raw_gpus = payload.get("gpus") or []
    if isinstance(raw_gpus, dict):
        raw_gpus = [raw_gpus]
    for idx, item in enumerate(raw_gpus):
        if not isinstance(item, dict):
            continue
        built = _build_windows_gpu_adapter(idx, item, reg_vram_map)
        if built is not None:
            adapters.append(built)

    media_by_drive: dict[str, str] = {}
    raw_disks = payload.get("disks") or []
    if isinstance(raw_disks, dict):
        raw_disks = [raw_disks]
    for entry in raw_disks:
        if not isinstance(entry, dict):
            continue
        drv = str(entry.get("Drive") or "").lower()
        media = str(entry.get("MediaType") or "").strip()
        bus = str(entry.get("BusType") or "").strip()
        if drv:
            label = f"{media} ({bus})".strip(" ()") if (media or bus) else None
            if label and label.lower() != "unspecified":
                media_by_drive[drv] = label

    acpi_temp: float | None = None
    acpi_state = CapabilityState.UNAVAILABLE
    acpi_reason: str | None = "Zona térmica ACPI indisponível sem privilégios administrativos ou driver OEM no Windows."
    raw_temp = payload.get("acpi_temp")
    if isinstance(raw_temp, (int, float)):
        celsius = round((float(raw_temp) / 10.0) - 273.15, 1)
        if 0.0 < celsius < 130.0:
            acpi_temp = celsius
            acpi_state = CapabilityState.AVAILABLE
            acpi_reason = "Leitura da zona térmica ACPI do sistema (não equivale a CPU Package)."

    return adapters, media_by_drive, acpi_temp, acpi_state, acpi_reason

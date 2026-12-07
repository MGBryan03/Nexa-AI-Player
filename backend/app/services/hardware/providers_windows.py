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
from pathlib import Path
import psutil
from app.schemas.hardware import (
    CapabilityState,
    GPUAdapterInfo,
    GPUAdapterType,
    NexaProcessMemoryBreakdown,
    PowerBatteryMetrics,
    StorageVolumeInfo,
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

    items = payload if isinstance(payload, list) else [payload]
    adapters: list[GPUAdapterInfo] = []

    for idx, item in enumerate(items):
        if not isinstance(item, dict):
            continue
        name = str(item.get("Name") or f"Display Adapter {idx}").strip()
        pnp_id = str(item.get("PNPDeviceID") or "").strip() or None
        driver_version = str(item.get("DriverVersion") or "").strip() or None
        raw_ram = item.get("AdapterRAM")
        adapter_ram = int(raw_ram) if isinstance(raw_ram, (int, float)) and raw_ram > 0 else None

        vendor = _classify_gpu_vendor(name, pnp_id)
        adapter_type = _classify_gpu_type(name, vendor, adapter_ram)
        if adapter_type == GPUAdapterType.VIRTUAL:
            continue

        stable_key = re.sub(r"[^a-zA-Z0-9_-]+", "_", (pnp_id or f"{vendor}_{name}_{idx}").lower()).strip("_")
        adapter_id = f"win_{stable_key[:48]}"

        if adapter_type == GPUAdapterType.INTEGRATED:
            dedicated_bytes = None
            shared_bytes = adapter_ram
            state_reason = "GPU integrada detectada via Windows CIM (memória compartilhada com o sistema)"
        else:
            dedicated_bytes = adapter_ram
            shared_bytes = None
            state_reason = "Adaptador gráfico detectado via Windows CIM"

        adapters.append(
            GPUAdapterInfo(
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
                provider="windows_cim",
                state=CapabilityState.DEGRADED if adapter_type == GPUAdapterType.INTEGRATED else CapabilityState.AVAILABLE,
                state_reason=state_reason,
                inference_candidate=(adapter_type == GPUAdapterType.DEDICATED and vendor == "NVIDIA"),
            )
        )

    return adapters


def probe_storage_volumes(project_root: Path) -> list[StorageVolumeInfo]:
    volumes: list[StorageVolumeInfo] = []
    project_drive = os.path.splitdrive(str(project_root.resolve()))[0].lower()

    media_by_drive: dict[str, str] = {}
    if os.name == "nt" and winreg is not None:
        ps_cmd = (
            "Get-Partition | Where-Object DriveLetter | ForEach-Object { "
            "$disk = Get-PhysicalDisk -ErrorAction SilentlyContinue | Where-Object DeviceId -eq $_.DiskNumber; "
            "[PSCustomObject]@{ Drive = ($_.DriveLetter + ':'); MediaType = $disk.MediaType; BusType = $disk.BusType } "
            "} | ConvertTo-Json -Compress"
        )
        disk_data = _run_powershell_json(ps_cmd, timeout=3.5)
        if disk_data is not None:
            entries = disk_data if isinstance(disk_data, list) else [disk_data]
            for entry in entries:
                if not isinstance(entry, dict):
                    continue
                drv = str(entry.get("Drive") or "").lower()
                media = str(entry.get("MediaType") or "").strip()
                bus = str(entry.get("BusType") or "").strip()
                if drv:
                    label = f"{media} ({bus})".strip(" ()") if (media or bus) else None
                    if label and label.lower() != "unspecified":
                        media_by_drive[drv] = label

    seen_mounts: set[str] = set()
    for part in psutil.disk_partitions(all=False):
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


def probe_power_and_battery() -> PowerBatteryMetrics:
    power_plan: str | None = None
    if os.name == "nt" and winreg is not None:
        try:
            completed = subprocess.run(
                ["powercfg", "/getactivescheme"],
                capture_output=True,
                text=True,
                timeout=1.5,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            if completed.returncode == 0 and completed.stdout:
                match = re.search(r"\(([^)]+)\)", completed.stdout)
                if match:
                    power_plan = match.group(1).strip()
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
            return celsius, CapabilityState.AVAILABLE, None

    return (
        None,
        CapabilityState.UNAVAILABLE,
        "Sensor térmico de CPU indisponível sem privilégios administrativos ou driver OEM no Windows.",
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
    """Executa uma única consulta PowerShell/CIM consolidada (GPUs, tipo de disco e ACPI) para manter o boot rápido."""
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
        return [], {}, None, CapabilityState.UNAVAILABLE, "Sensor térmico de CPU indisponível sem privilégios administrativos."

    # 1. GPUs
    adapters: list[GPUAdapterInfo] = []
    raw_gpus = payload.get("gpus") or []
    if isinstance(raw_gpus, dict):
        raw_gpus = [raw_gpus]
    for idx, item in enumerate(raw_gpus):
        if not isinstance(item, dict):
            continue
        name = str(item.get("Name") or f"Display Adapter {idx}").strip()
        pnp_id = str(item.get("PNPDeviceID") or "").strip() or None
        driver_version = str(item.get("DriverVersion") or "").strip() or None
        raw_ram = item.get("AdapterRAM")
        adapter_ram = int(raw_ram) if isinstance(raw_ram, (int, float)) and raw_ram > 0 else None
        vendor = _classify_gpu_vendor(name, pnp_id)
        adapter_type = _classify_gpu_type(name, vendor, adapter_ram)
        if adapter_type == GPUAdapterType.VIRTUAL:
            continue
        stable_key = re.sub(r"[^a-zA-Z0-9_-]+", "_", (pnp_id or f"{vendor}_{name}_{idx}").lower()).strip("_")
        adapter_id = f"win_{stable_key[:48]}"
        if adapter_type == GPUAdapterType.INTEGRATED:
            dedicated_bytes = None
            shared_bytes = adapter_ram
            state_reason = "GPU integrada detectada via Windows CIM (memória compartilhada com o sistema)"
        else:
            dedicated_bytes = adapter_ram
            shared_bytes = None
            state_reason = "Adaptador gráfico detectado via Windows CIM"
        adapters.append(
            GPUAdapterInfo(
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
                provider="windows_cim",
                state=CapabilityState.DEGRADED if adapter_type == GPUAdapterType.INTEGRATED else CapabilityState.AVAILABLE,
                state_reason=state_reason,
                inference_candidate=(adapter_type == GPUAdapterType.DEDICATED and vendor == "NVIDIA"),
            )
        )

    # 2. Discos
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

    # 3. Temperatura ACPI
    raw_temp = payload.get("acpi_temp")
    if isinstance(raw_temp, (int, float)):
        celsius = round((float(raw_temp) / 10.0) - 273.15, 1)
        if 0.0 < celsius < 130.0:
            return adapters, media_by_drive, celsius, CapabilityState.AVAILABLE, None

    return (
        adapters,
        media_by_drive,
        None,
        CapabilityState.UNAVAILABLE,
        "Sensor térmico de CPU indisponível sem privilégios administrativos ou driver OEM no Windows.",
    )

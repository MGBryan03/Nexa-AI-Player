#![cfg(all(test, target_os = "windows"))]

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

use super::capture_manager::CaptureManager;
use super::capture_types::{profile_limits, CaptureConfig, CaptureProfile, CaptureState, ResourceBudget};
use crate::vision::vision_manager::VisionManager;
use crate::vision::vision_types::VisionState;
use crate::windows::window_manager::WindowManager;

#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn K32GetProcessMemoryInfo(process: HANDLE, ppsmemcounters: *mut ProcessMemoryCounters, cb: u32) -> i32;
}

fn process_working_set_mb() -> f64 {
    let mut c = ProcessMemoryCounters { cb: std::mem::size_of::<ProcessMemoryCounters>() as u32, ..Default::default() };
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 {
        c.working_set_size as f64 / (1024.0 * 1024.0)
    } else { 0.0 }
}

fn process_cpu_seconds() -> f64 {
    let (mut cr, mut ex, mut k, mut u) = (Default::default(), Default::default(), Default::default(), Default::default());
    if unsafe { GetProcessTimes(GetCurrentProcess(), &mut cr, &mut ex, &mut k, &mut u) }.is_ok() {
        let ks = ((k.dwHighDateTime as u64) << 32) | (k.dwLowDateTime as u64);
        let us = ((u.dwHighDateTime as u64) << 32) | (u.dwLowDateTime as u64);
        (ks + us) as f64 * 100e-9
    } else { 0.0 }
}

#[test]
#[ignore]
fn benchmark_real_wgc_scenarios() {
    let ps_script = "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $f=New-Object Windows.Forms.Form; $f.Text='Nexa Benchmark Target Window'; $f.ClientSize=New-Object Drawing.Size(1280,720); $f.StartPosition='Manual'; $f.Location=New-Object Drawing.Point(80,80); $f.BackColor=[Drawing.Color]::FromArgb(30,30,46); $script:t=0; $f.Add_Paint({param($s,$e); $b=New-Object Drawing.SolidBrush([Drawing.Color]::FromArgb(56,189,248)); $e.Graphics.FillRectangle($b,(($script:t*19)%1100),(($script:t*13)%540),160,160); $b.Dispose()}); $tm=New-Object Windows.Forms.Timer; $tm.Interval=16; $tm.Add_Tick({$script:t++; $f.Invalidate()}); $tm.Start(); [Windows.Forms.Application]::Run($f)";
    let mut child = Command::new("powershell").args(["-NoProfile", "-STA", "-Command", ps_script]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("spawn janela");
    std::thread::sleep(Duration::from_millis(1200));

    let wm = Arc::new(WindowManager::new());
    let mut found_id = None;
    for _ in 0..15 {
        let list = wm.refresh(None, Some(false)).expect("refresh");
        if let Some(t) = list.windows.iter().find(|w| w.title.contains("Nexa Benchmark Target Window")) {
            found_id = Some(t.window_id.clone());
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let window_id = found_id.expect("janela externa nao encontrada");
    wm.select(&window_id).expect("select");

    let cm = Arc::new(CaptureManager::new(wm.clone()));
    let vm = Arc::new(VisionManager::new(cm.clone()));
    assert_eq!(vm.get_status().state, VisionState::Idle);
    cm.report_backend_unavailable(false).expect("telemetry ok");
    let full_mode = std::env::var("NEXA_BENCHMARK_MODE").map(|v| v.eq_ignore_ascii_case("full")).unwrap_or(false);
    let logical_cpus = std::thread::available_parallelism().map(|n| n.get() as f64).unwrap_or(1.0);
    let (d_in, d_min, d_low, d_bal, d_hi, d_ext, d_stab, d_end) = if full_mode { (300, 300, 600, 600, 300, 300, 1800, 300) } else { (4, 5, 6, 6, 5, 5, 8, 4) };

    let cpu0 = process_cpu_seconds();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(d_in));
    let el_in = t0.elapsed().as_secs_f64();
    let cpu_in = ((process_cpu_seconds() - cpu0) / (el_in * logical_cpus)) * 100.0;
    let ram_in = process_working_set_mb();

    let mut rows = vec![serde_json::json!({
        "scenario": "Nexa aberto, captura inativa",
        "duration_s": (el_in * 100.0).round() / 100.0,
        "cpu_pct": (cpu_in * 100.0).round() / 100.0,
        "ram_mb": (ram_in * 100.0).round() / 100.0,
        "ram_delta_mb": 0.0,
        "abandoned_sessions": 0,
        "active_experimental_consumers": 0
    })];

    let init_t = Instant::now();
    let init_cfg = CaptureConfig { profile: CaptureProfile::Low, target_fps: 15, max_width: 416, max_height: 416, max_buffers: 3, preserve_aspect_ratio: true };
    let st = cm.start(&window_id, Some(init_cfg), true).expect("start capture");
    let sid = Some(st.session_id.clone());
    let sgen = Some(st.generation);
    cm.set_granted_budget(ResourceBudget { ram_bytes: Some(1024*1024*1024), vram_bytes: Some(1024*1024*1024), session_id: sid.clone(), session_generation: sgen, budget_revision: Some(1), backend_session_id: Some("bench".into()) }).expect("grant");

    while cm.get_statistics().received_frames == 0 && init_t.elapsed() < Duration::from_secs(4) {
        cm.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    let startup_ms = init_t.elapsed().as_secs_f64() * 1000.0;

    let list_scen = [
        ("Perfil Minimal", CaptureProfile::Minimal, d_min),
        ("Perfil Low", CaptureProfile::Low, d_low),
        ("Perfil Balanced", CaptureProfile::Balanced, d_bal),
        ("Perfil High", CaptureProfile::High, d_hi),
        ("Perfil Extreme", CaptureProfile::Extreme, d_ext),
        ("Estabilidade em Balanced", CaptureProfile::Balanced, d_stab),
    ];

    let mut rev = 2u64;
    for (name, profile, secs) in list_scen {
        let (fps, mw, mh) = profile_limits(profile);
        cm.update_config(CaptureConfig { profile, target_fps: fps, max_width: mw, max_height: mh, max_buffers: 3, preserve_aspect_ratio: true }).expect("update_config");
        cm.set_granted_budget(ResourceBudget { ram_bytes: Some(1024*1024*1024), vram_bytes: Some(1024*1024*1024), session_id: sid.clone(), session_generation: sgen, budget_revision: Some(rev), backend_session_id: Some("bench".into()) }).expect("refresh");
        rev += 1;

        let warm = Instant::now();
        while warm.elapsed() < Duration::from_millis(400) { cm.tick(); std::thread::sleep(Duration::from_millis(5)); }

        let sb = cm.get_statistics();
        let cs = process_cpu_seconds();
        let st_t = Instant::now();
        while st_t.elapsed() < Duration::from_secs(secs) { cm.tick(); std::thread::sleep(Duration::from_millis(4)); }
        let el = st_t.elapsed().as_secs_f64();
        let cp = ((process_cpu_seconds() - cs) / (el * logical_cpus)) * 100.0;
        let rm = process_working_set_mb();
        let sa = cm.get_statistics();
        let dg = cm.get_diagnostics();
        let dr = sa.received_frames.saturating_sub(sb.received_frames);
        let dd = sa.dropped_frames.saturating_sub(sb.dropped_frames);

        rows.push(serde_json::json!({
            "scenario": name,
            "target_fps": fps,
            "limit": format!("{}x{}", mw, mh),
            "duration_s": (el * 100.0).round() / 100.0,
            "cpu_pct": (cp * 100.0).round() / 100.0,
            "cpu_delta_pp": ((cp - cpu_in) * 100.0).round() / 100.0,
            "ram_mb": (rm * 100.0).round() / 100.0,
            "ram_delta_mb": ((rm - ram_in) * 100.0).round() / 100.0,
            "measured_fps": ((dr as f64 / el) * 100.0).round() / 100.0,
            "capture_fps": sa.capture_fps,
            "processing_fps": sa.processing_fps,
            "capture_latency_ms": sa.capture_latency_ms,
            "transfer_latency_ms": sa.transfer_latency_ms,
            "processing_latency_ms": sa.processing_latency_ms,
            "received_frames": dr,
            "dropped_frames": dd,
            "abandoned_sessions": if dg.status.session.is_some() { 0 } else { 1 },
            "active_experimental_consumers": if vm.get_status().state != VisionState::Idle { 1 } else { 0 }
        }));
    }

    cm.stop().expect("stop capture");
    assert_eq!(cm.get_status().state, CaptureState::Idle);
    let ce0 = process_cpu_seconds();
    let te = Instant::now();
    std::thread::sleep(Duration::from_secs(d_end));
    let el_end = te.elapsed().as_secs_f64();
    let cpu_end = ((process_cpu_seconds() - ce0) / (el_end * logical_cpus)) * 100.0;
    let ram_end = process_working_set_mb();

    rows.push(serde_json::json!({
        "scenario": "Captura encerrada",
        "duration_s": (el_end * 100.0).round() / 100.0,
        "cpu_pct": (cpu_end * 100.0).round() / 100.0,
        "ram_mb": (ram_end * 100.0).round() / 100.0,
        "ram_delta_mb": ((ram_end - ram_in) * 100.0).round() / 100.0,
        "abandoned_sessions": if cm.get_diagnostics().status.session.is_some() { 1 } else { 0 },
        "active_experimental_consumers": if vm.get_status().state != VisionState::Idle { 1 } else { 0 }
    }));

    let _ = child.kill();
    let _ = child.wait();

    let out = serde_json::json!({
        "mode": if full_mode { "full" } else { "quick" },
        "startup_to_first_frame_ms": (startup_ms * 100.0).round() / 100.0,
        "logical_cpus": logical_cpus,
        "scenarios": rows
    });
    let pretty = serde_json::to_string_pretty(&out).expect("json");
    println!("=== NEXA_BENCHMARK_JSON_START ===\n{pretty}\n=== NEXA_BENCHMARK_JSON_END ===");
    let _ = std::fs::write("..\\docs\\benchmark-fase-08-windows.json", &pretty);
}

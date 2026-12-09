//! Benchmark nativo do motor de captura (WGC/D3D11) — Fase 08.4, item 11;
//! homologação Fase 08.5, item 11.
//!
//! O teste `benchmark_real_wgc_scenarios` é `#[ignore]`: a execução
//! normal (`cargo test`) NUNCA o roda automaticamente. Modo rápido
//! (~43 s): `cargo test --manifest-path src-tauri/Cargo.toml
//! benchmark_real_wgc_scenarios -- --ignored --nocapture`. Modo completo
//! (~75 min): `$env:NEXA_BENCHMARK_MODE = "full"` antes do mesmo comando.
//! O modo rápido é executado PRIMEIRO; o completo só após confirmar
//! funcionamento e estabilidade no rápido. Ambos só rodam no Windows do
//! Miguel (janela própria animada via PowerShell + WGC real).
//!
//! DOIS TIPOS DE BENCHMARK — NÃO CONFUNDIR:
//! - Benchmark NATIVO (este arquivo): isola o motor — WGC, Direct3D 11,
//!   scheduler, buffers e processamento Rust. É o que este teste mede.
//! - Benchmark INTEGRADO (procedimento separado, ainda não executado):
//!   Rust + Python + IPC + WebView + prévia + gerenciamento real de
//!   recursos do aplicativo completo. Este benchmark nativo NÃO o
//!   substitui; os resultados daqui são homologação do motor, não do app.
//!
//! RESSALVAS — LEIA ANTES DE USAR OS NÚMEROS (também registradas no
//! JSON do relatório, em `measurement_notes`):
//! - CPU: mede o PROCESSO DO TESTE Rust (`cargo test`), não o aplicativo
//!   desktop completo.
//! - RAM: working set PONTUAL do processo do teste
//!   (`K32GetProcessMemoryInfo`), não média nem pico contínuo.
//! - FPS (`measured_fps`): quadros RECEBIDOS pelo Capture Manager
//!   (`received_frames / duração`), não quadros apresentados.
//! - VRAM: NÃO HÁ MEDIÇÃO FÍSICA — `vram_measured: false` e
//!   `vram_mb: null` em todas as linhas. Nenhum valor é inventado.
//! - Prévia: o transporte binário interno é exercido, mas o fluxo
//!   completo do WebView (renderização no canvas) NÃO é reproduzido.
//! - Agendamento: o teste chama `tick()` diretamente em intervalos
//!   curtos, não o agendamento do aplicativo.
//! - Concessão: orçamento SINTÉTICO de 1 GiB (RAM e VRAM) concedido pelo
//!   próprio benchmark (`backend_session_id: "bench"`), não pelo
//!   Resource Management Engine real.
//! - Sessões abandonadas: CONTADOR por cenário — não comprova liberação
//!   de todos os recursos.
//! - Consumidor experimental: o Vision Manager NÃO é ativado aqui
//!   (permanece `Idle`; `active_experimental_consumers` é 0 por
//!   construção) — a medição integrada o cobre.
//!
//! SAÍDA: o relatório JSON é salvo em
//! `docs/benchmark-fase-08-windows.json`, resolvido a partir de
//! `CARGO_MANIFEST_DIR` (nunca do diretório de trabalho do processo de
//! teste). O arquivo já gerado pelo Miguel (commit e8cdc3d) só é
//! substituído por uma NOVA execução deste benchmark no Windows; a
//! escrita FALHA ALTO (panic) se não for possível salvar — um relatório
//! não salvo nunca passa silencioso. O JSON também é impresso entre os
//! marcadores `NEXA_BENCHMARK_JSON_START/END`.
//!
//! Valores reais já medidos pelo Miguel (não re-medidos aqui):
//! cargo test 251/251, vitest 244/244, pytest 87/87; teto real ~23–24
//! FPS; Low 15,09 FPS; inicialização 211,92 ms — ver
//! `docs/benchmark-fase-08-windows.json`.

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

/// Nomes dos 8 cenários do benchmark, na ordem de execução.
const SCENARIO_NAMES: [&str; 8] = [
    "Nexa aberto, captura inativa",
    "Perfil Minimal",
    "Perfil Low",
    "Perfil Balanced",
    "Perfil High",
    "Perfil Extreme",
    "Estabilidade em Balanced",
    "Captura encerrada",
];

/// Durações dos cenários em segundos, na ordem de `SCENARIO_NAMES`:
/// inativa, Minimal, Low, Balanced, High, Extreme, estabilidade
/// Balanced, encerrada.
/// - Rápido: 4+5+6+6+5+5+8+4 = 43 s (soma das durações dos cenários;
///   sem inicialização, aquecimento ou compilação).
/// - Completo: 300+300+600+600+300+300+1800+300 = 4500 s (75 min).
fn scenario_durations(full_mode: bool) -> [u64; 8] {
    if full_mode { [300, 300, 600, 600, 300, 300, 1800, 300] } else { [4, 5, 6, 6, 5, 5, 8, 4] }
}

/// Caminho do relatório JSON da homologação.
///
/// Resolvido a partir de `CARGO_MANIFEST_DIR` (o diretório `src-tauri`)
/// em tempo de compilação — nunca do diretório de trabalho do processo
/// de teste, que varia conforme a invocação. O arquivo já gerado pelo
/// Miguel (`docs/benchmark-fase-08-windows.json`, commit e8cdc3d) só é
/// substituído por uma NOVA execução deste benchmark no Windows; nenhuma
/// execução normal de testes o toca (o teste é `#[ignore]`).
fn benchmark_output_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("docs")
        .join("benchmark-fase-08-windows.json")
}

/// Monta o relatório do benchmark com as ressalvas de medição
/// (Fase 08.5, item 11): o JSON carrega, além dos cenários, o tipo de
/// benchmark (`native`), a marca explícita de VRAM não medida e as
/// notas de escopo — nenhum número é apresentado como se medisse mais
/// do que realmente mede.
fn build_benchmark_report(
    mode: &str,
    startup_ms: f64,
    logical_cpus: f64,
    rows: Vec<serde_json::Value>,
) -> serde_json::Value {
    serde_json::json!({
        "benchmark_kind": "native",
        "mode": mode,
        "startup_to_first_frame_ms": (startup_ms * 100.0).round() / 100.0,
        "logical_cpus": logical_cpus,
        // VRAM NÃO tem medição física correspondente: registrada como
        // não medida — nunca um valor inventado.
        "vram_measured": false,
        "measurement_notes": {
            "native_scope": "WGC, Direct3D 11, scheduler, buffers e processamento Rust",
            "integrated_benchmark": "procedimento separado (Rust, Python, IPC, WebView, previa e gerenciamento real de recursos) — ainda nao executado; este benchmark nativo nao o substitui",
            "cpu_scope": "processo do teste Rust (cargo test), nao o aplicativo desktop completo",
            "ram_scope": "working set pontual do processo do teste (K32GetProcessMemoryInfo)",
            "fps_basis": "quadros recebidos pelo Capture Manager (received_frames / duracao)",
            "vram": "sem medicao fisica — nao medida, nunca estimada como valor",
            "preview_scope": "transporte binario interno; nao reproduz todo o fluxo do WebView",
            "scheduling": "tick() chamado diretamente em intervalos curtos, nao o agendamento do aplicativo",
            "grant": "orcamento sintetico de 1 GiB (RAM/VRAM) concedido pelo proprio benchmark",
            "abandoned_sessions": "contador por cenario; nao comprova liberacao de todos os recursos",
            "vision_consumer": "Vision Manager nao ativado (permanece Idle); medicao integrada o cobre"
        },
        "scenarios": rows
    })
}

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
    let (d_in, d_min, d_low, d_bal, d_hi, d_ext, d_stab, d_end) = {
        let d = scenario_durations(full_mode);
        (d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7])
    };

    let cpu0 = process_cpu_seconds();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(d_in));
    let el_in = t0.elapsed().as_secs_f64();
    let cpu_in = ((process_cpu_seconds() - cpu0) / (el_in * logical_cpus)) * 100.0;
    let ram_in = process_working_set_mb();

    let mut rows = vec![serde_json::json!({
        "scenario": SCENARIO_NAMES[0],
        "duration_s": (el_in * 100.0).round() / 100.0,
        "cpu_pct": (cpu_in * 100.0).round() / 100.0,
        "ram_mb": (ram_in * 100.0).round() / 100.0,
        "ram_delta_mb": 0.0,
        "vram_mb": null,
        "abandoned_sessions": 0,
        "active_experimental_consumers": 0
    })];

    let init_t = Instant::now();
    let init_cfg = CaptureConfig { profile: CaptureProfile::Low, target_fps: 15, max_width: 416, max_height: 416, max_buffers: 3, preserve_aspect_ratio: true };
    let st = cm.start_without_admission_for_tests(&window_id, Some(init_cfg), true).expect("start capture");
    let sid = Some(st.session_id.clone());
    let sgen = Some(st.generation);
    cm.set_granted_budget(ResourceBudget { ram_bytes: Some(1024*1024*1024), vram_bytes: Some(1024*1024*1024), session_id: sid.clone(), session_generation: sgen, budget_revision: Some(1), backend_session_id: Some("bench".into()), admission_id: None }).expect("grant");

    while cm.get_statistics().received_frames == 0 && init_t.elapsed() < Duration::from_secs(4) {
        cm.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    let startup_ms = init_t.elapsed().as_secs_f64() * 1000.0;

    let list_scen = [
        (SCENARIO_NAMES[1], CaptureProfile::Minimal, d_min),
        (SCENARIO_NAMES[2], CaptureProfile::Low, d_low),
        (SCENARIO_NAMES[3], CaptureProfile::Balanced, d_bal),
        (SCENARIO_NAMES[4], CaptureProfile::High, d_hi),
        (SCENARIO_NAMES[5], CaptureProfile::Extreme, d_ext),
        (SCENARIO_NAMES[6], CaptureProfile::Balanced, d_stab),
    ];

    let mut rev = 2u64;
    for (name, profile, secs) in list_scen {
        let (fps, mw, mh) = profile_limits(profile);
        cm.update_config(CaptureConfig { profile, target_fps: fps, max_width: mw, max_height: mh, max_buffers: 3, preserve_aspect_ratio: true }).expect("update_config");
        cm.set_granted_budget(ResourceBudget { ram_bytes: Some(1024*1024*1024), vram_bytes: Some(1024*1024*1024), session_id: sid.clone(), session_generation: sgen, budget_revision: Some(rev), backend_session_id: Some("bench".into()), admission_id: None }).expect("refresh");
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
            "vram_mb": null,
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
        "scenario": SCENARIO_NAMES[7],
        "duration_s": (el_end * 100.0).round() / 100.0,
        "cpu_pct": (cpu_end * 100.0).round() / 100.0,
        "ram_mb": (ram_end * 100.0).round() / 100.0,
        "ram_delta_mb": ((ram_end - ram_in) * 100.0).round() / 100.0,
        "vram_mb": null,
        "abandoned_sessions": if cm.get_diagnostics().status.session.is_some() { 1 } else { 0 },
        "active_experimental_consumers": if vm.get_status().state != VisionState::Idle { 1 } else { 0 }
    }));

    let _ = child.kill();
    let _ = child.wait();

    let out = build_benchmark_report(if full_mode { "full" } else { "quick" }, startup_ms, logical_cpus, rows);
    let pretty = serde_json::to_string_pretty(&out).expect("json");
    println!("=== NEXA_BENCHMARK_JSON_START ===\n{pretty}\n=== NEXA_BENCHMARK_JSON_END ===");
    // Fase 08.5, item 11: a escrita do relatório FALHA ALTO — um
    // relatório não salvo nunca passa silencioso (`let _ =` anterior).
    // O caminho é resolvido por `CARGO_MANIFEST_DIR`, não pelo
    // diretório de trabalho do processo de teste.
    let out_path = benchmark_output_path();
    if let Some(parent) = out_path.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            panic!("benchmark: nao foi possivel criar o diretorio do relatorio {}: {err}", parent.display());
        }
    }
    if let Err(err) = std::fs::write(&out_path, &pretty) {
        panic!("benchmark: relatorio NAO foi salvo em {}: {err}", out_path.display());
    }
    println!("benchmark: relatorio salvo em {}", out_path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_and_full_durations_match_spec() {
        // Fase 08.5, item 11: modo rápido soma 43 s; modo completo soma
        // 75 min (4500 s) — somas das durações dos cenários, sem
        // inicialização, aquecimento ou compilação.
        assert_eq!(scenario_durations(false), [4, 5, 6, 6, 5, 5, 8, 4]);
        assert_eq!(scenario_durations(false).iter().sum::<u64>(), 43);
        assert_eq!(scenario_durations(true), [300, 300, 600, 600, 300, 300, 1800, 300]);
        assert_eq!(scenario_durations(true).iter().sum::<u64>(), 4500);
    }

    #[test]
    fn benchmark_output_path_points_to_repo_docs() {
        // Fase 08.5, item 11: o relatório é salvo em
        // `docs/benchmark-fase-08-windows.json` do repo — o teste só
        // verifica o CAMINHO resolvido, nunca escreve no arquivo já
        // gerado pelo Miguel.
        let path = benchmark_output_path();
        assert!(path.is_absolute(), "caminho resolvido a partir de CARGO_MANIFEST_DIR: {}", path.display());
        assert!(
            path.ends_with("docs/benchmark-fase-08-windows.json"),
            "relatorio em docs/benchmark-fase-08-windows.json: {}",
            path.display()
        );
    }

    #[test]
    fn benchmark_report_structure_records_real_data_shape() {
        // Fase 08.5, item 13: o relatório do benchmark rápido tem a
        // estrutura de dados reais — 8 cenários na ordem, modo, tipo
        // nativo, VRAM marcada como não medida e ressalvas de escopo.
        // Os valores numéricos aqui são SINTÉTICOS e servem SÓ para
        // validar o esquema; nenhum número deste teste é resultado
        // medido.
        let durations = scenario_durations(false);
        let rows: Vec<serde_json::Value> = SCENARIO_NAMES
            .iter()
            .zip(durations.iter())
            .map(|(name, secs)| {
                serde_json::json!({
                    "scenario": name,
                    "duration_s": *secs as f64,
                    "cpu_pct": 0.0,
                    "ram_mb": 0.0,
                    "vram_mb": null,
                    "abandoned_sessions": 0,
                    "active_experimental_consumers": 0
                })
            })
            .collect();
        let report = build_benchmark_report("quick", 0.0, 8.0, rows);
        assert_eq!(report["benchmark_kind"], "native");
        assert_eq!(report["mode"], "quick");
        assert_eq!(report["vram_measured"], false);
        let notes = &report["measurement_notes"];
        assert!(notes["cpu_scope"].as_str().unwrap().contains("processo do teste Rust"));
        assert!(notes["ram_scope"].as_str().unwrap().contains("working set"));
        assert!(notes["fps_basis"].as_str().unwrap().contains("recebidos"));
        assert!(notes["vram"].as_str().unwrap().contains("nao medida"));
        assert!(notes["grant"].as_str().unwrap().contains("1 GiB"));
        assert!(notes["integrated_benchmark"].as_str().unwrap().contains("ainda nao executado"));
        let scenarios = report["scenarios"].as_array().expect("scenarios");
        assert_eq!(scenarios.len(), 8);
        for (row, expected_name) in scenarios.iter().zip(SCENARIO_NAMES.iter()) {
            assert_eq!(row["scenario"], *expected_name);
            assert!(row.get("duration_s").is_some());
            assert_eq!(row["vram_mb"], serde_json::Value::Null, "VRAM nunca inventada: {expected_name}");
        }
        assert_eq!(scenarios[0]["duration_s"], 4.0);
        assert_eq!(scenarios[6]["duration_s"], 8.0);
    }
}

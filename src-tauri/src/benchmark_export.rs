//! Exportador local de diagnóstico para o benchmark (Fase 09.2, §12.3).
//!
//! Quando o aplicativo é lançado com `NEXA_BENCHMARK_EXPORT=1`, uma
//! thread de fundo escreve JSON Lines em
//! `<NEXA_BENCHMARK_DIR>/diagnostics.jsonl` (padrão:
//! `app_local_data_dir/benchmark/diagnostics.jsonl`):
//!
//! - linha `run_start` na abertura (versão, PID, instante);
//! - uma linha `sample` por segundo (captura, overlay, recursos, janela);
//! - uma linha `event` a cada transição de janela/sessão
//!   (`window_created`, `window_destroyed`, `session_started`,
//!   `session_ended`).
//!
//! As métricas vêm dos contratos IPC já existentes
//! (`CaptureManager::get_statistics()` + `OverlayManager::get_diagnostics()`)
//! — nenhum HTTP, nenhum token do bridge exposto, nenhum servidor
//! público. Valores indisponíveis são `null`, nunca inventados. Erros
//! de E/S nunca derrubam o aplicativo: a falha ao criar o arquivo
//! encerra o exportador silenciosamente e falhas de escrita por linha
//! são ignoradas (o coletor registra `diagnostics_unavailable`).
//!
//! O arquivo é truncado a cada inicialização (uma execução = um arquivo).
//! A thread é destacada e termina com o processo; não há gancho de
//! encerramento — o encerramento gerenciado do aplicativo é feito pelo
//! `main.rs` (a janela flutuante é destruída antes dos serviços dos
//! quais ela depende).

use crate::capture::CaptureManager;
use crate::overlay::OverlayManager;
use crate::windows::window_types::format_rfc3339;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Inicia o exportador quando `NEXA_BENCHMARK_EXPORT=1` (Fase 09.2,
/// §12.3). Sem a variável, não faz nada. O diretório vem de
/// `NEXA_BENCHMARK_DIR` ou do padrão acima.
pub fn maybe_start_benchmark_export(
    capture: Arc<CaptureManager>,
    overlay: Arc<OverlayManager>,
    app: &tauri::AppHandle,
) {
    let enabled = std::env::var("NEXA_BENCHMARK_EXPORT")
        .map(|v| v == "1")
        .unwrap_or(false);
    if !enabled {
        return;
    }
    let dir = match std::env::var("NEXA_BENCHMARK_DIR") {
        Ok(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => app
            .path()
            .app_local_data_dir()
            .map(|d| d.join("benchmark"))
            .unwrap_or_else(|_| PathBuf::from("benchmark")),
    };
    let _ = std::thread::Builder::new()
        .name("nexa-benchmark-export".to_string())
        .spawn(move || run_export(capture, overlay, dir));
}

fn now_str() -> String {
    format_rfc3339(SystemTime::now())
}

fn bytes_to_mb(bytes: Option<u64>) -> Option<f64> {
    bytes.map(|b| b as f64 / (1024.0 * 1024.0))
}

fn run_export(capture: Arc<CaptureManager>, overlay: Arc<OverlayManager>, dir: PathBuf) {
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("diagnostics.jsonl");
    let mut file = match std::fs::File::create(&path) {
        Ok(f) => f,
        Err(_) => return,
    };
    let _ = writeln!(
        file,
        "{}",
        json!({
            "kind": "run_start",
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "started_at": now_str(),
            "app": "nexa-ai-player",
        })
    );
    let _ = file.flush();
    let mut prev_window_created = false;
    let mut prev_session: Option<(String, u64)> = None;
    let mut last_sample = Instant::now() - Duration::from_secs(1);
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let diag = overlay.get_diagnostics();
        // --- Eventos de transição (a cada polling de 250 ms) ---
        let session_now = diag
            .status
            .session
            .as_ref()
            .map(|s| (s.session_id.clone(), s.generation));
        if diag.window_created && !prev_window_created {
            write_event(&mut file, "window_created", &session_now);
        }
        if !diag.window_created && prev_window_created {
            write_event(&mut file, "window_destroyed", &session_now);
        }
        match (&prev_session, &session_now) {
            (None, Some(_)) => write_event(&mut file, "session_started", &session_now),
            (Some(_), None) => write_event(&mut file, "session_ended", &prev_session),
            _ => {}
        }
        prev_window_created = diag.window_created;
        prev_session = session_now;
        // --- Amostra (1/s) ---
        if last_sample.elapsed() < Duration::from_secs(1) {
            continue;
        }
        last_sample = Instant::now();
        let capture_status = capture.get_status();
        let stats = capture.get_statistics();
        let session = diag.status.session.as_ref();
        let line = json!({
            "kind": "sample",
            "ts": now_str(),
            "capture": {
                "state": serde_json::to_value(capture_status.state).unwrap_or(Value::Null),
                "capture_fps": stats.capture_fps,
                "processing_fps": stats.processing_fps,
                "preview_fps": stats.preview_fps,
                "capture_latency_ms": stats.capture_latency_ms,
                "processing_latency_ms": stats.processing_latency_ms,
                "dropped_frames": stats.dropped_frames,
                "received_frames": stats.received_frames,
                "presented_frames": stats.presented_frames,
                "frame_age_ms": stats.frame_age_ms,
            },
            "overlay": {
                "state": serde_json::to_value(diag.status.state).unwrap_or(Value::Null),
                "session_id": session.map(|s| s.session_id.clone()),
                "generation": session.map(|s| s.generation),
                "effective_hz": diag.effective_update_hz,
                "configured_hz": diag.configured_update_hz,
                "snapshots_built": diag.snapshots_built,
                "snapshots_emitted": diag.snapshots_emitted,
                "snapshots_coalesced": diag.snapshots_coalesced,
                "cache_hits": diag.cache_hits,
                "native_hardware_reads": diag.native_hardware_reads,
                "rejected_snapshots": diag.rejected_snapshots,
                "auth_checks": diag.authorization_checks,
            },
            "resource": {
                "pressure": diag.status.resource_pressure,
                "granted_ram_mb": bytes_to_mb(diag.consumer.granted_ram_bytes),
                "granted_vram_mb": bytes_to_mb(diag.consumer.granted_vram_bytes),
                "grant_state": diag.consumer.grant_state,
            },
            "window": {
                "floating_window_created": diag.window_created,
                "floating_window_count": if diag.window_created { 1 } else { 0 },
            },
        });
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}

fn write_event(file: &mut std::fs::File, event: &str, session: &Option<(String, u64)>) {
    let _ = writeln!(
        file,
        "{}",
        json!({
            "kind": "event",
            "ts": now_str(),
            "event": event,
            "session_id": session.as_ref().map(|(id, _)| id.clone()),
            "generation": session.as_ref().map(|(_, gen)| gen),
        })
    );
    let _ = file.flush();
}

//! Adaptador de contrato IPC (Zod <-> Rust) da Fase 09.

use super::overlay_errors::OverlayError;
use super::overlay_types::{
    OverlayAnchor, OverlayCapabilities, OverlayConfig, OverlayDiagnostics, OverlayEventKind,
    OverlayEventPayload, OverlayGeometry, OverlayMode, OverlayPosition, OverlaySession,
    OverlaySnapshot, OverlaySourceStatus, OverlayState, OverlayStatus, OverlayTheme,
};
use crate::windows::window_manager::WindowManager;
use serde_json::{json, Value};

pub fn capabilities_to_ipc(caps: &OverlayCapabilities, vision_enabled: bool) -> Value {
    json!({
        "supported": caps.supported,
        "reason": caps.reason,
        "multi_monitor": caps.supported,
        "dpi_aware": caps.supported,
        "transparent_window": caps.supported,
        "max_update_hz": caps.max_update_hz,
        "vision_manager_enabled": vision_enabled,
    })
}

fn mode_to_str(mode: OverlayMode) -> &'static str {
    match mode {
        OverlayMode::Informative => "Informative",
        OverlayMode::Interactive => "Interactive",
        OverlayMode::Compact => "Compact",
    }
}
fn anchor_to_str(anchor: OverlayAnchor) -> &'static str {
    match anchor {
        OverlayAnchor::TopLeft => "top-left",
        OverlayAnchor::TopCenter => "top-center",
        OverlayAnchor::TopRight => "top-right",
        OverlayAnchor::MiddleLeft => "middle-left",
        OverlayAnchor::Center => "center",
        OverlayAnchor::MiddleRight => "middle-right",
        OverlayAnchor::BottomLeft => "bottom-left",
        OverlayAnchor::BottomCenter => "bottom-center",
        OverlayAnchor::BottomRight => "bottom-right",
        OverlayAnchor::Custom => "custom",
    }
}

pub fn config_to_ipc(cfg: &OverlayConfig) -> Value {
    let theme = match cfg.theme {
        OverlayTheme::Dark => "dark",
        OverlayTheme::Light => "light",
    };
    json!({
        "theme": theme,
        "opacity": (cfg.opacity * 100.0).round().clamp(0.0, 100.0) as i64,
        "anchor": anchor_to_str(cfg.position.anchor),
        "margin_px": cfg.position.margin_px,
        "visual_scale": (cfg.visual_scale * 100.0).round().clamp(50.0, 200.0) as i64,
        "mode": mode_to_str(cfg.mode),
        "panels": {
            "capture": cfg.capture_panel,
            "hardware": cfg.hardware_panel,
            "resources": cfg.resource_panel,
            "diagnostics": cfg.diagnostics_panel,
        },
        "animations": cfg.animations,
        "auto_start": cfg.auto_start,
    })
}

fn parse_anchor(s: &str) -> Result<OverlayAnchor, OverlayError> {
    match s {
        "top-left" | "top_left" => Ok(OverlayAnchor::TopLeft),
        "top-center" | "top_center" => Ok(OverlayAnchor::TopCenter),
        "top-right" | "top_right" => Ok(OverlayAnchor::TopRight),
        "middle-left" | "middle_left" => Ok(OverlayAnchor::MiddleLeft),
        "center" => Ok(OverlayAnchor::Center),
        "middle-right" | "middle_right" => Ok(OverlayAnchor::MiddleRight),
        "bottom-left" | "bottom_left" => Ok(OverlayAnchor::BottomLeft),
        "bottom-center" | "bottom_center" => Ok(OverlayAnchor::BottomCenter),
        "bottom-right" | "bottom_right" => Ok(OverlayAnchor::BottomRight),
        "custom" => Ok(OverlayAnchor::Custom),
        _ => Err(OverlayError::invalid_argument(format!("âncora inválida: {s}"))),
    }
}

pub fn config_from_ipc(raw: &Value, current: &OverlayConfig) -> Result<OverlayConfig, OverlayError> {
    let mut out = current.clone();
    if let Some(theme) = raw.get("theme").and_then(|v| v.as_str()) {
        out.theme = match theme {
            "dark" => OverlayTheme::Dark,
            "light" => OverlayTheme::Light,
            _ => return Err(OverlayError::invalid_argument(format!("tema inválido: {theme}"))),
        };
    }
    if let Some(opacity) = raw.get("opacity").and_then(|v| v.as_f64()) {
        if !opacity.is_finite() || !(0.0..=100.0).contains(&opacity) {
            return Err(OverlayError::invalid_argument(format!("opacidade inválida: {opacity}")));
        }
        out.opacity = opacity / 100.0;
    }
    if let Some(anchor) = raw.get("anchor").and_then(|v| v.as_str()) {
        out.position.anchor = parse_anchor(anchor)?;
    }
    if let Some(margin) = raw.get("margin_px").and_then(|v| v.as_i64()) {
        out.position.margin_px = margin as i32;
    }
    if let Some(scale) = raw.get("visual_scale").and_then(|v| v.as_f64()) {
        if !scale.is_finite() || !(50.0..=200.0).contains(&scale) {
            return Err(OverlayError::invalid_argument(format!("escala inválida: {scale}")));
        }
        out.visual_scale = scale / 100.0;
    }
    if let Some(mode) = raw.get("mode").and_then(|v| v.as_str()) {
        out.mode = match mode {
            "Informative" => OverlayMode::Informative,
            "Interactive" => OverlayMode::Interactive,
            "Compact" => OverlayMode::Compact,
            _ => return Err(OverlayError::invalid_argument(format!("modo inválido: {mode}"))),
        };
    }
    if let Some(panels) = raw.get("panels").and_then(|v| v.as_object()) {
        if let Some(b) = panels.get("capture").and_then(|v| v.as_bool()) { out.capture_panel = b; }
        if let Some(b) = panels.get("hardware").and_then(|v| v.as_bool()) { out.hardware_panel = b; }
        if let Some(b) = panels.get("resources").and_then(|v| v.as_bool()) { out.resource_panel = b; }
        if let Some(b) = panels.get("diagnostics").and_then(|v| v.as_bool()) { out.diagnostics_panel = b; }
    }
    if let Some(auto_start) = raw.get("auto_start").and_then(|v| v.as_bool()) {
        out.auto_start = auto_start;
    }
    Ok(out)
}

pub fn position_from_ipc(raw: &Value, current: &OverlayPosition) -> Result<OverlayPosition, OverlayError> {
    let anchor_str = raw
        .get("anchor")
        .and_then(|v| v.as_str())
        .ok_or_else(|| OverlayError::invalid_argument("anchor obrigatório"))?;
    let anchor = parse_anchor(anchor_str)?;
    let margin_px = raw
        .get("margin_px")
        .and_then(|v| v.as_i64())
        .map(|m| m as i32)
        .unwrap_or(current.margin_px);
    let offset_x = raw
        .get("offset_x")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
        .unwrap_or(if anchor == OverlayAnchor::Custom { current.offset_x } else { 0 });
    let offset_y = raw
        .get("offset_y")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
        .unwrap_or(if anchor == OverlayAnchor::Custom { current.offset_y } else { 0 });
    Ok(OverlayPosition { anchor, offset_x, offset_y, margin_px })
}
pub fn session_to_ipc(s: &OverlaySession) -> Value {
    json!({
        "session_id": s.session_id,
        "generation": s.generation,
        "window_id": s.window_id,
        "window_title": s.window_title,
        "selection_generation": s.selection_generation,
        "kind": s.kind,
        "process_start_time": s.process_start_time,
        "capture_session_id": s.capture_session_id,
        "capture_session_generation": s.capture_session_generation,
        "geometry_revision": s.geometry_revision,
        "config_revision": s.configuration_revision,
        "created_at": s.created_at,
        "state": s.state,
    })
}

pub fn geometry_to_ipc(g: &OverlayGeometry, cfg: &OverlayConfig, wm: &WindowManager) -> Value {
    let scale = if g.scale_factor > 0.0 { g.scale_factor } else { 1.0 };
    let monitors = wm.get_monitors().unwrap_or_default();
    let mon = g
        .monitor_id
        .as_deref()
        .and_then(|id| monitors.iter().find(|m| m.monitor_id == id))
        .or_else(|| monitors.iter().find(|m| m.is_primary))
        .or_else(|| monitors.first());
    let (monitor_name, work_rect) = match mon {
        Some(m) => {
            let ms = if m.scale_factor > 0.0 { m.scale_factor } else { 1.0 };
            (
                Some(m.monitor_id.clone()),
                json!({
                    "x": (m.work_x as f64 / ms).round() as i32,
                    "y": (m.work_y as f64 / ms).round() as i32,
                    "width": ((m.work_width.max(1) as f64) / ms).round() as u32,
                    "height": ((m.work_height.max(1) as f64) / ms).round() as u32,
                }),
            )
        }
        // Sem monitor confiável: `null`, nunca o 1920×1080 inventado
        // (§10.2, Fase 09.1). O frontend trata `work_area` como
        // opcional/nulo.
        None => (None, Value::Null),
    };
    json!({
        "x": g.x,
        "y": g.y,
        "width": g.width.max(1),
        "height": g.height.max(1),
        "physical_x": ((g.x as f64) * scale).round() as i32,
        "physical_y": ((g.y as f64) * scale).round() as i32,
        "physical_width": (((g.width.max(1)) as f64) * scale).round() as u32,
        "physical_height": (((g.height.max(1)) as f64) * scale).round() as u32,
        "scale_factor": scale,
        "monitor_id": g.monitor_id,
        "monitor_name": monitor_name,
        "work_area": work_rect,
        "anchor": anchor_to_str(cfg.position.anchor),
        "margin_px": cfg.position.margin_px,
        "revision": g.geometry_revision,
        "within_work_area": true,
    })
}

pub fn status_to_ipc(
    st: &OverlayStatus,
    geom: Option<&OverlayGeometry>,
    eff_hz: Option<f64>,
    state_reason: &str,
    wm: &WindowManager,
) -> Value {
    let visible = matches!(
        st.state,
        OverlayState::Visible | OverlayState::Interactive | OverlayState::Repositioning
    );
    let mode = if st.state == OverlayState::Interactive {
        OverlayMode::Interactive
    } else {
        st.config_effective.mode
    };
    json!({
        "state": st.state,
        "session": st.session.as_ref().map(session_to_ipc),
        "config_requested": config_to_ipc(&st.config_requested),
        "config_effective": config_to_ipc(&st.config_effective),
        "geometry": geom.map(|g| geometry_to_ipc(g, &st.config_effective, wm)),
        "visible": visible,
        "mode": mode_to_str(mode),
        "resource_pressure": st.resource_pressure,
        "telemetry_unavailable": st.telemetry_unavailable,
        "effective_update_hz": eff_hz,
        "state_reason": state_reason,
        "revision": st.revision,
    })
}
pub fn snapshot_to_ipc(snap: &OverlaySnapshot) -> Value {
    let src_status = match snap.source_status {
        OverlaySourceStatus::Available => "AVAILABLE",
        OverlaySourceStatus::Minimized => "MINIMIZED",
        OverlaySourceStatus::Lost => "CLOSED",
        _ => "UNAVAILABLE",
    };
    let cap_state: Value = match &snap.capture_state {
        Some(state) if state != "NONE" => Value::String(state.clone()),
        _ => Value::Null,
    };
    let ram_pct = match (snap.hardware.ram_used_mb, snap.hardware.ram_total_mb) {
        (Some(u), Some(t)) if t > 0.0 => Some(((u / t) * 100.0).clamp(0.0, 100.0)),
        _ => None,
    };
    // Proveniência/idade/disponibilidade independentes por conjunto de
    // métricas (§17, Fase 09.1): o frontend mostra cada conjunto com a
    // sua própria atualidade, em vez de um único `stale` global.
    let freshness = |f: &super::overlay_types::MetricFreshness| {
        json!({
            "source": f.source,
            "available": f.available,
            "stale": f.stale,
            "age_ms": f.age_ms,
        })
    };
    json!({
        "overlay_session_id": snap.session_id,
        "generation": snap.generation,
        "sequence": snap.sequence,
        "timestamp": snap.timestamp,
        "source_status": src_status,
        "capture_state": cap_state,
        "resource_pressure": snap.resource_pressure,
        "hardware": {
            "cpu_name": snap.hardware.cpu_name,
            "cpu_percent": snap.hardware.cpu_percent,
            "gpu_name": snap.hardware.gpu_name,
            "gpu_percent": snap.hardware.gpu_percent,
            "ram_percent": ram_pct,
            "ram_used_mb": snap.hardware.ram_used_mb,
            "ram_total_mb": snap.hardware.ram_total_mb,
            "vram_used_mb": snap.hardware.vram_used_mb,
            "vram_total_mb": snap.hardware.vram_total_mb,
            "cpu_temperature_celsius": snap.hardware.temperature_celsius,
            "gpu_temperature_celsius": snap.hardware.temperature_celsius,
        },
        "capture": {
            "capture_fps": snap.capture.capture_fps,
            "processing_fps": snap.capture.processing_fps,
            "preview_fps": snap.capture.preview_fps,
            "capture_latency_ms": snap.capture.capture_latency_ms,
            "processing_latency_ms": snap.capture.processing_latency_ms,
            "frame_age_ms": snap.capture.frame_age_ms,
            "buffer_usage": snap.capture.buffer_usage,
            "buffer_capacity": snap.capture.buffer_capacity,
        },
        "data_age_ms": snap.freshness.capture_frame_age_ms.unwrap_or(0),
        "telemetry_stale": snap.freshness.stale,
        "telemetry_available": snap.freshness.telemetry_available,
        "freshness": {
            "hardware": freshness(&snap.freshness.hardware),
            "capture": freshness(&snap.freshness.capture),
            "resource": freshness(&snap.freshness.resource),
        },
        "warnings": snap.warnings,
    })
}

pub fn diagnostics_to_ipc(diag: &OverlayDiagnostics, wm: &WindowManager) -> Value {
    let monitors: Vec<Value> = wm.get_monitors().unwrap_or_default().into_iter()
        .map(|m| {
            let ms = if m.scale_factor > 0.0 { m.scale_factor } else { 1.0 };
            json!({
                "monitor_id": m.monitor_id,
                "name": m.monitor_id,
                "scale_factor": ms,
                "is_primary": m.is_primary,
                "work_area": {
                    "x": (m.work_x as f64 / ms).round() as i32,
                    "y": (m.work_y as f64 / ms).round() as i32,
                    "width": ((m.work_width.max(1) as f64) / ms).round() as u32,
                    "height": ((m.work_height.max(1) as f64) / ms).round() as u32,
                },
            })
        })
        .collect();
    let session_val = diag.status.session.as_ref().map(|s| {
        json!({
            "session_id": s.session_id,
            "generation": s.generation,
            "window_id": s.window_id,
            "window_title": s.window_title,
        })
    });
    json!({
        "state": diag.status.state,
        "session": session_val,
        "telemetry_available": !diag.telemetry_unavailable,
        "telemetry_stale": diag.telemetry_unavailable,
        "snapshot_age_ms": diag.snapshot_age_ms,
        "events_discarded": diag.events_discarded,
        // Contadores do agendador/consulta (Fase 09.2, §11): construídos
        // ≠ emitidos — a dedução semântica pode emitir menos que a
        // frequência configurada.
        "snapshots_built": diag.snapshots_built,
        "snapshots_emitted": diag.snapshots_emitted,
        "snapshots_coalesced": diag.snapshots_coalesced,
        "cache_hits": diag.cache_hits,
        "native_hardware_reads": diag.native_hardware_reads,
        "rejected_snapshots": diag.rejected_snapshots,
        "authorization_checks": diag.authorization_checks,
        "configured_update_hz": if diag.configured_update_hz > 0.0 { Some(diag.configured_update_hz) } else { None },
        "observed_update_hz": if diag.observed_update_hz > 0.0 { Some(diag.observed_update_hz) } else { None },
        "geometry_validated": diag.geometry_validated,
        "shutdown_state": diag.shutdown_state,
        "shutdown_timeouts": diag.shutdown_timeouts,
        "last_error": diag.last_error,
        "monitors": monitors,
        "scale_factor": if diag.scale_factor > 0.0 { Some(diag.scale_factor) } else { None },
        "effective_update_hz": if diag.effective_update_hz > 0.0 { Some(diag.effective_update_hz) } else { None },
        "revision": diag.status.revision,
    })
}

pub fn event_to_ipc(payload: &OverlayEventPayload, cfg: &OverlayConfig, wm: &WindowManager) -> Value {
    let gen = payload.generation.unwrap_or(0);
    match payload.event {
        OverlayEventKind::StateChanged => json!({
            "event": "state-changed",
            "session_id": payload.session_id,
            "generation": gen,
            "revision": payload.revision,
            "state": payload.state.unwrap_or(OverlayState::Idle),
            "reason": payload.detail.get("reason").and_then(|v| v.as_str()).unwrap_or(""),
            "at": payload.at,
        }),
        OverlayEventKind::SnapshotUpdated => {
            let seq = payload.detail.get("sequence").and_then(|v| v.as_u64()).unwrap_or(0);
            let raw_snap = payload.detail.get("snapshot").unwrap_or(&payload.detail);
            let snap = serde_json::from_value::<OverlaySnapshot>(raw_snap.clone())
                .ok()
                .map(|s| snapshot_to_ipc(&s))
                .unwrap_or(Value::Null);
            json!({
                "event": "snapshot-updated",
                "session_id": payload.session_id,
                "generation": gen,
                "revision": payload.revision,
                "sequence": seq,
                "snapshot": snap,
                "at": payload.at,
            })
        }
        OverlayEventKind::GeometryChanged => {
            let geom = payload
                .detail
                .get("geometry")
                .and_then(|v| serde_json::from_value::<OverlayGeometry>(v.clone()).ok())
                .map(|g| geometry_to_ipc(&g, cfg, wm))
                .unwrap_or(Value::Null);
            json!({
                "event": "geometry-changed",
                "session_id": payload.session_id,
                "generation": gen,
                "revision": payload.revision,
                "geometry": geom,
                "at": payload.at,
            })
        }
        OverlayEventKind::ConfigurationChanged => {
            let eff = payload
                .detail
                .get("effective")
                .and_then(|v| serde_json::from_value::<OverlayConfig>(v.clone()).ok())
                .map(|c| config_to_ipc(&c))
                .unwrap_or_else(|| config_to_ipc(cfg));
            json!({
                "event": "configuration-changed",
                "session_id": payload.session_id,
                "generation": gen,
                "revision": payload.revision,
                "config": eff,
                "at": payload.at,
            })
        }
        OverlayEventKind::AuthorizationRevoked => json!({
            "event": "authorization-revoked",
            "session_id": payload.session_id,
            "generation": gen,
            "revision": payload.revision,
            "reason": payload.detail.get("reason").and_then(|v| v.as_str()).unwrap_or("Autorização revogada."),
            "at": payload.at,
        }),
        OverlayEventKind::ResourceConstrained => json!({
            "event": "resource-constrained",
            "session_id": payload.session_id,
            "generation": gen,
            "revision": payload.revision,
            "pressure": payload.detail.get("pressure").and_then(|v| v.as_str()).unwrap_or("NORMAL"),
            "effective_update_hz": payload.detail.get("effective_update_hz").and_then(|v| v.as_f64()),
            "reason": payload.detail.get("reason").and_then(|v| v.as_str()).unwrap_or("Política de recursos aplicada."),
            "at": payload.at,
        }),
        OverlayEventKind::SessionEnded => json!({
            "event": "session-ended",
            "session_id": payload.session_id,
            "generation": gen,
            "revision": payload.revision,
            "reason": payload.detail.get("reason").and_then(|v| v.as_str()).unwrap_or("Sessão encerrada."),
            "at": payload.at,
        }),
        OverlayEventKind::Error => json!({
            "event": "error",
            "session_id": payload.session_id,
            "generation": gen,
            "revision": payload.revision,
            "reason": payload.detail.get("reason").and_then(|v| v.as_str()).unwrap_or("Erro no overlay."),
            "at": payload.at,
        }),
    }
}
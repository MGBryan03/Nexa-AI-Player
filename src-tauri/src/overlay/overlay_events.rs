//! Emissão de eventos — Fase 09 (§20).

use super::overlay_types::{overlay_event_name, OverlayEventKind, OverlayEventPayload};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

pub trait OverlayEventSink: Send + Sync + std::fmt::Debug {
    fn emit(&self, payload: OverlayEventPayload);
    fn sink_name(&self) -> &'static str;
}

#[derive(Debug)]
pub struct TauriOverlayEventSink {
    app: AppHandle,
}

impl TauriOverlayEventSink {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl OverlayEventSink for TauriOverlayEventSink {
    fn emit(&self, payload: OverlayEventPayload) {
        let name = overlay_event_name(payload.event);
        // Todos os 8 eventos vão para a janela flutuante (§18): a
        // flutuante precisa de `state-changed`, `configuration-changed`
        // e `resource-constrained` para respeitar a configuração
        // efetiva e a pressão vigente — antes só 5 chegavam.
        let to_overlay = true;
        // `snapshot-updated` vai também para a janela principal: o painel
        // de telemetria ao vivo da página de gerenciamento depende dele e,
        // sem isso, só um polling de 1 s o alimentaria (§16 proíbe polling
        // por componente). `geometry-changed` continua só no overlay.
        let to_main = !matches!(
            payload.event,
            OverlayEventKind::GeometryChanged
        );
        // Configuração EFETIVA vigente (§18): o adaptador nunca recebe
        // `OverlayConfig::default()` — a configuração real é lida do
        // manager (registrado em Tauri state em `main.rs`).
        let effective_config = self
            .app
            .try_state::<std::sync::Arc<super::overlay_manager::OverlayManager>>()
            .map(|manager| manager.get_config().1)
            .unwrap_or_default();
        let ipc_val = if let Some(wm) = self.app.try_state::<std::sync::Arc<crate::windows::window_manager::WindowManager>>() {
            super::overlay_ipc_adapter::event_to_ipc(&payload, &effective_config, wm.inner())
        } else {
            serde_json::to_value(&payload).unwrap_or(serde_json::Value::Null)
        };
        if to_overlay {
            if let Some(window) = self.app.get_webview_window("overlay") {
                let _ = window.emit(name, ipc_val.clone());
            }
        }
        if to_main {
            if let Some(window) = self.app.get_webview_window("main") {
                let _ = window.emit(name, ipc_val.clone());
            } else {
                let _ = self.app.emit(name, ipc_val.clone());
            }
        }
        if !to_overlay && !to_main {
            let _ = self.app.emit(name, ipc_val);
        }
    }

    fn sink_name(&self) -> &'static str {
        "tauri"
    }
}

#[derive(Debug, Default)]
pub struct MockEventSink {
    pub emitted: Mutex<Vec<OverlayEventPayload>>,
}

impl MockEventSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn emitted(&self) -> Vec<OverlayEventPayload> {
        self.emitted.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn count(&self, kind: OverlayEventKind) -> usize {
        self.emitted().iter().filter(|p| p.event == kind).count()
    }
}

impl OverlayEventSink for MockEventSink {
    fn emit(&self, payload: OverlayEventPayload) {
        if let Ok(mut guard) = self.emitted.lock() {
            guard.push(payload);
        }
    }

    fn sink_name(&self) -> &'static str {
        "mock"
    }
}

#[derive(Debug, Default)]
pub struct NullEventSink;

impl OverlayEventSink for NullEventSink {
    fn emit(&self, _payload: OverlayEventPayload) {}

    fn sink_name(&self) -> &'static str {
        "null"
    }
}
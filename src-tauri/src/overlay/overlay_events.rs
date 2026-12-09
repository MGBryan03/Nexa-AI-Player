//! Emissão de eventos — Fase 09 (§20).
//!
//! Usa a infraestrutura de eventos existente do Tauri. Eventos são
//! direcionados aos webviews que precisam recebê-los: atualizações de
//! snapshot/geometria vão para a janela `overlay`; estado, configuração,
//! recursos e erros vão para a janela principal (e para o overlay quando
//! ele existe). **Eventos de segurança nunca são descartados por
//! agrupamento de métricas** (§20): o sink os emite imediatamente, sem
//! passar pelo scheduler. Não há WebSocket, servidor HTTP novo ou polling.

use super::overlay_types::{overlay_event_name, OverlayEventKind, OverlayEventPayload};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

/// Destino de emissão de eventos do overlay.
pub trait OverlayEventSink: Send + Sync + std::fmt::Debug {
    fn emit(&self, payload: OverlayEventPayload);
    fn sink_name(&self) -> &'static str;
}

/// Emissor vivo: Tauri `AppHandle`, direcionado por janela.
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
        // Direcionamento (§20): snapshots e geometria pertencem ao
        // overlay; o resto pertence à janela principal — e os eventos de
        // segurança vão para AMBAS, sem exceção.
        let to_overlay = matches!(
            payload.event,
            OverlayEventKind::SnapshotUpdated
                | OverlayEventKind::GeometryChanged
                | OverlayEventKind::AuthorizationRevoked
                | OverlayEventKind::SessionEnded
                | OverlayEventKind::Error
        );
        let to_main = !matches!(
            payload.event,
            OverlayEventKind::SnapshotUpdated | OverlayEventKind::GeometryChanged
        );
        if to_overlay {
            if let Some(window) = self.app.get_webview_window("overlay") {
                let _ = window.emit(name, payload.clone());
            }
        }
        if to_main {
            if let Some(window) = self.app.get_webview_window("main") {
                let _ = window.emit(name, payload.clone());
            } else {
                let _ = self.app.emit(name, payload.clone());
            }
        }
        // Se nenhuma janela-alvo existe (ex.: overlay ainda não criado e
        // o evento é de segurança), o broadcast garante a entrega.
        if !to_overlay && !to_main {
            let _ = self.app.emit(name, payload);
        }
    }

    fn sink_name(&self) -> &'static str {
        "tauri"
    }
}

/// Emissor simulado (testes): registra tudo o que foi emitido.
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

/// Emissor nulo: descarta eventos (uso quando não há `AppHandle`, como em
/// testes de unidade do manager sem sink).
#[derive(Debug, Default)]
pub struct NullEventSink;

impl OverlayEventSink for NullEventSink {
    fn emit(&self, _payload: OverlayEventPayload) {}

    fn sink_name(&self) -> &'static str {
        "null"
    }
}

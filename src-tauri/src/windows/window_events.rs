//! Eventos Tauri do Window Manager — Fase 07 (item 21).
//!
//! Nomes de eventos `windows://*` e agrupamento de eventos frequentes
//! (movimento/redimensionamento): eventos de geometria da mesma janela
//! dentro da janela de coalescência são agrupados e só o mais recente é
//! emitido; eventos idênticos consecutivos são descartados.

use super::window_types::{WindowEventKind, WindowEventPayload};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const EVENT_INVENTORY_CHANGED: &str = "windows://inventory-changed";
pub const EVENT_SELECTION_CHANGED: &str = "windows://selection-changed";
pub const EVENT_GEOMETRY_CHANGED: &str = "windows://geometry-changed";
pub const EVENT_STATE_CHANGED: &str = "windows://state-changed";
pub const EVENT_MONITOR_CHANGED: &str = "windows://monitor-changed";
pub const EVENT_TARGET_LOST: &str = "windows://target-lost";

pub const ALL_WINDOW_EVENTS: [&str; 6] = [
    EVENT_INVENTORY_CHANGED,
    EVENT_SELECTION_CHANGED,
    EVENT_GEOMETRY_CHANGED,
    EVENT_STATE_CHANGED,
    EVENT_MONITOR_CHANGED,
    EVENT_TARGET_LOST,
];

pub fn event_name(kind: WindowEventKind) -> &'static str {
    match kind {
        WindowEventKind::InventoryChanged => EVENT_INVENTORY_CHANGED,
        WindowEventKind::SelectionChanged => EVENT_SELECTION_CHANGED,
        WindowEventKind::GeometryChanged => EVENT_GEOMETRY_CHANGED,
        WindowEventKind::StateChanged => EVENT_STATE_CHANGED,
        WindowEventKind::MonitorChanged => EVENT_MONITOR_CHANGED,
        WindowEventKind::TargetLost => EVENT_TARGET_LOST,
    }
}

/// Janela de agrupamento de eventos de geometria (item 21).
pub const COALESCE_WINDOW_MS: u64 = 120;

/// Agrupa eventos frequentes e descarta redundantes.
#[derive(Default)]
pub struct EventCoalescer {
    pending_geometry: HashMap<String, (WindowEventPayload, Instant)>,
    last_emitted: HashMap<String, WindowEventPayload>,
    window: Duration,
}

impl EventCoalescer {
    pub fn new() -> Self {
        Self { pending_geometry: HashMap::new(), last_emitted: HashMap::new(), window: Duration::from_millis(COALESCE_WINDOW_MS) }
    }

    fn dedupe_key(payload: &WindowEventPayload) -> String {
        format!(
            "{:?}|{}|{:?}|{}",
            payload.event,
            payload.window_id.as_deref().unwrap_or(""),
            payload.state,
            payload.revision
        )
    }

    /// Recebe um evento; retorna o payload a emitir agora, ou `None` quando
    /// o evento foi agrupado (geometria) ou descartado (duplicado).
    pub fn push(&mut self, payload: WindowEventPayload) -> Option<WindowEventPayload> {
        let key = Self::dedupe_key(&payload);
        if let Some(last) = self.last_emitted.get(&key) {
            if last == &payload {
                return None; // Evento idêntico ao último emitido.
            }
        }
        if payload.event == WindowEventKind::GeometryChanged {
            if let Some(window_id) = payload.window_id.clone() {
                self.pending_geometry.insert(window_id, (payload, Instant::now()));
                return None;
            }
        }
        self.last_emitted.insert(key, payload.clone());
        Some(payload)
    }

    /// Libera os eventos de geometria agrupados (o mais recente por janela).
    pub fn flush(&mut self) -> Vec<WindowEventPayload> {
        let now = Instant::now();
        let mut ready: Vec<(String, WindowEventPayload)> = Vec::new();
        self.pending_geometry.retain(|id, (payload, at)| {
            if now.duration_since(*at) >= self.window {
                ready.push((id.clone(), payload.clone()));
                false
            } else {
                true
            }
        });
        ready.sort_by_key(|(id, _)| id.clone());
        let mut out = Vec::new();
        for (id, payload) in ready {
            let key = Self::dedupe_key(&payload);
            self.last_emitted.insert(key, payload.clone());
            let _ = id;
            out.push(payload);
        }
        out
    }

    /// Libera tudo o que está pendente, sem esperar a janela.
    pub fn flush_all(&mut self) -> Vec<WindowEventPayload> {
        let mut out: Vec<WindowEventPayload> = self
            .pending_geometry
            .drain()
            .map(|(_, (payload, _))| payload)
            .collect();
        out.sort_by_key(|p| p.window_id.clone().unwrap_or_default());
        for payload in &out {
            let key = Self::dedupe_key(payload);
            self.last_emitted.insert(key, payload.clone());
        }
        out
    }

    /// Payloads emitidos mais recentemente, por chave de deduplicação
    /// (só testes: permite verificar o conteúdo dos eventos — ex.: se o
    /// `InventoryChanged` carrega o inventário canônico — sem `AppHandle`).
    #[cfg(test)]
    pub fn emitted(&self) -> Vec<WindowEventPayload> {
        self.last_emitted.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::window_types::{format_rfc3339, WindowTrackingState};

    fn payload(event: WindowEventKind, window_id: &str, revision: u64) -> WindowEventPayload {
        WindowEventPayload {
            event,
            revision,
            window_id: Some(window_id.to_string()),
            state: Some(WindowTrackingState::Tracking),
            window: None,
            windows: None,
            monitors: None,
            at: format_rfc3339(std::time::SystemTime::now()),
        }
    }

    #[test]
    fn duplicate_events_are_dropped() {
        let mut c = EventCoalescer::new();
        let p = payload(WindowEventKind::StateChanged, "w-1", 5);
        assert!(c.push(p.clone()).is_some());
        assert!(c.push(p).is_none());
    }

    #[test]
    fn geometry_bursts_are_grouped() {
        let mut c = EventCoalescer::new();
        for rev in 1..=10 {
            assert!(c.push(payload(WindowEventKind::GeometryChanged, "w-1", rev)).is_none());
        }
        // Dentro da janela, nada é emitido ainda.
        assert!(c.flush().is_empty());
        // Forçando a liberação: só o mais recente por janela sai.
        let flushed = c.flush_all();
        assert_eq!(flushed.len(), 1);
        assert_eq!(flushed[0].revision, 10);
    }

    #[test]
    fn different_windows_are_not_grouped_together() {
        let mut c = EventCoalescer::new();
        assert!(c.push(payload(WindowEventKind::GeometryChanged, "w-1", 1)).is_none());
        assert!(c.push(payload(WindowEventKind::GeometryChanged, "w-2", 1)).is_none());
        let flushed = c.flush_all();
        assert_eq!(flushed.len(), 2);
    }
}

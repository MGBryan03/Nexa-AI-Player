//! Window Registry — Fase 07 (item 12).
//!
//! Registro central com revisão de inventário, atualização atômica,
//! deduplicação e remoção de janelas encerradas. A geração interna resolve
//! a reutilização de HWND: quando o mesmo HWND reaparece com outro PID ou
//! outro início de processo, a janela antiga é substituída por uma nova
//! identidade (geração incrementada) — a seleção anterior é invalidada,
//! nunca reassociada.

use super::window_types::{WindowIdentity, WindowInfo};
use std::collections::HashMap;

/// Diferença entre dois inventários (para emissão de eventos).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistryDiff {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub changed: bool,
}

#[derive(Debug, Default)]
pub struct WindowRegistry {
    windows: HashMap<String, WindowInfo>,
    by_hwnd: HashMap<u64, String>,
    revision: u64,
}

impl WindowRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn len(&self) -> usize {
        self.windows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    pub fn get(&self, window_id: &str) -> Option<&WindowInfo> {
        self.windows.get(window_id)
    }

    pub fn get_by_hwnd(&self, hwnd: u64) -> Option<&WindowInfo> {
        self.by_hwnd.get(&hwnd).and_then(|id| self.windows.get(id))
    }

    /// Inventário ordenado por título (estável para a interface).
    pub fn snapshot(&self) -> Vec<WindowInfo> {
        let mut out: Vec<WindowInfo> = self.windows.values().cloned().collect();
        out.sort_by(|a, b| {
            a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.window_id.cmp(&b.window_id))
        });
        out
    }

    /// Substituição atômica do inventário.
    ///
    /// - Janela nova (HWND inédito): geração 0.
    /// - Mesmo HWND, mesmo PID e mesmo início de processo: mantém geração e
    ///   `window_id`; atualiza os demais campos.
    /// - Mesmo HWND, PID ou início de processo diferente: HWND reutilizado —
    ///   a entrada antiga é removida e uma nova é criada com geração +1.
    /// - HWND ausente na descoberta: removido (janela encerrada).
    pub fn replace_all(&mut self, discovered: Vec<WindowInfo>) -> RegistryDiff {
        let mut diff = RegistryDiff::default();
        let mut next: HashMap<String, WindowInfo> = HashMap::new();
        let mut next_by_hwnd: HashMap<u64, String> = HashMap::new();
        for mut info in discovered {
            match self.by_hwnd.get(&info.hwnd).and_then(|id| self.windows.get(id)) {
                Some(prev) if prev.pid == info.pid
                    && (prev.identity.process_start_time == 0
                        || info.identity.process_start_time == 0
                        || prev.identity.process_start_time == info.identity.process_start_time) =>
                {
                    // Mesma janela: preserva geração e identidade estável.
                    let generation = prev.identity.generation;
                    info.identity = WindowIdentity {
                        hwnd: info.hwnd,
                        pid: info.pid,
                        process_start_time: info.identity.process_start_time,
                        generation,
                    };
                    info.window_id = info.identity.window_id();
                    if *prev != info {
                        diff.updated.push(info.window_id.clone());
                    }
                    next_by_hwnd.insert(info.hwnd, info.window_id.clone());
                    next.insert(info.window_id.clone(), info);
                }
                Some(prev) => {
                    // HWND reutilizado: nova identidade, geração incrementada.
                    let generation = prev.identity.generation + 1;
                    diff.removed.push(prev.window_id.clone());
                    info.identity = WindowIdentity {
                        hwnd: info.hwnd,
                        pid: info.pid,
                        process_start_time: info.identity.process_start_time,
                        generation,
                    };
                    info.window_id = info.identity.window_id();
                    diff.added.push(info.window_id.clone());
                    next_by_hwnd.insert(info.hwnd, info.window_id.clone());
                    next.insert(info.window_id.clone(), info);
                }
                None => {
                    diff.added.push(info.window_id.clone());
                    next_by_hwnd.insert(info.hwnd, info.window_id.clone());
                    next.insert(info.window_id.clone(), info);
                }
            }
        }
        for id in self.windows.keys() {
            if !next.contains_key(id) && !diff.removed.contains(id) {
                diff.removed.push(id.clone());
            }
        }
        diff.changed = !diff.added.is_empty() || !diff.updated.is_empty() || !diff.removed.is_empty();
        if diff.changed {
            self.revision += 1;
        }
        self.windows = next;
        self.by_hwnd = next_by_hwnd;
        diff
    }

    pub fn clear(&mut self) {
        self.windows.clear();
        self.by_hwnd.clear();
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::window_discovery::RawWindow;

    fn info_for(raw: &RawWindow) -> WindowInfo {
        let identity = WindowIdentity {
            hwnd: raw.hwnd,
            pid: raw.pid,
            process_start_time: raw.process_start_time,
            generation: 0,
        };
        WindowInfo {
            window_id: identity.window_id(),
            hwnd: raw.hwnd,
            pid: raw.pid,
            title: raw.title.clone(),
            class_name: raw.class_name.clone(),
            process_name: raw.process_name.clone(),
            visible: raw.visible,
            minimized: raw.minimized,
            maximized: raw.maximized,
            focused: raw.focused,
            cloaked: raw.cloaked,
            window_bounds: super::super::window_types::Bounds::physical_screen(0, 0, 800, 600),
            client_bounds: super::super::window_types::Bounds::physical_client(0, 0, 800, 600),
            monitor_id: None,
            dpi: 96,
            scale_factor: 1.0,
            last_updated: "2026-12-07T00:00:00Z".to_string(),
            availability: super::super::window_types::WindowAvailability::Available,
            identity,
        }
    }

    #[test]
    fn replace_keeps_stable_id_for_same_window() {
        let mut reg = WindowRegistry::new();
        let raw = RawWindow::test_window(100, 111, "App");
        let first = reg.replace_all(vec![info_for(&raw)]);
        assert_eq!(first.added.len(), 1);
        let id = first.added[0].clone();
        let mut raw2 = RawWindow::test_window(100, 111, "App Renomeado");
        raw2.title = "App Renomeado".to_string();
        let second = reg.replace_all(vec![info_for(&raw2)]);
        assert!(second.added.is_empty());
        assert_eq!(second.updated, vec![id.clone()]);
        assert_eq!(reg.get(&id).unwrap().title, "App Renomeado");
    }

    #[test]
    fn reused_hwnd_gets_new_generation_and_old_id_removed() {
        let mut reg = WindowRegistry::new();
        reg.replace_all(vec![info_for(&RawWindow::test_window(100, 111, "App"))]);
        let mut other = RawWindow::test_window(100, 222, "Outro App");
        other.process_start_time = 2_000_000;
        let diff = reg.replace_all(vec![info_for(&other)]);
        assert_eq!(diff.removed.len(), 1);
        assert_eq!(diff.added.len(), 1);
        let new_id = &diff.added[0];
        assert!(new_id.ends_with("-1"));
        assert!(reg.get(new_id).is_some());
    }

    #[test]
    fn closed_window_is_removed() {
        let mut reg = WindowRegistry::new();
        reg.replace_all(vec![info_for(&RawWindow::test_window(100, 111, "App"))]);
        let diff = reg.replace_all(vec![]);
        assert_eq!(diff.removed.len(), 1);
        assert!(reg.is_empty());
    }
}

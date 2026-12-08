//! Window Registry — Fase 07 (item 12), revisão Fase 07.1 (itens 6 e 12).
//!
//! Registro central com revisão de inventário, atualização atômica,
//! deduplicação e remoção de janelas encerradas. A geração interna resolve
//! a reutilização de HWND: quando o mesmo HWND reaparece com outro PID ou
//! outro início de processo, a janela antiga é substituída por uma nova
//! identidade (geração incrementada) — a seleção anterior é invalidada,
//! nunca reassociada.
//!
//! Fase 07.1:
//! - **Tombstones (item 6):** identidades removidas são retidas em uma
//!   lista limitada (64 entradas) independente das entradas atuais do
//!   inventário. Se uma janela removida reaparece — mesmo com HWND, PID e
//!   início de processo idênticos (HWND reutilizado pelo mesmo processo) —
//!   ela recebe uma geração nova, de modo que a seleção anterior
//!   (geração antiga) é invalidada. A geração é controlada pelo registro
//!   de remoções, não copiada da identidade anterior.
//! - **Deduplicação semântica (item 12):** a comparação entre inventários
//!   ignora `last_updated` (metadado temporal). Só posição, dimensões,
//!   título, monitor, DPI, disponibilidade e identidade geram diferença;
//!   uma nova consulta sem mudança efetiva não aumenta a revisão.
//!
//! Fase 07.2 (item 6): os tombstones continuam limitados a 64, mas a
//! unicidade das gerações não depende mais só deles — um contador
//! monotônico global (`next_generation`) nunca reutiliza uma geração
//! durante a sessão, nem quando o tombstone já foi evictado.

use super::window_types::{WindowIdentity, WindowInfo};
use std::collections::{HashMap, VecDeque};

/// Número máximo de identidades removidas retidas (tombstones).
pub const MAX_TOMBSTONES: usize = 64;

/// Diferença entre dois inventários (para emissão de eventos).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistryDiff {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub changed: bool,
}

/// Identidade removida do inventário (tombstone).
///
/// Retida por tempo limitado para que um HWND reutilizado — inclusive pelo
/// mesmo processo — nunca seja confundido com a janela anterior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedIdentity {
    pub hwnd: u64,
    pub pid: u32,
    pub process_start_time: u64,
    pub generation: u32,
}

#[derive(Debug, Default)]
pub struct WindowRegistry {
    windows: HashMap<String, WindowInfo>,
    by_hwnd: HashMap<u64, String>,
    revision: u64,
    removed: VecDeque<RemovedIdentity>,
    /// Contador monotônico global de gerações (Fase 07.2, item 6): começa
    /// em 0 e nunca é reutilizado durante a sessão — nem quando os
    /// tombstones (limitados a 64) já evictaram a identidade removida.
    /// `update_one` e `clear` não alteram o contador.
    next_generation: u32,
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

    /// Compara duas janelas ignorando metadados temporais (`last_updated`).
    ///
    /// Só posição, dimensões, título, classe, processo, visibilidade,
    /// estado, foco, cloaking, monitor, DPI, disponibilidade e identidade
    /// contam como mudança efetiva (item 12).
    pub fn same_semantic(a: &WindowInfo, b: &WindowInfo) -> bool {
        a.window_id == b.window_id
            && a.hwnd == b.hwnd
            && a.pid == b.pid
            && a.title == b.title
            && a.class_name == b.class_name
            && a.process_name == b.process_name
            && a.visible == b.visible
            && a.minimized == b.minimized
            && a.maximized == b.maximized
            && a.focused == b.focused
            && a.cloaked == b.cloaked
            && a.window_bounds == b.window_bounds
            && a.client_bounds == b.client_bounds
            && a.monitor_id == b.monitor_id
            && a.dpi == b.dpi
            && (a.scale_factor - b.scale_factor).abs() < f64::EPSILON
            && a.availability == b.availability
            && a.identity == b.identity
    }

    fn record_removed(&mut self, info: &WindowInfo) {
        // Uma entrada por HWND: substitui o tombstone anterior do mesmo HWND.
        self.removed.retain(|r| r.hwnd != info.hwnd);
        self.removed.push_back(RemovedIdentity {
            hwnd: info.hwnd,
            pid: info.pid,
            process_start_time: info.identity.process_start_time,
            generation: info.identity.generation,
        });
        while self.removed.len() > MAX_TOMBSTONES {
            self.removed.pop_front();
        }
    }

    /// Próxima geração inédita (Fase 07.2, item 6): consome o contador
    /// monotônico global. A saturação em `u32::MAX` é inalcançável na
    /// prática (4 bilhões de janelas numa sessão); o `saturating_add`
    /// existe só para nunca entrar em pânico por overflow em debug.
    fn take_next_generation(&mut self) -> u32 {
        let generation = self.next_generation;
        self.next_generation = self.next_generation.saturating_add(1);
        generation
    }

    /// Substituição atômica do inventário.
    ///
    /// - Janela nova (HWND inédito): geração do contador monotônico
    ///   (`next_generation`) — salvo se existir um tombstone desse HWND,
    ///   caso em que o tombstone é consumido, mas a geração CONTINUA
    ///   vindo do contador, nunca do tombstone (Fase 07.2, item 6).
    /// - Mesmo HWND, mesmo PID e mesmo início de processo (ambos conhecidos):
    ///   mantém geração e `window_id`; atualiza os demais campos. O
    ///   contador não é consumido.
    /// - Mesmo HWND, PID ou início de processo diferente, ou início
    ///   desconhecido: HWND reutilizado — a entrada antiga é removida e
    ///   uma nova é criada com a próxima geração do contador monotônico.
    /// - HWND ausente na descoberta: removido (janela encerrada) e a
    ///   identidade é retida como tombstone.
    ///
    /// A comparação usa `same_semantic`: `last_updated` sozinho não gera
    /// diferença nem aumenta a revisão (item 12).
    pub fn replace_all(&mut self, discovered: Vec<WindowInfo>) -> RegistryDiff {
        let mut diff = RegistryDiff::default();
        let mut next: HashMap<String, WindowInfo> = HashMap::new();
        let mut next_by_hwnd: HashMap<u64, String> = HashMap::new();
        for mut info in discovered {
            // Clona a entrada anterior: a decisão abaixo pode registrar um
            // tombstone (empréstimo mutável do registro).
            let prev = self.by_hwnd.get(&info.hwnd).and_then(|id| self.windows.get(id)).cloned();
            match prev {
                Some(prev) if prev.pid == info.pid
                    && prev.identity.process_start_time != 0
                    && info.identity.process_start_time != 0
                    && prev.identity.process_start_time == info.identity.process_start_time =>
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
                    if !Self::same_semantic(&prev, &info) {
                        diff.updated.push(info.window_id.clone());
                    }
                    next_by_hwnd.insert(info.hwnd, info.window_id.clone());
                    next.insert(info.window_id.clone(), info);
                }
                Some(prev) => {
                    // HWND reutilizado: nova identidade, próxima geração
                    // do contador monotônico (nunca `geração anterior + 1`
                    // — o contador é a única fonte de gerações novas).
                    let generation = self.take_next_generation();
                    self.record_removed(&prev);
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
                    // HWND novo para o inventário atual: um tombstone, se
                    // existir, é consumido — mas a geração vem do contador
                    // monotônico, nunca do tombstone (Fase 07.2, item 6):
                    // com mais de 64 remoções o tombstone já pode ter sido
                    // evictado, e a geração antiga não pode voltar.
                    if self.removed.iter().any(|r| r.hwnd == info.hwnd) {
                        self.removed.retain(|r| r.hwnd != info.hwnd);
                    }
                    let generation = self.take_next_generation();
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
            }
        }
        let gone: Vec<String> = self
            .windows
            .keys()
            .filter(|id| !next.contains_key(*id) && !diff.removed.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            if let Some(info) = self.windows.get(&id) {
                let info = info.clone();
                self.record_removed(&info);
            }
            diff.removed.push(id);
        }
        diff.changed = !diff.added.is_empty() || !diff.updated.is_empty() || !diff.removed.is_empty();
        if diff.changed {
            self.revision += 1;
        }
        self.windows = next;
        self.by_hwnd = next_by_hwnd;
        diff
    }

    /// Atualiza uma única janela já registrada (item 5: atualização da
    /// janela selecionada por releitura nativa, sem enumeração completa).
    ///
    /// A busca é por HWND — a releitura nativa traz geração 0 e o registro
    /// é quem detém a geração real. Preserva a identidade/generação
    /// registrada e atualiza geometria, título, monitor, DPI e
    /// disponibilidade. Retorna `Some(true)` quando houve mudança semântica
    /// (e a revisão foi incrementada), `Some(false)` quando nada relevante
    /// mudou e `None` quando a janela não está no inventário.
    pub fn update_one(&mut self, mut info: WindowInfo) -> Option<bool> {
        let id = self.by_hwnd.get(&info.hwnd)?.clone();
        let prev = self.windows.get(&id)?.clone();
        info.identity = prev.identity.clone();
        info.window_id = prev.window_id.clone();
        if Self::same_semantic(&prev, &info) {
            return Some(false);
        }
        self.windows.insert(info.window_id.clone(), info);
        self.revision += 1;
        Some(true)
    }

    pub fn clear(&mut self) {
        // `clear` registra tombstones, mas NÃO altera o contador
        // monotônico de gerações (Fase 07.2, item 6): uma janela recriada
        // depois de um `clear` nunca volta a uma geração antiga.
        let infos: Vec<WindowInfo> = self.windows.values().cloned().collect();
        for info in &infos {
            self.record_removed(info);
        }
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

    #[test]
    fn removed_window_recreated_by_same_process_gets_new_generation() {
        // Fase 07.1 (item 6): a janela é encerrada e recriada pelo mesmo
        // processo (mesmo HWND, PID e início de processo). O tombstone
        // garante uma geração nova — a identidade antiga não é reutilizada.
        let mut reg = WindowRegistry::new();
        reg.replace_all(vec![info_for(&RawWindow::test_window(100, 111, "App"))]);
        let removed = reg.replace_all(vec![]);
        assert_eq!(removed.removed.len(), 1);
        let diff = reg.replace_all(vec![info_for(&RawWindow::test_window(100, 111, "App"))]);
        assert_eq!(diff.added.len(), 1);
        assert!(diff.added[0].ends_with("-1"));
        assert!(reg.get("w-100-111-0").is_none());
        assert!(reg.get("w-100-111-1").is_some());
    }

    #[test]
    fn requery_without_semantic_change_keeps_revision() {
        // Fase 07.1 (item 12): só `last_updated` muda — sem diferença e
        // sem aumento de revisão.
        let mut reg = WindowRegistry::new();
        reg.replace_all(vec![info_for(&RawWindow::test_window(100, 111, "App"))]);
        let revision = reg.revision();
        let mut second = info_for(&RawWindow::test_window(100, 111, "App"));
        second.last_updated = "2026-12-07T00:00:05Z".to_string();
        let diff = reg.replace_all(vec![second]);
        assert!(!diff.changed);
        assert!(diff.added.is_empty() && diff.updated.is_empty() && diff.removed.is_empty());
        assert_eq!(reg.revision(), revision);
    }

    #[test]
    fn update_one_refreshes_geometry_without_new_id() {
        let mut reg = WindowRegistry::new();
        reg.replace_all(vec![info_for(&RawWindow::test_window(100, 111, "App"))]);
        let revision = reg.revision();
        let mut moved = info_for(&RawWindow::test_window(100, 111, "App"));
        moved.window_bounds =
            super::super::window_types::Bounds::physical_screen(300, 200, 800, 600);
        let changed = reg.update_one(moved).expect("presente");
        assert!(changed);
        assert_eq!(reg.revision(), revision + 1);
        let w = reg.get("w-100-111-0").unwrap();
        assert_eq!((w.window_bounds.x, w.window_bounds.y), (300, 200));
        // Segunda atualização idêntica não aumenta a revisão.
        let mut same = info_for(&RawWindow::test_window(100, 111, "App"));
        same.window_bounds =
            super::super::window_types::Bounds::physical_screen(300, 200, 800, 600);
        assert_eq!(reg.update_one(same), Some(false));
        assert_eq!(reg.revision(), revision + 1);
    }

    #[test]
    fn update_one_returns_none_for_unknown_window() {
        let mut reg = WindowRegistry::new();
        assert_eq!(reg.update_one(info_for(&RawWindow::test_window(100, 111, "App"))), None);
    }

    #[test]
    fn generation_never_reused_after_tombstone_eviction() {
        // Fase 07.2 (item 6): mais de 64 remoções evictam os tombstones —
        // o contador monotônico impede que a geração 0 seja reutilizada.
        let mut reg = WindowRegistry::new();
        for i in 0..(MAX_TOMBSTONES + 1) {
            let raw = RawWindow::test_window(1000 + i as u64, 111, "App");
            reg.replace_all(vec![info_for(&raw)]);
            reg.replace_all(vec![]);
        }
        let diff = reg.replace_all(vec![info_for(&RawWindow::test_window(1000, 111, "App"))]);
        assert_eq!(diff.added.len(), 1);
        let new_id = &diff.added[0];
        assert!(!new_id.ends_with("-0"), "geração reutilizada após evicção de tombstone: {new_id}");
        assert!(reg.get("w-1000-111-0").is_none());
    }

    #[test]
    fn update_one_and_clear_do_not_consume_generations() {
        // Fase 07.2 (item 6): `update_one` e `clear` não alteram o contador.
        let mut reg = WindowRegistry::new();
        reg.replace_all(vec![info_for(&RawWindow::test_window(100, 111, "App"))]);
        let mut moved = info_for(&RawWindow::test_window(100, 111, "App"));
        moved.window_bounds =
            super::super::window_types::Bounds::physical_screen(300, 200, 800, 600);
        assert_eq!(reg.update_one(moved), Some(true));
        reg.clear();
        let diff = reg.replace_all(vec![info_for(&RawWindow::test_window(200, 222, "Outra"))]);
        assert_eq!(diff.added.len(), 1);
        // A primeira janela consumiu a geração 0; a próxima é 1 — o
        // `update_one` e o `clear` não consumiram gerações no meio.
        assert!(diff.added[0].ends_with("-1"));
    }
}

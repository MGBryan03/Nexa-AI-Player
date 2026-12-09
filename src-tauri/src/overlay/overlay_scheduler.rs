//! Agendamento das atualizações — Fase 09 (§16).
//!
//! Frequências MÁXIMAS por perfil (tetos, não obrigações): Minimal 1 Hz,
//! Low 2 Hz, Balanced 4 Hz, High 5 Hz, Extreme até 10 Hz. Sem busy loop,
//! sem polling por componente, sem retransmitir snapshots idênticos, sem
//! filas ilimitadas e sem atualizar enquanto oculto (§16). Quando vários
//! snapshots forem produzidos antes de a interface utilizá-los, preserva-se
//! o mais recente (fila de UM slot).
//!
//! Alterações de autorização, ocultação, encerramento e geometria são
//! tratadas por eventos, independentemente deste agendamento (§16).

use super::overlay_types::{OverlaySnapshot, MAX_UPDATE_HZ_EXTREME};
use crate::capture::capture_types::CaptureProfile;
use std::time::{Duration, Instant};

/// Frequência máxima de atualização do overlay por perfil (§16).
pub fn max_hz_for_profile(profile: CaptureProfile) -> f64 {
    match profile {
        CaptureProfile::Minimal => 1.0,
        CaptureProfile::Low => 2.0,
        CaptureProfile::Balanced => 4.0,
        CaptureProfile::High => 5.0,
        CaptureProfile::Extreme => MAX_UPDATE_HZ_EXTREME,
        // Custom: dentro do orçamento — teto conservador de 2 Hz até que
        // o perfil efetivo informe outro valor.
        CaptureProfile::Custom => 2.0,
    }
}

/// Agendador com coalescência: no máximo UM snapshot pendente (o mais
/// recente); snapshots idênticos ao último emitido nunca são
/// retransmitidos.
#[derive(Debug)]
pub struct OverlayScheduler {
    /// Último snapshot emitido (para deduplicação).
    last_emitted: Option<OverlaySnapshot>,
    /// Slot único de pendência: sempre o snapshot mais recente.
    pending: Option<OverlaySnapshot>,
    last_emit_at: Option<Instant>,
    pub emitted: u64,
    pub coalesced: u64,
}

impl Default for OverlayScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayScheduler {
    pub fn new() -> Self {
        Self { last_emitted: None, pending: None, last_emit_at: None, emitted: 0, coalesced: 0 }
    }

    /// Intervalo mínimo entre emissões para a frequência dada.
    pub fn interval_for_hz(hz: f64) -> Duration {
        if hz <= 0.0 {
            return Duration::from_secs(u64::MAX);
        }
        Duration::from_secs_f64(1.0 / hz)
    }

    /// Oferece um snapshot: se for idêntico ao último emitido, é
    /// coalescido (contado, não enfileirado); senão, substitui o
    /// pendente — preserva-se sempre o mais recente (§16).
    pub fn offer(&mut self, snapshot: OverlaySnapshot) {
        if self.last_emitted.as_ref() == Some(&snapshot) {
            self.coalesced += 1;
            return;
        }
        // Um pendente idêntico ao novo também é coalescência, não fila.
        if self.pending.as_ref() == Some(&snapshot) {
            self.coalesced += 1;
            return;
        }
        self.pending = Some(snapshot);
    }

    /// Devolve o snapshot pendente quando o intervalo venceu. `visible`
    /// falso = sem atualizações enquanto oculto (§16, §18).
    pub fn take_due(&mut self, now: Instant, max_hz: f64, visible: bool) -> Option<OverlaySnapshot> {
        if !visible || max_hz <= 0.0 {
            return None;
        }
        let pending = self.pending.take()?;
        if let Some(last) = self.last_emit_at {
            if now.duration_since(last) < Self::interval_for_hz(max_hz) {
                // Ainda não venceu: devolve o pendente ao slot (é o mais
                // recente; nada se perde).
                self.pending = Some(pending);
                return None;
            }
        }
        self.last_emit_at = Some(now);
        self.last_emitted = Some(pending.clone());
        self.emitted += 1;
        Some(pending)
    }

    /// Frequência efetiva: o menor entre o teto do perfil, o teto de
    /// configuração do usuário e o teto da política de recursos.
    pub fn effective_hz(
        profile: CaptureProfile,
        user_cap_hz: Option<f64>,
        policy_cap_hz: Option<f64>,
    ) -> f64 {
        let mut hz = max_hz_for_profile(profile);
        if let Some(cap) = user_cap_hz {
            hz = hz.min(cap);
        }
        if let Some(cap) = policy_cap_hz {
            hz = hz.min(cap);
        }
        hz.max(0.0)
    }

    pub fn pending_is_some(&self) -> bool {
        self.pending.is_some()
    }

    pub fn reset(&mut self) {
        self.pending = None;
        self.last_emitted = None;
        self.last_emit_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::capture_types::CaptureProfile;

    fn snapshot(seq: u64) -> OverlaySnapshot {
        OverlaySnapshot {
            session_id: "ovl-1".to_string(),
            generation: 1,
            sequence: seq,
            timestamp: "2026-12-09T00:00:00Z".to_string(),
            source_status: crate::overlay::overlay_types::OverlaySourceStatus::Available,
            capture_state: "Capturing".to_string(),
            resource_pressure: "NORMAL".to_string(),
            hardware: Default::default(),
            capture: Default::default(),
            freshness: crate::overlay::overlay_types::DataFreshness {
                telemetry_available: true,
                capture_frame_age_ms: Some(10),
                stale: false,
            },
            warnings: vec![],
            effective_update_hz: 2.0,
        }
    }

    #[test]
    fn max_rates_match_section_16() {
        assert_eq!(max_hz_for_profile(CaptureProfile::Minimal), 1.0);
        assert_eq!(max_hz_for_profile(CaptureProfile::Low), 2.0);
        assert_eq!(max_hz_for_profile(CaptureProfile::Balanced), 4.0);
        assert_eq!(max_hz_for_profile(CaptureProfile::High), 5.0);
        assert_eq!(max_hz_for_profile(CaptureProfile::Extreme), 10.0);
    }

    #[test]
    fn identical_snapshots_are_coalesced_not_retransmitted() {
        let mut sched = OverlayScheduler::new();
        let now = Instant::now();
        sched.offer(snapshot(1));
        let first = sched.take_due(now, 10.0, true).expect("primeiro emite");
        assert_eq!(first.sequence, 1);
        // O mesmo snapshot de novo: coalescido, nunca reemitido.
        sched.offer(snapshot(1));
        assert_eq!(sched.coalesced, 1);
        assert!(!sched.pending_is_some());
        assert!(sched.take_due(now, 10.0, true).is_none());
    }

    #[test]
    fn queue_keeps_only_the_latest_snapshot() {
        let mut sched = OverlayScheduler::new();
        sched.offer(snapshot(1));
        sched.offer(snapshot(2));
        sched.offer(snapshot(3));
        let now = Instant::now();
        let out = sched.take_due(now, 10.0, true).expect("emite o mais recente");
        assert_eq!(out.sequence, 3);
        assert!(!sched.pending_is_some(), "fila de um slot: nada acumulado");
    }

    #[test]
    fn hidden_overlay_gets_no_updates() {
        let mut sched = OverlayScheduler::new();
        sched.offer(snapshot(1));
        assert!(sched.take_due(Instant::now(), 10.0, false).is_none());
        assert!(sched.pending_is_some(), "o pendente é preservado, não descartado");
    }

    #[test]
    fn rate_limit_holds_until_interval_elapses() {
        let mut sched = OverlayScheduler::new();
        let start = Instant::now();
        sched.offer(snapshot(1));
        assert!(sched.take_due(start, 1.0, true).is_some());
        sched.offer(snapshot(2));
        // 1 Hz: antes de 1 s, nada.
        assert!(sched.take_due(start + Duration::from_millis(100), 1.0, true).is_none());
        assert!(sched.take_due(start + Duration::from_millis(1100), 1.0, true).is_some());
    }

    #[test]
    fn effective_hz_takes_the_minimum_cap() {
        assert_eq!(
            OverlayScheduler::effective_hz(CaptureProfile::Balanced, Some(2.0), Some(1.0)),
            1.0
        );
        assert_eq!(OverlayScheduler::effective_hz(CaptureProfile::Extreme, None, None), 10.0);
    }
}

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
    /// Instante da PRIMEIRA emissão (Fase 09.2, §11): a taxa observada
    /// é `emitted / tempo desde a primeira emissão`.
    first_emit_at: Option<Instant>,
    pub emitted: u64,
    pub coalesced: u64,
}

impl Default for OverlayScheduler {
    fn default() -> Self {
        Self::new()
    }
}

/// Comparação SEMÂNTICA de snapshots (§16.2, Fase 09.1).
///
/// Dois snapshots com os mesmos indicadores são iguais, mesmo com
/// `sequence` e `timestamp` diferentes — esses campos são metadados de
/// ordenação e mudam a cada construção. Comparar o snapshot completo
/// (incluindo sequência/timestamp) fazia indicadores idênticos parecerem
/// diferentes e anulava a deduplicação.
pub fn snapshots_semantically_equal(a: &OverlaySnapshot, b: &OverlaySnapshot) -> bool {
    a.session_id == b.session_id
        && a.generation == b.generation
        && a.source_status == b.source_status
        && a.capture_state == b.capture_state
        && a.resource_pressure == b.resource_pressure
        && a.hardware == b.hardware
        && a.capture == b.capture
        && a.freshness == b.freshness
        && a.warnings == b.warnings
        && a.effective_update_hz == b.effective_update_hz
}

impl OverlayScheduler {
    pub fn new() -> Self {
        Self { last_emitted: None, pending: None, last_emit_at: None, first_emit_at: None, emitted: 0, coalesced: 0 }
    }

    /// Taxa de atualização OBSERVADA (Fase 09.2, §11): snapshots
    /// emitidos divididos pelo tempo decorrido desde a primeira emissão.
    /// `0.0` com menos de duas emissões — uma taxa precisa de um
    /// intervalo entre duas emissões; um único ponto não mede taxa.
    /// A frequência configurada (teto) NÃO é a frequência observada: a
    /// dedução semântica pode emitir menos.
    pub fn observed_hz(&self, now: Instant) -> f64 {
        if self.emitted < 2 {
            return 0.0;
        }
        let Some(first) = self.first_emit_at else {
            return 0.0;
        };
        let elapsed = now.duration_since(first).as_secs_f64();
        if elapsed <= 0.0 {
            return 0.0;
        }
        self.emitted as f64 / elapsed
    }

    /// Intervalo mínimo entre emissões para a frequência dada.
    pub fn interval_for_hz(hz: f64) -> Duration {
        if hz <= 0.0 {
            return Duration::from_secs(u64::MAX);
        }
        Duration::from_secs_f64(1.0 / hz)
    }

    /// A emissão está prevista agora (§16.1)? Sem snapshot pendente e
    /// sem construir nada, o manager decide se vale a pena construir
    /// um: só constrói quando a emissão está prevista (intervalo vencido
    /// desde a última emissão/verificação). `visible` falso = sem
    /// atualizações enquanto oculto (§16, §18).
    pub fn emission_due(&self, now: Instant, max_hz: f64, visible: bool) -> bool {
        if !visible || max_hz <= 0.0 {
            return false;
        }
        match self.last_emit_at {
            None => true,
            Some(last) => now.duration_since(last) >= Self::interval_for_hz(max_hz),
        }
    }

    /// Oferece um snapshot: se for semanticamente idêntico ao último
    /// emitido, é coalescido (contado, não enfileirado); senão,
    /// substitui o pendente — preserva-se sempre o mais recente (§16).
    /// Devolve `true` quando o snapshot foi enfileirado (há algo novo)
    /// e `false` quando foi coalescido.
    pub fn offer(&mut self, snapshot: OverlaySnapshot) -> bool {
        if let Some(last) = &self.last_emitted {
            if snapshots_semantically_equal(last, &snapshot) {
                self.coalesced += 1;
                return false;
            }
        }
        // Um pendente semanticamente idêntico ao novo também é
        // coalescência, não fila.
        if let Some(pending) = &self.pending {
            if snapshots_semantically_equal(pending, &snapshot) {
                self.coalesced += 1;
                return false;
            }
        }
        self.pending = Some(snapshot);
        true
    }

    /// Registra uma verificação sem emissão (§16.1): um snapshot
    /// construído quando a emissão estava prevista, mas coalescido por
    /// ser semanticamente idêntico ao último emitido, prova que os dados
    /// exibidos continuam atuais — a próxima verificação espera o
    /// intervalo completo, em vez de reconstruir a cada tick de 50 ms.
    /// Não conta como emissão (`emitted` não muda) nem altera o último
    /// snapshot emitido.
    pub fn mark_checked(&mut self, now: Instant) {
        self.last_emit_at = Some(now);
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
        if self.first_emit_at.is_none() {
            self.first_emit_at = Some(now);
        }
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
        self.first_emit_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::capture_types::CaptureProfile;

    fn snapshot(seq: u64) -> OverlaySnapshot {
        snapshot_with_cpu(seq, 10.0)
    }

    /// Snapshots com o mesmo `cpu_percent` são semanticamente idênticos
    /// (só sequência/timestamp mudam); com `cpu_percent` diferente, são
    /// indicadores diferentes.
    fn snapshot_with_cpu(seq: u64, cpu_percent: f64) -> OverlaySnapshot {
        OverlaySnapshot {
            session_id: "ovl-1".to_string(),
            generation: 1,
            sequence: seq,
            timestamp: format!("2026-12-09T00:00:{seq:02}Z"),
            source_status: crate::overlay::overlay_types::OverlaySourceStatus::Available,
            capture_state: Some("Capturing".to_string()),
            resource_pressure: "NORMAL".to_string(),
            hardware: crate::overlay::overlay_types::HardwareMetricsSnapshot {
                cpu_percent: Some(cpu_percent),
                ..Default::default()
            },
            capture: Default::default(),
            freshness: crate::overlay::overlay_types::DataFreshness {
                telemetry_available: true,
                capture_frame_age_ms: Some(10),
                stale: false,
                hardware: crate::overlay::overlay_types::MetricFreshness::fresh("mock", None),
                capture: crate::overlay::overlay_types::MetricFreshness::fresh("mock", Some(10)),
                resource: crate::overlay::overlay_types::MetricFreshness::fresh("mock", None),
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
    fn semantic_dedup_ignores_sequence_and_timestamp() {
        // §16.2 / §20: mesmos indicadores, sequência e timestamp
        // diferentes → UM snapshot só. Não basta o contador de
        // coalescência: a prova é que nada é emitido de novo.
        let mut sched = OverlayScheduler::new();
        let now = Instant::now();
        assert!(sched.offer(snapshot_with_cpu(1, 10.0)));
        let first = sched.take_due(now, 10.0, true).expect("primeiro emite");
        assert_eq!(first.sequence, 1);
        // Indicadores idênticos, sequência 2 e timestamp diferente.
        assert!(!sched.offer(snapshot_with_cpu(2, 10.0)), "semanticamente idêntico: coalescido");
        assert_eq!(sched.coalesced, 1);
        assert!(!sched.pending_is_some());
        assert!(sched.take_due(now, 10.0, true).is_none(), "nada a reemitir");
        // Indicador real mudou (CPU 10% → 25%): emite de novo.
        assert!(sched.offer(snapshot_with_cpu(3, 25.0)));
        let second = sched
            .take_due(now + Duration::from_millis(150), 10.0, true)
            .expect("indicador novo emite");
        assert_eq!(second.sequence, 3);
        assert_eq!(second.hardware.cpu_percent, Some(25.0));
    }

    #[test]
    fn emission_due_gates_builds_at_the_rate_limit() {
        // §16.1 / §20 (limite de 2 Hz): antes do intervalo, a emissão
        // não está prevista — o manager não deve construir snapshot.
        let mut sched = OverlayScheduler::new();
        let start = Instant::now();
        assert!(sched.emission_due(start, 2.0, true), "primeira emissão imediata");
        sched.offer(snapshot_with_cpu(1, 10.0));
        assert!(sched.take_due(start, 2.0, true).is_some());
        assert!(!sched.emission_due(start + Duration::from_millis(100), 2.0, true));
        assert!(!sched.emission_due(start + Duration::from_millis(499), 2.0, true));
        assert!(sched.emission_due(start + Duration::from_millis(500), 2.0, true));
        assert!(!sched.emission_due(start, 2.0, false), "oculto: sem emissão");
        assert!(!sched.emission_due(start, 0.0, true), "0 Hz: sem emissão");
        // Verificação sem emissão (coalescido) adia a próxima
        // construção pelo intervalo — sem reconstruir a cada tick.
        sched.mark_checked(start + Duration::from_millis(500));
        assert!(!sched.emission_due(start + Duration::from_millis(600), 2.0, true));
        assert!(sched.emission_due(start + Duration::from_millis(1000), 2.0, true));
    }

    #[test]
    fn queue_keeps_only_the_latest_snapshot() {
        let mut sched = OverlayScheduler::new();
        sched.offer(snapshot_with_cpu(1, 10.0));
        sched.offer(snapshot_with_cpu(2, 20.0));
        sched.offer(snapshot_with_cpu(3, 30.0));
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
        sched.offer(snapshot_with_cpu(1, 10.0));
        assert!(sched.take_due(start, 1.0, true).is_some());
        sched.offer(snapshot_with_cpu(2, 20.0));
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

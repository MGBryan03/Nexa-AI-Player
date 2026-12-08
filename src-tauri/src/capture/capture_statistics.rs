//! Capture Statistics Engine — Fase 08 (item 18).
//!
//! Métricas REAIS, diferenciando produção, processamento e apresentação:
//! Capture FPS, Processing FPS, Preview FPS, Dropped Frames, Invalid
//! Frames, Capture Latency, Processing Latency, Frame Age, Buffer Usage,
//! Allocated Memory, Session Uptime e Reconfigurations.
//!
//! Fase 08.1 (item 13): os nomes agora correspondem ao medido —
//! `capture_fps` conta quadros RECEBIDOS do provedor (produção
//! observável), `processing_fps` conta quadros PROCESSADOS (validados e
//! reduzidos), `preview_fps` conta prévias SERVIDAS e `presented_frames`
//! conta prévias APRESENTADAS (confirmadas pelo frontend). A latência de
//! captura (produção nativa → recebimento) NÃO é observável — o WGC não
//! expõe o timestamp de produção — e permanece `None`; a latência
//! observável da transferência GPU→CPU é `transfer_latency_ms` (duração
//! da chamada ao provedor). Métrica não observável permanece indisponível
//! (não zero).
//!
//! Pontos de medição: T0 produção nativa (não observável), T1 recebimento
//! (retorno de `try_next_frame`), T2 transferência GPU→CPU concluída
//! (mesma chamada), T3 processamento concluído, T4 apresentação no canvas
//! (confirmada pelo frontend via `capture_note_preview_presented`).
//!
//! Fase 08.3 (item 13): T4 mede o DESENHO confirmado no canvas — NÃO a
//! apresentação física efetiva pelo compositor do Windows, que o sistema
//! não consegue medir (não há callback do compositor). Nenhuma métrica
//! deste motor afirma precisão sobre a apresentação física: onde ela
//! seria necessária, o valor é a ausência da métrica, nunca um número.
//! Uma confirmação só é contabilizada quando corresponde a um quadro
//! EFETIVAMENTE SERVIDO na sessão atual e ainda não contabilizado
//! (deduplicação por sequência; confirmações repetidas, atrasadas, de
//! sessão anterior ou de quadro nunca servido são descartadas).

use super::capture_types::{CaptureStatistics, STATS_WINDOW_MS};
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

/// Resultado da validação de uma confirmação de prévia (Fase 08.3,
/// item 13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentedConfirmation {
    /// Quadro servido e ainda não contabilizado: `presented_frames` + 1.
    Counted,
    /// O mesmo quadro já havia sido confirmado: descartado, sem contar.
    Duplicate,
    /// O quadro nunca foi servido (sequência desconhecida ou já
    /// expirada da janela de deduplicação): descartado, sem contar.
    NotServed,
}

/// Motor de estatísticas com janelas temporais limitadas.
#[derive(Debug)]
pub struct CaptureStatisticsEngine {
    /// Quadros RECEBIDOS do provedor (produção observável — T1).
    received_times: VecDeque<Instant>,
    processing_times: VecDeque<Instant>,
    preview_times: VecDeque<Instant>,
    /// Latências da chamada ao provedor (GPU→CPU, T1→T2).
    transfer_latencies_ms: VecDeque<(Instant, f64)>,
    processing_latencies_ms: VecDeque<(Instant, f64)>,
    dropped: u64,
    invalid: u64,
    received: u64,
    presented: u64,
    /// Sequências de prévia EFETIVAMENTE SERVIDAS ao frontend
    /// (`take_preview`) nesta sessão — só estas podem ser confirmadas
    /// (Fase 08.3, item 13). Janela limitada (ver `note_preview_served`).
    served_sequences: HashSet<u64>,
    /// Sequências já confirmadas como apresentadas (deduplicação).
    presented_sequences: HashSet<u64>,
    reconfigurations: u64,
    session_started_at: Option<Instant>,
    last_frame_at: Option<Instant>,
    buffer_usage: u32,
    buffer_capacity: u32,
    allocated_bytes: u64,
}

impl CaptureStatisticsEngine {
    pub fn new(buffer_capacity: u32) -> Self {
        Self {
            received_times: VecDeque::new(),
            processing_times: VecDeque::new(),
            preview_times: VecDeque::new(),
            transfer_latencies_ms: VecDeque::new(),
            processing_latencies_ms: VecDeque::new(),
            dropped: 0,
            invalid: 0,
            received: 0,
            presented: 0,
            served_sequences: HashSet::new(),
            presented_sequences: HashSet::new(),
            reconfigurations: 0,
            session_started_at: None,
            last_frame_at: None,
            buffer_usage: 0,
            buffer_capacity,
            allocated_bytes: 0,
        }
    }

    pub fn set_session_start(&mut self, at: Instant) {
        self.session_started_at = Some(at);
    }

    pub fn set_buffer(&mut self, usage: u32, capacity: u32, allocated_bytes: u64) {
        self.buffer_usage = usage;
        self.buffer_capacity = capacity;
        self.allocated_bytes = allocated_bytes;
    }

    /// Quadro RECEBIDO do provedor (T1). A latência de transferência é a
    /// duração da chamada ao provedor (GPU→CPU, T1→T2). A latência de
    /// captura (T0→T1) não é observável e NÃO é registrada aqui.
    pub fn record_received(&mut self, at: Instant, transfer_latency_ms: Option<f64>) {
        self.received_times.push_back(at);
        if let Some(latency) = transfer_latency_ms {
            self.transfer_latencies_ms.push_back((at, latency));
        }
        self.received += 1;
        self.last_frame_at = Some(at);
    }

    /// Quadros recebidos do provedor (contagem real).
    pub fn received_count(&self) -> u64 {
        self.received
    }

    /// Quadros inválidos descartados (dimensões/conteúdo incompatíveis).
    pub fn invalid_count(&self) -> u64 {
        self.invalid
    }

    /// Quadros apresentados na prévia (contagem real).
    pub fn presented_count(&self) -> u64 {
        self.presented
    }

    pub fn record_processed(&mut self, at: Instant, latency_ms: Option<f64>) {
        self.processing_times.push_back(at);
        if let Some(latency) = latency_ms {
            self.processing_latencies_ms.push_back((at, latency));
        }
    }

    pub fn record_preview(&mut self, at: Instant) {
        self.preview_times.push_back(at);
    }

    /// Prévia APRESENTADA no canvas (T4), confirmada pelo frontend.
    ///
    /// Contagem sem validação de sequência — mantida para compatibilidade
    /// dos testes existentes; o caminho de produção usa
    /// `confirm_presented` (Fase 08.3, item 13), que deduplica e exige
    /// quadro servido.
    pub fn record_presented(&mut self, _at: Instant) {
        self.presented += 1;
    }

    /// Registra que uma prévia foi SERVIDA ao frontend (Fase 08.3,
    /// item 13): a sequência passa a ser confirmável. As sequências são
    /// monotônicas e crescentes; a janela é podada para no máximo ~1024
    /// sequências recentes — uma confirmação muito atrasada (fora da
    /// janela) é descartada como `NotServed`, nunca contada duas vezes.
    pub fn note_preview_served(&mut self, sequence: u64) {
        self.served_sequences.insert(sequence);
        if self.served_sequences.len() > 2048 {
            let cutoff = sequence.saturating_sub(1024);
            self.served_sequences.retain(|s| *s > cutoff);
        }
    }

    /// Valida uma confirmação de prévia (Fase 08.3, item 13).
    ///
    /// Conta UMA vez cada quadro efetivamente servido: confirmação
    /// repetida → `Duplicate`; sequência nunca servida (ou fora da
    /// janela de deduplicação) → `NotServed`. A identidade da sessão e
    /// das gerações é validada pelo manager ANTES desta chamada — aqui
    /// só vale a sequência dentro da sessão atual.
    pub fn confirm_presented(&mut self, sequence: u64, _at: Instant) -> PresentedConfirmation {
        if !self.served_sequences.contains(&sequence) {
            return PresentedConfirmation::NotServed;
        }
        if !self.presented_sequences.insert(sequence) {
            return PresentedConfirmation::Duplicate;
        }
        self.presented += 1;
        if self.presented_sequences.len() > 2048 {
            let cutoff = sequence.saturating_sub(1024);
            self.presented_sequences.retain(|s| *s > cutoff);
        }
        PresentedConfirmation::Counted
    }

    pub fn record_dropped(&mut self, count: u64) {
        self.dropped += count;
    }

    /// Sincroniza o contador de descartes com o buffer (item 13): o
    /// buffer é a fonte da contagem de descartes por saturação.
    pub fn set_dropped(&mut self, count: u64) {
        self.dropped = count;
    }

    pub fn record_invalid(&mut self) {
        self.invalid += 1;
    }

    pub fn record_reconfiguration(&mut self) {
        self.reconfigurations += 1;
    }

    fn prune(&mut self, now: Instant) {
        let cutoff = now - Duration::from_millis(STATS_WINDOW_MS);
        while self.received_times.front().is_some_and(|t| *t < cutoff) {
            self.received_times.pop_front();
        }
        while self.processing_times.front().is_some_and(|t| *t < cutoff) {
            self.processing_times.pop_front();
        }
        while self.preview_times.front().is_some_and(|t| *t < cutoff) {
            self.preview_times.pop_front();
        }
        while self.transfer_latencies_ms.front().is_some_and(|(t, _)| *t < cutoff) {
            self.transfer_latencies_ms.pop_front();
        }
        while self.processing_latencies_ms.front().is_some_and(|(t, _)| *t < cutoff) {
            self.processing_latencies_ms.pop_front();
        }
    }

    fn rate(times: &VecDeque<Instant>) -> Option<f64> {
        if times.len() < 2 {
            return None;
        }
        let first = *times.front()?;
        let last = *times.back()?;
        let span = last.duration_since(first).as_secs_f64();
        if span <= 0.0 {
            return None;
        }
        Some((times.len() - 1) as f64 / span)
    }

    fn mean(samples: &VecDeque<(Instant, f64)>) -> Option<f64> {
        if samples.is_empty() {
            return None;
        }
        Some(samples.iter().map(|(_, v)| v).sum::<f64>() / samples.len() as f64)
    }

    /// Snapshot das métricas no instante `now`.
    pub fn snapshot(&mut self, now: Instant) -> CaptureStatistics {
        self.prune(now);
        CaptureStatistics {
            // Capture FPS = quadros RECEBIDOS do provedor (produção
            // observável). Processing FPS = quadros PROCESSADOS.
            capture_fps: Self::rate(&self.received_times),
            processing_fps: Self::rate(&self.processing_times),
            preview_fps: Self::rate(&self.preview_times),
            dropped_frames: self.dropped,
            invalid_frames: self.invalid,
            // Latência de captura (T0→T1) não observável: sempre `None`.
            capture_latency_ms: None,
            processing_latency_ms: Self::mean(&self.processing_latencies_ms),
            transfer_latency_ms: Self::mean(&self.transfer_latencies_ms),
            received_frames: self.received,
            presented_frames: self.presented,
            frame_age_ms: self
                .last_frame_at
                .map(|t| now.duration_since(t).as_millis() as u64),
            buffer_usage: self.buffer_usage,
            buffer_capacity: self.buffer_capacity,
            allocated_memory_bytes: self.allocated_bytes,
            session_uptime_ms: self
                .session_started_at
                .map(|t| now.duration_since(t).as_millis() as u64)
                .unwrap_or(0),
            reconfigurations: self.reconfigurations,
            window_ms: STATS_WINDOW_MS,
        }
    }
}

impl Default for CaptureStatisticsEngine {
    fn default() -> Self {
        Self::new(super::capture_types::DEFAULT_BUFFER_SLOTS as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_metrics_are_none_not_zero() {
        // Item 18: sem amostras, as métricas são indisponíveis — nunca zero.
        let mut engine = CaptureStatisticsEngine::default();
        let stats = engine.snapshot(Instant::now());
        assert_eq!(stats.capture_fps, None);
        assert_eq!(stats.processing_fps, None);
        assert_eq!(stats.preview_fps, None);
        assert_eq!(stats.capture_latency_ms, None);
        assert_eq!(stats.frame_age_ms, None);
        assert_eq!(stats.dropped_frames, 0);
        assert_eq!(stats.invalid_frames, 0);
    }

    #[test]
    fn fps_is_measured_over_the_window() {
        let mut engine = CaptureStatisticsEngine::default();
        let start = Instant::now();
        for i in 0..11 {
            engine.record_received(start + Duration::from_millis(i * 100), Some(5.0));
            engine.record_processed(start + Duration::from_millis(i * 100), Some(2.0));
        }
        let stats = engine.snapshot(start + Duration::from_millis(1000));
        // 10 intervalos de 100 ms em 1 s → 10 FPS.
        assert!((stats.capture_fps.unwrap() - 10.0).abs() < 0.01);
        assert!((stats.processing_fps.unwrap() - 10.0).abs() < 0.01);
        // Fase 08.1 (item 13): a latência de transferência (GPU→CPU) é
        // observável; a latência de captura (T0→T1) não é — sempre None.
        assert_eq!(stats.transfer_latency_ms, Some(5.0));
        assert_eq!(stats.capture_latency_ms, None);
        assert_eq!(stats.processing_latency_ms, Some(2.0));
        assert_eq!(stats.received_frames, 11);
        assert_eq!(stats.frame_age_ms, Some(0));
    }

    #[test]
    fn old_samples_leave_the_window() {
        let mut engine = CaptureStatisticsEngine::default();
        let start = Instant::now();
        for i in 0..6 {
            engine.record_received(start + Duration::from_millis(i * 100), None);
        }
        // 6 s depois: todas as amostras saíram da janela de 5 s.
        let stats = engine.snapshot(start + Duration::from_secs(6));
        assert_eq!(stats.capture_fps, None);
    }

    #[test]
    fn counters_accumulate() {
        let mut engine = CaptureStatisticsEngine::default();
        engine.record_dropped(3);
        engine.record_invalid();
        engine.record_invalid();
        engine.record_reconfiguration();
        engine.record_received(Instant::now(), None);
        engine.record_presented(Instant::now());
        let stats = engine.snapshot(Instant::now());
        assert_eq!(stats.dropped_frames, 3);
        assert_eq!(stats.invalid_frames, 2);
        assert_eq!(stats.reconfigurations, 1);
        assert_eq!(stats.received_frames, 1);
        assert_eq!(stats.presented_frames, 1);
    }

    #[test]
    fn repeated_preview_confirmation_is_counted_once() {
        // Fase 08.3 (item 13/15): confirmação repetida de prévia → NÃO
        // contabilizada duas vezes.
        let mut engine = CaptureStatisticsEngine::default();
        let now = Instant::now();
        engine.note_preview_served(7);
        assert_eq!(engine.confirm_presented(7, now), PresentedConfirmation::Counted);
        assert_eq!(engine.confirm_presented(7, now), PresentedConfirmation::Duplicate);
        assert_eq!(engine.confirm_presented(7, now), PresentedConfirmation::Duplicate);
        assert_eq!(engine.snapshot(now).presented_frames, 1);
    }

    #[test]
    fn confirmation_of_never_served_frame_is_discarded() {
        // Fase 08.3 (item 13/15): confirmação de quadro nunca servido
        // (sequência desconhecida) → descartada, sem contar.
        let mut engine = CaptureStatisticsEngine::default();
        let now = Instant::now();
        engine.note_preview_served(3);
        assert_eq!(engine.confirm_presented(4, now), PresentedConfirmation::NotServed);
        assert_eq!(engine.confirm_presented(0, now), PresentedConfirmation::NotServed);
        assert_eq!(engine.snapshot(now).presented_frames, 0);
        // O quadro servido confirma normalmente.
        assert_eq!(engine.confirm_presented(3, now), PresentedConfirmation::Counted);
        assert_eq!(engine.snapshot(now).presented_frames, 1);
    }
}

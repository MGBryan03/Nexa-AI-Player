//! Frame Buffer Manager — Fase 08 (item 13).
//!
//! Buffer circular limitado e reutilizável: nunca armazena todos os
//! quadros recebidos. Quando o consumidor não acompanha a produção, o
//! quadro mais antigo é descartado (com contagem) em vez de crescer a
//! memória. O buffer é protegido por um único bloqueio no
//! `CaptureManager`, então o consumidor nunca acessa um buffer sendo
//! sobrescrito — a leitura e a escrita passam pelo mesmo bloqueio.
//!
//! Limites de memória (item 14): a capacidade é configurável (1..=8,
//! padrão 3) e a memória alocada é contabilizada quadro a quadro.

use super::capture_errors::{CaptureError, CaptureResult};
use super::capture_types::{CaptureFrameMetadata, DEFAULT_BUFFER_SLOTS, MAX_BUFFER_SLOTS};
use std::collections::VecDeque;

/// Um quadro armazenado (metadados + pixels BGRA8).
#[derive(Debug, Clone)]
pub struct FrameSlot {
    pub metadata: CaptureFrameMetadata,
    pub bytes: Vec<u8>,
}

/// Resultado da inserção de um quadro no buffer (Fase 08.1, item 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// Quadro aceito; `dropped_old` indica se algum quadro antigo foi
    /// descartado (saturação ou teto de bytes).
    Accepted { dropped_old: bool },
    /// Quadro recusado: ele sozinho excede o teto de bytes do buffer.
    Rejected,
}
#[derive(Debug)]
pub struct FrameBuffer {
    slots: VecDeque<FrameSlot>,
    capacity: usize,
    /// Teto de bytes do buffer (Fase 08.1, item 12): além da quantidade
    /// de posições, a memória é limitada em bytes. `u64::MAX` = sem teto
    /// (comportamento anterior).
    max_bytes: u64,
    dropped: u64,
    allocated_bytes: u64,
}

impl FrameBuffer {
    pub fn new(capacity: usize) -> CaptureResult<Self> {
        Self::with_budget(capacity, u64::MAX)
    }

    /// Buffer com teto de bytes: um quadro que sozinho excede o teto é
    /// recusado (contado como descarte); caso contrário, os quadros mais
    /// antigos são removidos até caber.
    pub fn with_budget(capacity: usize, max_bytes: u64) -> CaptureResult<Self> {
        if capacity == 0 || capacity > MAX_BUFFER_SLOTS {
            return Err(CaptureError::invalid_argument(format!(
                "capacidade do buffer fora do intervalo 1..={MAX_BUFFER_SLOTS}: {capacity}."
            )));
        }
        Ok(Self {
            slots: VecDeque::with_capacity(capacity),
            capacity,
            max_bytes,
            dropped: 0,
            allocated_bytes: 0,
        })
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Teto de bytes configurado.
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// Ajusta o teto de bytes, removendo os quadros mais antigos até
    /// caber (reconfiguração — item 12).
    pub fn set_max_bytes(&mut self, max_bytes: u64) {
        self.max_bytes = max_bytes;
        while self.allocated_bytes > self.max_bytes {
            match self.slots.pop_front() {
                Some(old) => {
                    self.allocated_bytes = self.allocated_bytes.saturating_sub(old.bytes.len() as u64);
                    self.dropped += 1;
                }
                None => break,
            }
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Quadros descartados por saturação (backpressure, item 13).
    pub fn dropped_frames(&self) -> u64 {
        self.dropped
    }

    /// Memória conhecida dos buffers (item 18).
    pub fn allocated_bytes(&self) -> u64 {
        self.allocated_bytes
    }

    /// Insere um quadro; quando cheio, descarta o mais antigo (e conta).
    /// Retorna `Accepted` quando o quadro entrou (com `dropped_old`
    /// indicando descarte de quadros antigos por saturação/teto de
    /// bytes) ou `Rejected` quando o próprio quadro excede o teto de
    /// bytes (a alocação acima do orçamento é impedida).
    pub fn push(&mut self, metadata: CaptureFrameMetadata, bytes: Vec<u8>) -> PushOutcome {
        // Fase 08.1 (item 12): quadro que sozinho excede o teto de bytes
        // é recusado — a alocação acima do orçamento é impedida.
        if (bytes.len() as u64) > self.max_bytes {
            self.dropped += 1;
            return PushOutcome::Rejected;
        }
        let mut dropped_old = false;
        while self.slots.len() >= self.capacity
            || self.allocated_bytes + bytes.len() as u64 > self.max_bytes
        {
            match self.slots.pop_front() {
                Some(old) => {
                    self.allocated_bytes = self.allocated_bytes.saturating_sub(old.bytes.len() as u64);
                    self.dropped += 1;
                    dropped_old = true;
                }
                None => break,
            }
        }
        self.allocated_bytes += bytes.len() as u64;
        self.slots.push_back(FrameSlot { metadata, bytes });
        PushOutcome::Accepted { dropped_old }
    }

    /// Quadro mais recente, sem removê-lo.
    pub fn latest(&self) -> Option<&FrameSlot> {
        self.slots.back()
    }

    /// Ocupação atual (usado / capacidade).
    pub fn usage(&self) -> (u32, u32) {
        (self.slots.len() as u32, self.capacity as u32)
    }

    /// Libera todos os buffers (encerramento — item 13: liberação em
    /// todas as condições de encerramento).
    pub fn clear(&mut self) {
        self.slots.clear();
        self.allocated_bytes = 0;
    }

    /// Redimensiona a capacidade (reconfiguração): descarta os mais
    /// antigos quando a nova capacidade é menor.
    pub fn resize(&mut self, capacity: usize) -> CaptureResult<()> {
        if capacity == 0 || capacity > MAX_BUFFER_SLOTS {
            return Err(CaptureError::invalid_argument(format!(
                "capacidade do buffer fora do intervalo 1..={MAX_BUFFER_SLOTS}: {capacity}."
            )));
        }
        while self.slots.len() > capacity {
            if let Some(old) = self.slots.pop_front() {
                self.allocated_bytes = self.allocated_bytes.saturating_sub(old.bytes.len() as u64);
                self.dropped += 1;
            }
        }
        self.capacity = capacity;
        Ok(())
    }
}

impl Default for FrameBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_BUFFER_SLOTS).expect("capacidade padrão válida")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::capture_types::{FrameAvailability, PixelFormat};

    fn metadata(sequence: u64) -> CaptureFrameMetadata {
        CaptureFrameMetadata {
            frame_id: sequence,
            session_id: "cap-1".to_string(),
            sequence,
            window_id: "w-100-111-0".to_string(),
            captured_at: "2026-12-08T00:00:00Z".to_string(),
            received_at: "2026-12-08T00:00:00Z".to_string(),
            processed_at: None,
            presented_at: None,
            width: 2,
            height: 2,
            pixel_format: PixelFormat::Bgra8,
            row_pitch: 8,
            buffer_size: 16,
            capture_latency_ms: None,
            transfer_latency_ms: None,
            received_frames: 0,
            presented_frames: 0,
            geometry_revision: 1,
            availability: FrameAvailability::Available,
        }
    }

    #[test]
    fn saturated_buffer_discards_oldest_and_counts() {
        // Item 13/25: buffer saturado → memória limitada, descarte contado.
        let mut buffer = FrameBuffer::new(3).expect("buffer");
        for seq in 1..=5 {
            buffer.push(metadata(seq), vec![seq as u8; 16]);
        }
        assert_eq!(buffer.len(), 3);
        assert_eq!(buffer.dropped_frames(), 2);
        assert_eq!(buffer.allocated_bytes(), 48);
        let latest = buffer.latest().expect("mais recente");
        assert_eq!(latest.metadata.sequence, 5);
    }

    #[test]
    fn slow_consumer_drops_in_controlled_way() {
        // Item 25: consumidor lento → descarte controlado (nunca cresce).
        let mut buffer = FrameBuffer::new(2).expect("buffer");
        for seq in 1..=100 {
            buffer.push(metadata(seq), vec![0u8; 16]);
        }
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.allocated_bytes(), 32);
        assert_eq!(buffer.dropped_frames(), 98);
    }

    #[test]
    fn clear_releases_all_memory() {
        let mut buffer = FrameBuffer::new(3).expect("buffer");
        buffer.push(metadata(1), vec![0u8; 16]);
        buffer.clear();
        assert!(buffer.is_empty());
        assert_eq!(buffer.allocated_bytes(), 0);
    }

    #[test]
    fn invalid_capacity_is_rejected() {
        assert!(FrameBuffer::new(0).is_err());
        assert!(FrameBuffer::new(MAX_BUFFER_SLOTS + 1).is_err());
    }

    #[test]
    fn effective_capacity_limits_small_frames_not_only_bytes() {
        // Fase 08.4 (item 8): limitar só em bytes NÃO garante no máximo
        // 2 quadros quando as imagens são menores que a resolução
        // máxima — a CAPACIDADE (número de posições) também precisa
        // cair. Buffer com teto de bytes folgado (1 MiB) e 3 posições:
        // 3 quadros pequenos cabem em bytes, mas a redução da capacidade
        // para 2 descarta o mais antigo.
        let mut buffer = FrameBuffer::with_budget(3, 1024 * 1024).expect("buffer");
        for seq in 1..=3 {
            buffer.push(metadata(seq), vec![0u8; 16]);
        }
        assert_eq!(buffer.len(), 3);
        buffer.resize(2).expect("resize");
        assert_eq!(buffer.capacity(), 2);
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.latest().expect("mais recente").metadata.sequence, 3);
        // Quadros novos respeitam a capacidade reduzida.
        buffer.push(metadata(4), vec![0u8; 16]);
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.latest().expect("mais recente").metadata.sequence, 4);
    }

    #[test]
    fn byte_budget_prevents_allocation_above_budget() {
        // Fase 08.1 (item 12/17): teto de bytes além da contagem de slots.
        let mut buffer = FrameBuffer::with_budget(3, 32).expect("buffer");
        buffer.push(metadata(1), vec![0u8; 16]);
        buffer.push(metadata(2), vec![0u8; 16]);
        assert_eq!(buffer.len(), 2);
        // Terceiro quadro de 16 bytes excederia 32 → o mais antigo sai.
        buffer.push(metadata(3), vec![0u8; 16]);
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.allocated_bytes(), 32);
        assert_eq!(buffer.dropped_frames(), 1);
        // Quadro que sozinho excede o teto é recusado (não entra).
        assert_eq!(buffer.push(metadata(4), vec![0u8; 64]), PushOutcome::Rejected);
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.allocated_bytes(), 32);
        assert_eq!(buffer.dropped_frames(), 2);
        // Reduzir o teto remove os mais antigos até caber.
        buffer.set_max_bytes(16);
        assert_eq!(buffer.len(), 1);
        assert_eq!(buffer.allocated_bytes(), 16);
    }
}

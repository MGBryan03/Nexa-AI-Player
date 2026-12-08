//! Frame Transport — Fase 08 (item 19).
//!
//! Transporte binário limitado e apropriado, SEPARADO dos comandos de
//! controle: nenhum quadro completo trafega por eventos JSON do Tauri
//! (item 19) e nenhum Base64 é usado como transporte contínuo de quadros
//! brutos (item 14).
//!
//! O transporte mantém UM único slot com a prévia mais recente — já
//! reduzida aos limites de prévia (`PREVIEW_MAX_WIDTH` ×
//! `PREVIEW_MAX_HEIGHT`, proporção preservada) — e a serve sob demanda
//! por `capture_get_preview_frame`, no máximo a `PREVIEW_MAX_FPS` e só
//! quando há quadro novo. Quadros antigos são substituídos, nunca
//! enfileirados: não há crescimento de memória nem fluxo contínuo.

use super::capture_types::{
    downscale_area_average, format_rfc3339, scale_to_limit, CaptureFrameMetadata, PreviewFrame,
    PreviewHeaderMetadata, PREVIEW_MAX_FPS, PREVIEW_MAX_HEIGHT, PREVIEW_MAX_WIDTH,
};
use std::time::{Duration, Instant};

/// Transporte da prévia visual (slot único, sob demanda).
#[derive(Debug)]
pub struct FrameTransport {
    latest: Option<PreviewFrame>,
    last_sequence: u64,
    last_served_sequence: u64,
    last_served_at: Option<Instant>,
    served: u64,
}

impl FrameTransport {
    pub fn new() -> Self {
        Self {
            latest: None,
            last_sequence: 0,
            last_served_sequence: 0,
            last_served_at: None,
            served: 0,
        }
    }

    /// Quadros de prévia servidos (métrica de transporte).
    pub fn served(&self) -> u64 {
        self.served
    }

    /// Bytes alocados pelo slot de prévia (Fase 08.1, item 12: a prévia
    /// conta na memória total da captura).
    pub fn allocated_bytes(&self) -> u64 {
        self.latest.as_ref().map(|p| p.bytes.len() as u64).unwrap_or(0)
    }

    /// Publica um quadro como prévia (reduzido, proporção preservada).
    ///
    /// Fase 08.1 (nitidez): a redução usa média de área — cada pixel da
    /// prévia é a média de todos os pixels de origem do bloco — em vez
    /// da amostragem de um único pixel por posição, que borrava o texto
    /// e criava aliasing. O quadro de origem pode ter `row_pitch` maior
    /// que `width × 4` (item 12): a redução lê cada linha pelo
    /// `row_pitch` real. A prévia resultante tem `row_pitch = width × 4`
    /// (sem padding). `presented_at` NÃO é definido aqui: a apresentação
    /// só é confirmada quando o quadro é servido (`take_preview`) e,
    /// depois, desenhado pelo frontend (`capture_note_preview_presented`).
    ///
    /// `frame` é a identidade do quadro (geometria e sequência, para a
    /// redução); `header` são os metadados do cabeçalho binário
    /// (gerações e métricas vivas, construídos pelo manager).
    pub fn publish(
        &mut self,
        frame: &CaptureFrameMetadata,
        header: &PreviewHeaderMetadata,
        bytes: &[u8],
    ) {
        let (out_w, out_h) = scale_to_limit(
            frame.width,
            frame.height,
            PREVIEW_MAX_WIDTH,
            PREVIEW_MAX_HEIGHT,
        );
        if out_w == 0 || out_h == 0 {
            return;
        }
        let out = match downscale_area_average(
            frame.width,
            frame.height,
            frame.row_pitch,
            bytes,
            out_w,
            out_h,
        ) {
            Some(out) => out,
            None => return,
        };
        let mut header_metadata = header.clone();
        header_metadata.presented_at = None;
        self.last_sequence = frame.sequence;
        self.latest = Some(PreviewFrame {
            metadata: header_metadata,
            width: out_w,
            height: out_h,
            row_pitch: out_w * 4,
            bytes: out,
        });
    }

    /// Serve a prévia mais recente, se houver quadro novo E se o
    /// intervalo mínimo da taxa de prévia já passou. Retorna `None`
    /// quando não há nada novo (o frontend não redesenha à toa) ou
    /// quando a taxa máxima seria excedida. Ao servir, registra o
    /// horário de apresentação (T4 de entrega — o desenho no canvas é
    /// confirmado depois pelo frontend).
    pub fn take_preview(&mut self, now: Instant) -> Option<PreviewFrame> {
        let latest = self.latest.as_ref()?;
        // Só há algo novo quando a sequência publicada é maior que a
        // última servida.
        if latest.metadata.sequence <= self.last_served_sequence {
            return None;
        }
        let min_interval = Duration::from_secs_f64(1.0 / PREVIEW_MAX_FPS as f64);
        if let Some(last) = self.last_served_at {
            if now.duration_since(last) < min_interval {
                return None;
            }
        }
        self.last_served_at = Some(now);
        self.last_served_sequence = latest.metadata.sequence;
        self.served += 1;
        let mut preview = self.latest.clone()?;
        preview.metadata.presented_at = Some(format_rfc3339(std::time::SystemTime::now()));
        Some(preview)
    }

    /// Limpa o slot (encerramento da sessão — item 13).
    pub fn clear(&mut self) {
        self.latest = None;
        self.last_sequence = 0;
        self.last_served_sequence = 0;
        self.last_served_at = None;
    }
}

impl Default for FrameTransport {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::capture_types::PixelFormat;
    use crate::capture::capture_types::FrameAvailability;

    fn metadata(sequence: u64, width: u32, height: u32, row_pitch: u32) -> CaptureFrameMetadata {
        CaptureFrameMetadata {
            frame_id: sequence,
            session_id: "cap-1".to_string(),
            sequence,
            window_id: "w-100-111-0".to_string(),
            captured_at: "2026-12-08T00:00:00Z".to_string(),
            received_at: "2026-12-08T00:00:00Z".to_string(),
            processed_at: None,
            presented_at: None,
            width,
            height,
            pixel_format: PixelFormat::Bgra8,
            row_pitch,
            buffer_size: (row_pitch * height) as u64,
            capture_latency_ms: None,
            transfer_latency_ms: None,
            received_frames: 0,
            presented_frames: 0,
            geometry_revision: 1,
            availability: FrameAvailability::Available,
        }
    }


    fn header(sequence: u64) -> PreviewHeaderMetadata {
        PreviewHeaderMetadata {
            sequence,
            session_id: "cap-1".to_string(),
            session_generation: 1,
            config_generation: 1,
            captured_at: "2026-12-08T00:00:00Z".to_string(),
            received_at: "2026-12-08T00:00:00Z".to_string(),
            processed_at: None,
            presented_at: None,
            dropped_frames: 0,
            invalid_frames: 0,
            capture_fps: None,
            processing_fps: None,
            capture_latency_ms: None,
            processing_latency_ms: None,
            allocated_memory_bytes: 0,
            transfer_latency_ms: None,
            received_frames: 0,
            presented_frames: 0,
        }
    }

    fn frame_bytes(width: u32, height: u32, row_pitch: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; (row_pitch * height) as usize];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let offset = y * row_pitch as usize + x * 4;
                bytes[offset] = x as u8;
                bytes[offset + 1] = y as u8;
                bytes[offset + 2] = 128;
                bytes[offset + 3] = 255;
            }
        }
        bytes
    }

    #[test]
    fn preview_downscales_preserving_aspect_ratio() {
        // Item 15/19: 1280×720 → 640×360 (proporção preservada, sem
        // distorção). Fase 08.1: teto da prévia subiu de 320×180 para
        // 640×360 (nitidez) e a redução é por média de área.
        let mut transport = FrameTransport::new();
        let meta = metadata(1, 1280, 720, 1280 * 4);
        transport.publish(&meta, &header(1), &frame_bytes(1280, 720, 1280 * 4));
        let now = Instant::now();
        let preview = transport.take_preview(now).expect("prévia");
        assert_eq!((preview.width, preview.height), (640, 360));
        assert_eq!(preview.row_pitch, 640 * 4);
        assert_eq!(preview.bytes.len(), 640 * 360 * 4);
        // Média de área 2×2: pixel (0,0) cobre B∈{0,1} → 0; (1,0) cobre
        // B∈{2,3} → 2.
        assert_eq!(preview.bytes[0], 0);
        assert_eq!(preview.bytes[4], 2);
    }

    #[test]
    fn preview_matches_screenshot_geometry() {
        // Fase 08.1 (pedido do Miguel): janela 1920×1032 → prévia
        // 640×344, a mesma geometria do print da Central de captura.
        let mut transport = FrameTransport::new();
        let meta = metadata(54, 1920, 1032, 1920 * 4);
        transport.publish(&meta, &header(1), &frame_bytes(1920, 1032, 1920 * 4));
        let preview = transport.take_preview(Instant::now()).expect("prévia");
        assert_eq!((preview.width, preview.height), (640, 344));
        assert_eq!(preview.bytes.len(), 640 * 344 * 4);
    }

    #[test]
    fn preview_reads_padded_rows_by_real_row_pitch() {
        // Item 12: a redução respeita o row pitch real da origem.
        let mut transport = FrameTransport::new();
        let meta = metadata(1, 100, 10, 416);
        transport.publish(&meta, &header(1), &frame_bytes(100, 10, 416));
        let preview = transport.take_preview(Instant::now()).expect("prévia");
        assert_eq!((preview.width, preview.height), (100, 10));
        // Segunda linha da prévia vem da segunda linha da origem (offset 416).
        assert_eq!(preview.bytes[100 * 4 + 1], 1);
    }

    #[test]
    fn preview_is_served_once_per_new_frame() {
        let mut transport = FrameTransport::new();
        let meta = metadata(1, 64, 64, 64 * 4);
        transport.publish(&meta, &header(1), &frame_bytes(64, 64, 64 * 4));
        let now = Instant::now();
        assert!(transport.take_preview(now).is_some());
        // Mesmo quadro: nada novo a servir.
        assert!(transport.take_preview(now + Duration::from_millis(200)).is_none());
        // Quadro novo, após o intervalo: servido.
        let meta2 = metadata(2, 64, 64, 64 * 4);
        transport.publish(&meta2, &header(2), &frame_bytes(64, 64, 64 * 4));
        assert!(transport.take_preview(now + Duration::from_millis(200)).is_some());
    }

    #[test]
    fn preview_rate_is_limited() {
        // Item 19: no máximo PREVIEW_MAX_FPS — quadros novos dentro do
        // intervalo mínimo não são servidos.
        let mut transport = FrameTransport::new();
        let start = Instant::now();
        transport.publish(&metadata(1, 64, 64, 64 * 4), &header(1), &frame_bytes(64, 64, 64 * 4));
        assert!(transport.take_preview(start).is_some());
        transport.publish(&metadata(2, 64, 64, 64 * 4), &header(2), &frame_bytes(64, 64, 64 * 4));
        assert!(transport.take_preview(start + Duration::from_millis(10)).is_none());
        assert!(transport.take_preview(start + Duration::from_millis(150)).is_some());
    }
}

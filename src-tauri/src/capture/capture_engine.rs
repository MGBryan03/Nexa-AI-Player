//! Interface dos provedores de captura — Fase 08 (item 9).
//!
//! O Capture Manager depende desta trait, nunca de um provedor concreto:
//! o provedor WGC (`capture_wgc`, Windows) e o provedor simulado (testes
//! e plataformas sem suporte) são intercambiáveis. O provedor simulado
//! gera uma janela de teste própria com conteúdo visual conhecido,
//! dimensões controláveis e animações simples (item 25) — sem depender de
//! aplicativos de terceiros.
//!
//! Nenhum provedor implementa contorno de proteções de conteúdo ou
//! restrições de captura (item 9).

use super::capture_errors::{CaptureError, CaptureResult};
use super::capture_types::{CaptureCapabilities, CaptureProfile, PixelFormat};
use std::time::SystemTime;

/// Pedido de criação de uma sessão de captura.
#[derive(Debug, Clone)]
pub struct CaptureSessionRequest {
    pub window_id: String,
    pub hwnd: u64,
    /// Largura inicial da origem (do Window Manager).
    pub width: u32,
    /// Altura inicial da origem (do Window Manager).
    pub height: u32,
    /// Revisão de geometria da origem no início da sessão.
    pub geometry_revision: u64,
}

/// Quadro bruto entregue por um provedor.
///
/// Os bytes são BGRA8 com `row_pitch` real por linha — o consumidor NUNCA
/// presume `row_pitch == width × 4` (item 12). `bytes.len()` é sempre
/// `row_pitch × height`.
#[derive(Debug, Clone)]
pub struct RawCaptureFrame {
    pub width: u32,
    pub height: u32,
    pub pixel_format: PixelFormat,
    pub row_pitch: u32,
    pub bytes: Vec<u8>,
    pub captured_at: SystemTime,
    pub geometry_revision: u64,
}

/// Sessão de captura de um provedor (ciclo de vida).
pub trait CaptureSessionHandle: Send {
    fn start(&mut self) -> CaptureResult<()>;
    fn stop(&mut self) -> CaptureResult<()>;
    /// Próximo quadro disponível, se houver (não bloqueia).
    fn try_next_frame(&mut self) -> CaptureResult<Option<RawCaptureFrame>>;
    /// Reconfigura o frame pool para novas dimensões (item 17).
    fn reconfigure(&mut self, width: u32, height: u32) -> CaptureResult<()>;
    fn is_alive(&self) -> bool;
    /// Bytes nativos alocados pela sessão (Fase 08.1, item 12): textura
    /// de staging e estruturas do provedor. Padrão 0 (provedor que não
    /// informa o custo). O manager soma este valor à memória total.
    fn native_bytes(&self) -> u64 {
        0
    }
    /// ContentSize divergente informado pelo provedor (Fase 08.3,
    /// item 11): o tamanho real do conteúdo difere do tamanho
    /// configurado do frame pool — sinal de NECESSIDADE de
    /// redimensionamento, diferente de um quadro inválido isolado.
    /// `None` = sem divergência pendente. Não consome o sinal: o
    /// manager o consulta na rejeição de quadros e no tick (nova
    /// tentativa após backoff); o provedor o limpa quando o ContentSize
    /// volta a coincidir ou quando reconfigura.
    fn pending_resize(&self) -> Option<(u32, u32)> {
        None
    }
}

/// Provedor de captura (WGC no Windows, simulado nos testes).
pub trait CaptureProvider: Send + Sync {
    fn capabilities(&self) -> CaptureCapabilities;
    fn provider_name(&self) -> &'static str;
    fn create_session(&self, request: &CaptureSessionRequest) -> CaptureResult<Box<dyn CaptureSessionHandle>>;
}

/// Provedor indisponível (fora do Windows).
///
/// Responde com erro controlado de plataforma sem suporte — o frontend
/// mostra "captura nativa indisponível" em vez de falhar silenciosamente.
pub struct UnsupportedCaptureProvider;

impl CaptureProvider for UnsupportedCaptureProvider {
    fn capabilities(&self) -> CaptureCapabilities {
        CaptureCapabilities {
            supported: false,
            platform: std::env::consts::OS.to_string(),
            reason: Some(
                "Captura visual exige o aplicativo desktop no Windows (Windows Graphics Capture).".to_string(),
            ),
            wgc_available: false,
            d3d11_available: false,
            profiles: vec![],
            max_buffers: 0,
        }
    }

    fn provider_name(&self) -> &'static str {
        "unsupported"
    }

    fn create_session(&self, _request: &CaptureSessionRequest) -> CaptureResult<Box<dyn CaptureSessionHandle>> {
        Err(CaptureError::unsupported_platform())
    }
}

/// Configuração do provedor simulado (testes, item 25).
///
/// As dimensões dos quadros vêm do pedido de sessão (a origem autorizada);
/// a reconfiguração atualiza as dimensões da sessão. `row_pitch`,
/// `invalid_frames`, `fail_after` e `frames_per_poll` controlam o
/// comportamento do provedor nos testes.
#[derive(Debug, Clone)]
pub struct MockCaptureConfig {
    /// `row_pitch` real por linha, quando diferente de `width × 4`
    /// (alinhamento — item 12). `None` usa `width × 4`.
    pub row_pitch: Option<u32>,
    /// Quantos quadros inválidos (formato desconhecido) gerar no início.
    pub invalid_frames: usize,
    /// Falha do dispositivo após N quadros válidos (`None` = nunca falha).
    pub fail_after: Option<usize>,
    /// Quadros por chamada de `try_next_frame` (0 = nenhum).
    pub frames_per_poll: usize,
    /// Fase 08.1 (item 9/17): a reconfiguração falha (erro controlado).
    pub fail_reconfigure: bool,
    /// Fase 08.1 (item 15/17): o encerramento falha (erro controlado).
    pub fail_stop: bool,
    /// Fase 08.1 (item 9/17): os quadros carregam a geração ANTERIOR à
    /// reconfiguração (quadro de configuração antiga — deve ser descartado).
    pub stale_generation: bool,
    /// Fase 08.3 (item 11): o ContentSize real do provedor diverge das
    /// dimensões configuradas da sessão — o provedor sinaliza a
    /// necessidade de redimensionamento (`pending_resize`) e emite
    /// quadros nestas dimensões até a reconfiguração.
    pub content_size: Option<(u32, u32)>,
    /// Fase 08.3 (item 12): `try_next_frame` devolve erro de pool
    /// (`PoolError`, sem dispositivo removido) estas vezes seguidas,
    /// antes de voltar a entregar quadros — simula falha transitória do
    /// frame pool.
    pub pool_errors: usize,
    /// Fase 08.3 (item 12): `try_next_frame` devolve erro de pool
    /// SEMPRE (falha persistente) — simula pool emperrado.
    pub persistent_pool_errors: bool,
    /// Fase 08.3 (item 12): atraso simulado em cada `try_next_frame`
    /// (ms) — simula operação gráfica ativa/lenta durante o
    /// encerramento.
    pub poll_delay_ms: u64,
}

impl Default for MockCaptureConfig {
    fn default() -> Self {
        Self {
            row_pitch: None,
            invalid_frames: 0,
            fail_after: None,
            frames_per_poll: 1,
            fail_reconfigure: false,
            fail_stop: false,
            stale_generation: false,
            content_size: None,
            pool_errors: 0,
            persistent_pool_errors: false,
            poll_delay_ms: 0,
        }
    }
}

/// Provedor simulado: janela de teste própria com conteúdo visual
/// conhecido (item 25).
///
/// Cada quadro é um padrão determinístico (gradiente + marca da sequência)
/// em BGRA8, com dimensões controláveis e animação simples (o canal R
/// varia com a sequência). Permite verificar a integridade dos quadros —
/// formato, `row_pitch`, sequência e descarte — sem depender de aplicativos
/// de terceiros nem do Windows.
pub struct MockCaptureProvider {
    config: std::sync::Arc<std::sync::Mutex<MockCaptureConfig>>,
}

impl MockCaptureProvider {
    pub fn new(config: MockCaptureConfig) -> Self {
        Self { config: std::sync::Arc::new(std::sync::Mutex::new(config)) }
    }

    pub fn set_config(&self, config: MockCaptureConfig) {
        if let Ok(mut current) = self.config.lock() {
            *current = config;
        }
    }
}

impl CaptureProvider for MockCaptureProvider {
    fn capabilities(&self) -> CaptureCapabilities {
        CaptureCapabilities {
            supported: true,
            platform: "mock".to_string(),
            reason: None,
            wgc_available: false,
            d3d11_available: false,
            profiles: vec![
                CaptureProfile::Minimal,
                CaptureProfile::Low,
                CaptureProfile::Balanced,
                CaptureProfile::High,
                CaptureProfile::Extreme,
                CaptureProfile::Custom,
            ],
            max_buffers: super::capture_types::MAX_BUFFER_SLOTS,
        }
    }

    fn provider_name(&self) -> &'static str {
        "mock"
    }

    fn create_session(&self, request: &CaptureSessionRequest) -> CaptureResult<Box<dyn CaptureSessionHandle>> {
        Ok(Box::new(MockCaptureSession::new(request.clone(), std::sync::Arc::clone(&self.config))))
    }
}

/// Sessão simulada: gera quadros sintéticos sob demanda.
pub struct MockCaptureSession {
    request: CaptureSessionRequest,
    config: std::sync::Arc<std::sync::Mutex<MockCaptureConfig>>,
    width: u32,
    height: u32,
    /// Geração da configuração gráfica (Fase 08.1, item 9): começa na
    /// revisão de geometria do pedido e incrementa a cada reconfiguração
    /// bem-sucedida — igual ao `WgcCaptureSession::geometry_revision`.
    /// Os quadros carregam a geração atual; com `stale_generation`, a
    /// anterior (para testar o descarte de quadros de configuração antiga).
    geometry_revision: u64,
    started: bool,
    alive: bool,
    sequence: u64,
    invalid_remaining: usize,
    valid_produced: usize,
    /// Fase 08.3 (item 11): ContentSize divergente pendente, espelho do
    /// `pending_resize` do WGC real.
    pending_resize: Option<(u32, u32)>,
    /// Fase 08.3 (item 12): erros de pool restantes nesta sessão.
    pool_errors_remaining: usize,
}

impl MockCaptureSession {
    fn new(request: CaptureSessionRequest, config: std::sync::Arc<std::sync::Mutex<MockCaptureConfig>>) -> Self {
        let invalid_remaining = config.lock().map(|c| c.invalid_frames).unwrap_or(0);
        let pool_errors_remaining = config.lock().map(|c| c.pool_errors).unwrap_or(0);
        let (width, height) = (request.width, request.height);
        Self {
            request: request.clone(),
            config,
            width,
            height,
            geometry_revision: request.geometry_revision,
            started: false,
            alive: true,
            sequence: 0,
            invalid_remaining,
            valid_produced: 0,
            pending_resize: None,
            pool_errors_remaining,
        }
    }

    /// Conteúdo visual conhecido (item 25): gradiente B/G por posição e
    /// canal R variando com a sequência (animação simples e verificável).
    ///
    /// Fase 08.3 (item 11): quando `content_size` está configurado, os
    /// quadros usam ESSAS dimensões (o ContentSize real do provedor) e
    /// o sinal de redimensionamento pendente é registrado — igual ao
    /// WGC, cujo `ContentSize()` diverge da textura durante o
    /// redimensionamento.
    fn build_frame(&self, sequence: u64) -> RawCaptureFrame {
        let cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        let (width, height) = cfg.content_size.unwrap_or((self.width, self.height));
        let row_pitch = cfg.row_pitch.unwrap_or(width * 4);
        let mut bytes = vec![0u8; row_pitch as usize * height as usize];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let offset = y * row_pitch as usize + x * 4;
                bytes[offset] = ((x * 255) / width.max(1) as usize) as u8; // B: gradiente horizontal
                bytes[offset + 1] = ((y * 255) / height.max(1) as usize) as u8; // G: gradiente vertical
                bytes[offset + 2] = ((sequence * 37) % 256) as u8; // R: animação por sequência
                bytes[offset + 3] = 255; // A: opaco
            }
        }
        RawCaptureFrame {
            width,
            height,
            pixel_format: PixelFormat::Bgra8,
            row_pitch,
            bytes,
            captured_at: SystemTime::now(),
            geometry_revision: if cfg.stale_generation {
                self.geometry_revision.saturating_sub(1)
            } else {
                self.geometry_revision
            },
        }
    }
}

impl CaptureSessionHandle for MockCaptureSession {
    fn start(&mut self) -> CaptureResult<()> {
        if !self.alive {
            return Err(CaptureError::device_failed("sessão simulada encerrada."));
        }
        self.started = true;
        Ok(())
    }

    fn stop(&mut self) -> CaptureResult<()> {
        self.started = false;
        self.alive = false;
        if self.config.lock().map(|c| c.fail_stop).unwrap_or(false) {
            return Err(CaptureError::device_failed("falha simulada no encerramento gráfico."));
        }
        Ok(())
    }

    fn try_next_frame(&mut self) -> CaptureResult<Option<RawCaptureFrame>> {
        if !self.started || !self.alive {
            return Ok(None);
        }
        let cfg = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        // Fase 08.3 (item 12): atraso simulado de operação gráfica.
        if cfg.poll_delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(cfg.poll_delay_ms));
        }
        if let Some(fail_after) = cfg.fail_after {
            if self.valid_produced >= fail_after {
                self.alive = false;
                return Err(CaptureError::device_failed(
                    "falha simulada do dispositivo gráfico após N quadros.",
                ));
            }
        }
        // Fase 08.3 (item 12): falha do frame pool SEM dispositivo
        // removido — erro transitório (`PoolError`), não ausência de
        // quadro (`Ok(None)`) nem falha de dispositivo.
        if cfg.persistent_pool_errors || self.pool_errors_remaining > 0 {
            if self.pool_errors_remaining > 0 {
                self.pool_errors_remaining -= 1;
            }
            return Err(CaptureError::pool_error("falha simulada do frame pool."));
        }
        if cfg.frames_per_poll == 0 {
            return Ok(None);
        }
        if self.invalid_remaining > 0 {
            self.invalid_remaining -= 1;
            self.sequence += 1;
            return Ok(Some(RawCaptureFrame {
                width: self.width,
                height: self.height,
                pixel_format: PixelFormat::Unknown,
                row_pitch: self.width * 4,
                bytes: vec![0u8; (self.width * self.height * 4) as usize],
                captured_at: SystemTime::now(),
                geometry_revision: self.geometry_revision,
            }));
        }
        self.sequence += 1;
        self.valid_produced += 1;
        // Fase 08.3 (item 11): o sinal de redimensionamento acompanha o
        // ContentSize real — diverge das dimensões configuradas enquanto
        // a reconfiguração não acontece; coincide (limpo) depois dela.
        self.pending_resize = match cfg.content_size {
            Some(size) if size != (self.width, self.height) => Some(size),
            _ => None,
        };
        Ok(Some(self.build_frame(self.sequence)))
    }

    fn reconfigure(&mut self, width: u32, height: u32) -> CaptureResult<()> {
        if !self.alive {
            return Err(CaptureError::device_failed("sessão simulada encerrada."));
        }
        if self.config.lock().map(|c| c.fail_reconfigure).unwrap_or(false) {
            return Err(CaptureError::device_failed("falha simulada na reconfiguração do frame pool."));
        }
        self.width = width;
        self.height = height;
        // O `row_pitch` configurado é descartado na reconfiguração: o
        // provedor volta a `width × 4` até nova configuração explícita.
        // Fase 08.3 (item 11): a reconfiguração consome o ContentSize
        // divergente — os quadros passam a usar as novas dimensões e o
        // sinal de redimensionamento pendente é limpo.
        if let Ok(mut c) = self.config.lock() {
            c.row_pitch = None;
            c.content_size = None;
        }
        self.pending_resize = None;
        // Fase 08.1 (item 9): a reconfiguração bem-sucedida cria uma
        // NOVA geração de configuração — os quadros passam a carregá-la.
        self.geometry_revision += 1;
        Ok(())
    }

    fn is_alive(&self) -> bool {
        self.alive
    }

    fn native_bytes(&self) -> u64 {
        // Textura de staging simulada (mesmo tamanho do quadro nativo).
        self.width as u64 * self.height as u64 * 4
    }

    fn pending_resize(&self) -> Option<(u32, u32)> {
        self.pending_resize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> CaptureSessionRequest {
        CaptureSessionRequest {
            window_id: "w-100-111-0".to_string(),
            hwnd: 100,
            width: 640,
            height: 360,
            geometry_revision: 1,
        }
    }

    #[test]
    fn mock_provider_generates_known_visual_content() {
        let provider = MockCaptureProvider::new(MockCaptureConfig::default());
        let mut session = provider.create_session(&request()).expect("sessão");
        session.start().expect("start");
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!(frame.pixel_format, PixelFormat::Bgra8);
        assert_eq!(frame.row_pitch, 640 * 4);
        assert_eq!(frame.bytes.len(), 640 * 4 * 360);
        // Canto superior esquerdo: B=0, G=0, A=255; R varia com a sequência.
        assert_eq!(&frame.bytes[0..4], &[0, 0, 37, 255]);
        // Último pixel da primeira linha: B=254 (gradiente), G=0.
        let last = 639 * 4;
        assert_eq!(frame.bytes[last], 254);
        assert_eq!(frame.bytes[last + 1], 0);
    }

    #[test]
    fn mock_provider_supports_padded_row_pitch() {
        // Item 12: row pitch maior que largura × 4 (alinhamento) — o
        // buffer tem `row_pitch × height` bytes, não `width × 4 × height`.
        let provider = MockCaptureProvider::new(MockCaptureConfig {
            row_pitch: Some(416),
            ..Default::default()
        });
        let request = CaptureSessionRequest {
            window_id: "w-100-111-0".to_string(),
            hwnd: 100,
            width: 100,
            height: 10,
            geometry_revision: 1,
        };
        let mut session = provider.create_session(&request).expect("sessão");
        session.start().expect("start");
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!(frame.row_pitch, 416);
        assert_eq!(frame.bytes.len(), 416 * 10);
        // Padding no fim da linha é zero.
        assert_eq!(frame.bytes[400], 0);
        // Segunda linha começa no offset `row_pitch`, não `width × 4`.
        assert_eq!(frame.bytes[416 + 1], 25);
    }

    #[test]
    fn mock_provider_invalid_frames_are_marked_unknown() {        let provider = MockCaptureProvider::new(MockCaptureConfig {
            invalid_frames: 2,
            ..Default::default()
        });
        let mut session = provider.create_session(&request()).expect("sessão");
        session.start().expect("start");
        for _ in 0..2 {
            let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
            assert_eq!(frame.pixel_format, PixelFormat::Unknown);
        }
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!(frame.pixel_format, PixelFormat::Bgra8);
    }

    #[test]
    fn mock_reconfigure_creates_new_generation() {
        // Fase 08.1 (item 9): a reconfiguração bem-sucedida incrementa a
        // geração de configuração — os quadros passam a carregá-la.
        let provider = MockCaptureProvider::new(MockCaptureConfig::default());
        let mut session = provider.create_session(&request()).expect("sessão");
        session.start().expect("start");
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!(frame.geometry_revision, 1);
        session.reconfigure(800, 600).expect("reconfigure");
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!(frame.geometry_revision, 2);
        assert_eq!((frame.width, frame.height), (800, 600));
    }

    #[test]
    fn mock_stale_generation_frames_carry_previous_generation() {
        // Fase 08.1 (item 9/17): com `stale_generation`, os quadros
        // carregam a geração anterior — o manager deve descartá-los.
        let provider = MockCaptureProvider::new(MockCaptureConfig { stale_generation: true, ..Default::default() });
        let mut session = provider.create_session(&request()).expect("sessão");
        session.start().expect("start");
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!(frame.geometry_revision, 0);
    }

    #[test]
    fn mock_content_size_signals_pending_resize() {
        // Fase 08.3 (item 11): ContentSize divergente → quadros com as
        // dimensões reais e sinal `pending_resize` até a reconfiguração.
        let provider = MockCaptureProvider::new(MockCaptureConfig {
            content_size: Some((1280, 720)),
            ..Default::default()
        });
        let mut session = provider.create_session(&request()).expect("sessão");
        session.start().expect("start");
        assert_eq!(session.pending_resize(), None);
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!((frame.width, frame.height), (1280, 720));
        assert_eq!(session.pending_resize(), Some((1280, 720)));
        session.reconfigure(1280, 720).expect("reconfigure");
        assert_eq!(session.pending_resize(), None);
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!((frame.width, frame.height), (1280, 720));
        assert_eq!(session.pending_resize(), None);
    }

    #[test]
    fn mock_pool_errors_are_transient_not_device_failures() {
        // Fase 08.3 (item 12): erro de pool (`PoolError`) não é falha
        // de dispositivo — após N erros, os quadros voltam.
        let provider = MockCaptureProvider::new(MockCaptureConfig {
            pool_errors: 2,
            ..Default::default()
        });
        let mut session = provider.create_session(&request()).expect("sessão");
        session.start().expect("start");
        for _ in 0..2 {
            let err = session.try_next_frame().expect_err("erro de pool");
            assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::PoolError);
            assert!(session.is_alive());
        }
        let frame = session.try_next_frame().expect("quadro").expect("algum quadro");
        assert_eq!(frame.pixel_format, PixelFormat::Bgra8);
    }

    #[test]
    fn unsupported_provider_reports_explicit_limitation() {
        let provider = UnsupportedCaptureProvider;
        let caps = provider.capabilities();
        assert!(!caps.supported);
        assert!(caps.reason.is_some());
        assert!(provider.create_session(&request()).is_err());
    }
}

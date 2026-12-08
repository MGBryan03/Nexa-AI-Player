//! Windows Graphics Capture — Fase 08 (item 9).
//!
//! Provedor principal de captura: `GraphicsCaptureItem` (origem
//! autorizada), `GraphicsCapturePicker` NÃO é usado para iniciar capturas
//! aqui — a autorização é a seleção explícita do usuário no Window
//! Manager, confirmada pelo `capture_validator`; o provedor só cria o item
//! a partir do HWND já autorizado. `GraphicsCaptureSession`,
//! `Direct3D11CaptureFramePool`, `Direct3D11CaptureFrame`, `ID3D11Device`
//! e `ID3D11Texture2D`.
//!
//! A disponibilidade das APIs é validada antes de iniciar uma sessão
//! (dispositivo D3D11 + item de captura); se a captura não for suportada,
//! a limitação é informada explicitamente. NÃO há mecanismo para contornar
//! proteções de conteúdo ou restrições de captura: janelas protegidas
//! devolvem quadros vazios/erro do próprio WGC, que é propagado como
//! indisponibilidade — nunca contornado.
//!
//! PENDENTE DE HOMOLOGAÇÃO: todo o caminho `cfg(windows)` deste módulo só
//! é exercido no Windows (`cargo check`/`cargo test`/build Tauri — ver
//! `docs/relatorio-fase-08.md`). Fora do Windows, o provedor responde com
//! erro controlado de plataforma sem suporte. Os testes automatizados
//! desta fase usam o provedor simulado (`capture_engine::MockCaptureProvider`).

use super::capture_device::probe_device;
use super::capture_engine::{CaptureProvider, CaptureSessionHandle, CaptureSessionRequest, RawCaptureFrame};
use super::capture_errors::{CaptureError, CaptureResult};
use super::capture_types::{CaptureCapabilities, CaptureProfile, PixelFormat, MAX_CAPTURE_BYTES};

/// Validação pura de um quadro mapeado (Fase 08.1, item 5) — testável
/// fora do Windows.
///
/// Valida TUDO antes de qualquer cópia de memória: largura compatível
/// com a textura real, altura sem exceder a textura mapeada, row pitch
/// compatível com o formato, ponteiro mapeado não nulo, tamanho da
/// alocação dentro do orçamento e multiplicações protegidas contra
/// overflow. Dimensões incompatíveis → `InvalidFrame` (o quadro é
/// descartado com segurança e a reconfiguração é solicitada — nunca uma
/// leitura fora dos limites).
pub fn validate_mapped_frame(
    texture_width: u32,
    texture_height: u32,
    width: u32,
    height: u32,
    row_pitch: u32,
    mapped_ptr_null: bool,
    max_bytes: u64,
) -> CaptureResult<()> {
    if width == 0 || height == 0 {
        return Err(CaptureError::invalid_frame("quadro com dimensão zero."));
    }
    if width > texture_width {
        return Err(CaptureError::invalid_frame(format!(
            "largura do ContentSize ({width}) maior que a textura real ({texture_width}) — redimensionamento em andamento; quadro descartado.",
        )));
    }
    if height > texture_height {
        return Err(CaptureError::invalid_frame(format!(
            "altura do ContentSize ({height}) maior que a textura real ({texture_height}) — redimensionamento em andamento; quadro descartado.",
        )));
    }
    if mapped_ptr_null {
        return Err(CaptureError::invalid_frame("ponteiro da textura mapeada inválido (nulo)."));
    }
    let min_pitch = match width.checked_mul(4) {
        Some(p) => p,
        None => return Err(CaptureError::invalid_frame("largura com overflow no cálculo do row pitch.")),
    };
    if row_pitch < min_pitch {
        return Err(CaptureError::invalid_frame(format!(
            "row pitch {row_pitch} menor que largura × 4 ({min_pitch}).",
        )));
    }
    let allocation = match (row_pitch as u64).checked_mul(height as u64) {
        Some(bytes) => bytes,
        None => {
            return Err(CaptureError::invalid_frame(
                "dimensões com overflow no cálculo da alocação — alocação rejeitada.",
            ))
        }
    };
    if allocation > max_bytes {
        return Err(CaptureError::invalid_frame(format!(
            "alocação de {allocation} bytes acima do orçamento ({max_bytes}) — quadro descartado.",
        )));
    }
    Ok(())
}

/// Provedor Windows Graphics Capture.
pub struct WgcCaptureProvider;

impl WgcCaptureProvider {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WgcCaptureProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptureProvider for WgcCaptureProvider {
    fn capabilities(&self) -> CaptureCapabilities {
        let device = probe_device();
        // Fase 08.1 (item 15): a disponibilidade do WGC é validada
        // explicitamente — a disponibilidade do D3D11 não é mais usada
        // como indicação do WGC.
        #[cfg(target_os = "windows")]
        let wgc_available = super::capture_device::probe_wgc();
        #[cfg(not(target_os = "windows"))]
        let wgc_available = false;
        let supported = device.available && wgc_available;
        CaptureCapabilities {
            supported,
            platform: "windows".to_string(),
            reason: if supported {
                None
            } else if !device.available {
                Some(format!(
                    "Captura visual indisponível: {}. O Windows Graphics Capture exige Windows 10 (1803+) com Direct3D 11.",
                    device.description
                ))
            } else {
                Some(
                    "Captura visual indisponível: Windows Graphics Capture não disponível neste sistema."
                        .to_string(),
                )
            },
            wgc_available,
            d3d11_available: device.available,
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
        "wgc"
    }

    fn create_session(&self, request: &CaptureSessionRequest) -> CaptureResult<Box<dyn CaptureSessionHandle>> {
        #[cfg(target_os = "windows")]
        {
            Ok(Box::new(windows_impl::WgcCaptureSession::new(request)?))
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = request;
            Err(CaptureError::unsupported_platform())
        }
    }
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::{CaptureError, CaptureResult, CaptureSessionRequest, PixelFormat, RawCaptureFrame, MAX_CAPTURE_BYTES};
    use super::CaptureSessionHandle;
    use windows::core::Interface;
    use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Graphics::SizeInt32;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ,
        D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::{
        CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
    };
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use std::time::SystemTime;

    /// Garante `Unmap` após um `Map` bem-sucedido (Fase 08.1, item 5):
    /// o `Drop` chama `Unmap` mesmo em retorno antecipado por erro —
    /// nenhuma textura mapeada fica sem `Unmap`.
    struct UnmapGuard<'a> {
        context: &'a ID3D11DeviceContext,
        texture: &'a ID3D11Texture2D,
    }

    impl Drop for UnmapGuard<'_> {
        fn drop(&mut self) {
            unsafe {
                self.context.Unmap(self.texture, 0);
            }
        }
    }

    /// Sessão WGC: item + frame pool + sessão de captura + dispositivo D3D11.
    ///
    /// `width`/`height` registram as dimensões configuradas (o tamanho
    /// real de cada quadro vem do próprio provedor, em `ContentSize`).
    #[allow(dead_code)]
    pub struct WgcCaptureSession {
        item: GraphicsCaptureItem,
        pool: Direct3D11CaptureFramePool,
        session: GraphicsCaptureSession,
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        width: u32,
        height: u32,
        geometry_revision: u64,
        started: bool,
        alive: bool,
        /// Textura de staging REUTILIZADA enquanto formato e dimensões
        /// forem compatíveis (Fase 08.1, item 12): criar uma nova por
        /// quadro era alocação desnecessária. Invalidada na reconfiguração.
        staging: Option<(D3D11_TEXTURE2D_DESC, ID3D11Texture2D)>,
        /// ContentSize divergente pendente (Fase 08.3, item 11): o
        /// tamanho real do conteúdo difere do tamanho configurado do
        /// frame pool — sinal de necessidade de redimensionamento (não
        /// um quadro inválido isolado). Limpo quando o ContentSize volta
        /// a coincidir ou quando o pool é reconfigurado.
        pending_resize: Option<(u32, u32)>,
    }

    impl WgcCaptureSession {
        pub fn new(request: &CaptureSessionRequest) -> CaptureResult<Self> {
            unsafe {
                // 0. COM/WinRT na thread de criação (Fase 08.1, item 15).
                super::super::capture_device::ensure_com_initialized()?;
                // 1. Dispositivo D3D11 com suporte a BGRA.
                let (device, context) = super::super::capture_device::create_d3d11_device()?;
                // 2. Dispositivo Direct3D (WinRT) a partir do DXGI.
                let dxgi_device: IDXGIDevice = device.cast().map_err(|err| {
                    CaptureError::device_failed(format!("falha ao obter IDXGIDevice: {err}"))
                })?;
                let direct3d_inspectable =
                    CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device).map_err(|err| {
                        CaptureError::device_failed(format!("falha ao criar IDirect3DDevice: {err}"))
                    })?;
                let direct3d_device: IDirect3DDevice =
                    direct3d_inspectable.cast().map_err(|err| {
                        CaptureError::device_failed(format!("falha ao converter IDirect3DDevice: {err}"))
                    })?;
                // 3. Item de captura a partir do HWND JÁ AUTORIZADO
                // (a autorização é do Window Manager + `capture_start`
                // explícito — o provedor nunca escolhe outra janela).
                let interop: IGraphicsCaptureItemInterop =
                    windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                        .map_err(|err| {
                            CaptureError::device_failed(format!(
                                "Windows Graphics Capture indisponível neste sistema: {err}"
                            ))
                        })?;
                let item = interop.CreateForWindow(HWND(request.hwnd as usize as *mut core::ffi::c_void)).map_err(|err| {
                    CaptureError::device_failed(format!(
                        "falha ao criar item de captura para a janela autorizada: {err}"
                    ))
                })?;
                // 4. Frame pool (2 buffers; o buffer de aplicação é
                // gerenciado pelo `FrameBuffer` do manager).
                let size = SizeInt32 { Width: request.width as i32, Height: request.height as i32 };
                let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                    &direct3d_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    size,
                )
                .map_err(|err| {
                    CaptureError::initialization_failed(format!("falha ao criar frame pool: {err}"))
                })?;
                let session = pool.CreateCaptureSession(&item).map_err(|err| {
                    CaptureError::initialization_failed(format!("falha ao criar sessão WGC: {err}"))
                })?;
                Ok(Self {
                    item,
                    pool,
                    session,
                    device,
                    context,
                    width: request.width,
                    height: request.height,
                    geometry_revision: request.geometry_revision,
                    started: false,
                    alive: true,
                    staging: None,
                    pending_resize: None,
                })
            }
        }

        /// Copia um quadro da textura da GPU para a CPU, respeitando o
        /// `RowPitch` real da textura de staging (item 12).
        /// Textura de staging reutilizada enquanto formato e dimensões
        /// forem compatíveis (Fase 08.1, item 12). Quando incompatível, a
        /// antiga é descartada e uma nova é criada.
        fn staging_texture(&mut self, desc: &D3D11_TEXTURE2D_DESC) -> CaptureResult<ID3D11Texture2D> {
            let compatible = self.staging.as_ref().is_some_and(|(cached, _)| {
                cached.Width == desc.Width && cached.Height == desc.Height && cached.Format == desc.Format
            });
            if !compatible {
                let mut staging_desc = *desc;
                staging_desc.Usage = D3D11_USAGE_STAGING;
                staging_desc.BindFlags = 0;
                staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                staging_desc.MiscFlags = 0;
                let mut staging: Option<ID3D11Texture2D> = None;
                unsafe {
                    self.device
                        .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                        .map_err(|err| {
                            CaptureError::device_failed(format!("falha ao criar textura de staging: {err}"))
                        })?;
                }
                let staging = staging.ok_or_else(|| {
                    CaptureError::device_failed("textura de staging não devolvida.")
                })?;
                self.staging = Some((staging_desc, staging));
            }
            Ok(self.staging.as_ref().expect("textura de staging criada").1.clone())
        }

        /// Copia um quadro da textura da GPU para a CPU, respeitando o
        /// `RowPitch` real da textura de staging (item 12).
        ///
        /// Fase 08.1 (item 5): TODA a validação acontece ANTES da cópia —
        /// o parâmetro `width` (antes `_width`, não usado) agora participa
        /// da validação contra a textura real; a altura do ContentSize é
        /// validada contra a textura mapeada; o formato DXGI é verificado;
        /// o ponteiro mapeado é validado; a alocação é limitada e as
        /// multiplicações são protegidas contra overflow; e o `Unmap` é
        /// garantido pelo `UnmapGuard` após um mapeamento bem-sucedido.
        /// Dimensões incompatíveis → `InvalidFrame` (descarte seguro +
        /// reconfiguração), nunca leitura fora dos limites.
        fn read_frame_pixels(
            &mut self,
            texture: &ID3D11Texture2D,
            width: u32,
            height: u32,
        ) -> CaptureResult<(u32, Vec<u8>)> {
            unsafe {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut desc);
                if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                    return Err(CaptureError::invalid_frame(format!(
                        "formato DXGI incompatível: {:?} (esperado B8G8R8A8_UNORM).",
                        desc.Format
                    )));
                }
                // Validação de dimensões ANTES do mapeamento: o ContentSize
                // pode divergir da textura real durante o redimensionamento
                // (ex.: textura 1280×720 com ContentSize maior).
                super::validate_mapped_frame(
                    desc.Width,
                    desc.Height,
                    width,
                    height,
                    width * 4,
                    false,
                    MAX_CAPTURE_BYTES,
                )?;
                let staging = self.staging_texture(&desc)?;
                self.context.CopyResource(&staging, texture);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|err| {
                        CaptureError::device_failed(format!("falha ao mapear textura: {err}"))
                    })?;
                // `Unmap` garantido pelo guarda, mesmo em erro abaixo.
                let _unmap = UnmapGuard { context: &self.context, texture: &staging };
                // `RowPitch` REAL da textura (item 12): pode ser maior que
                // `width × 4` por alinhamento — a validação completa (pitch
                // real, ponteiro, alocação) ocorre ANTES de copiar linhas.
                let row_pitch = mapped.RowPitch;
                super::validate_mapped_frame(
                    desc.Width,
                    desc.Height,
                    width,
                    height,
                    row_pitch,
                    mapped.pData.is_null(),
                    MAX_CAPTURE_BYTES,
                )?;
                let mut bytes = vec![0u8; row_pitch as usize * height as usize];
                let src = mapped.pData as *const u8;
                for y in 0..height as usize {
                    let src_row = src.add(y * row_pitch as usize);
                    let dst_row = &mut bytes[y * row_pitch as usize..(y + 1) * row_pitch as usize];
                    std::ptr::copy_nonoverlapping(src_row, dst_row.as_mut_ptr(), row_pitch as usize);
                }
                Ok((row_pitch, bytes))
            }
        }

        /// `true` quando o dispositivo gráfico foi removido (item 15):
        /// distingue falha real do dispositivo de ausência temporária de
        /// quadro.
        fn device_removed(&self) -> bool {
            unsafe { self.device.GetDeviceRemovedReason().is_err() }
        }
    }

    impl CaptureSessionHandle for WgcCaptureSession {
        fn start(&mut self) -> CaptureResult<()> {
            if !self.alive {
                return Err(CaptureError::device_failed("sessão WGC encerrada."));
            }
            self.session.StartCapture().map_err(|err| {
                CaptureError::initialization_failed(format!("falha ao iniciar captura WGC: {err}"))
            })?;
            self.started = true;
            Ok(())
        }

        fn stop(&mut self) -> CaptureResult<()> {
            // Fase 08.1 (item 15): os resultados de `Close` NÃO são mais
            // descartados — a falha de encerramento vira diagnóstico
            // verificável (ambos os `Close` são tentados, mesmo que o
            // primeiro falhe).
            let mut failures: Vec<String> = Vec::new();
            if self.started {
                if let Err(err) = self.session.Close() {
                    failures.push(format!("GraphicsCaptureSession.Close: {err}"));
                }
                self.started = false;
            }
            if let Err(err) = self.pool.Close() {
                failures.push(format!("Direct3D11CaptureFramePool.Close: {err}"));
            }
            self.alive = false;
            if failures.is_empty() {
                Ok(())
            } else {
                Err(CaptureError::device_failed(format!(
                    "falha no encerramento gráfico (diagnóstico verificável): {}.",
                    failures.join("; ")
                )))
            }
        }

        fn try_next_frame(&mut self) -> CaptureResult<Option<RawCaptureFrame>> {
            if !self.started || !self.alive {
                return Ok(None);
            }
            let frame = match self.pool.TryGetNextFrame() {
                Ok(frame) => frame,
                Err(err) => {
                    // Fase 08.1 (item 15) + Fase 08.3 (item 12): distingue
                    // ausência temporária de quadro de falha real do
                    // dispositivo — e, agora, de falha real do POOL.
                    // - Dispositivo removido → erro controlado (a sessão
                    //   é encerrada).
                    // - Pool vazio: a API WinRT devolve quadro NULO
                    //   (documentado: "if the pool is empty, this method
                    //   returns null") — o windows-rs representa o nulo
                    //   como erro sem código de falha (S_OK). É ausência
                    //   temporária de quadro (janela estática), NÃO falha
                    //   — aguardar, sem diagnóstico nem recuperação.
                    // - Qualquer outro erro do pool → `PoolError`: falha
                    //   real, com diagnóstico, recuperação limitada e
                    //   encerramento controlado no manager.
                    // PENDENTE DE HOMOLOGAÇÃO NO WINDOWS: o código exato
                    // do "pool vazio" no windows-rs deve ser confirmado
                    // no equipamento (se for outro HRESULT, ajustar a
                    // comparação abaixo) — o tratamento do manager é
                    // limitado por projeto (diagnóstico + uma recuperação
                    // por janela de 30 s; encerramento só se a
                    // recuperação falhar ou o dispositivo sumir), então
                    // uma classificação errada degrada sem encerrar
                    // sessões de janelas estáticas.
                    if self.device_removed() {
                        return Err(CaptureError::device_failed(format!(
                            "dispositivo gráfico removido durante a captura: {err}"
                        )));
                    }
                    if err.code() == windows::core::HRESULT(0) {
                        return Ok(None);
                    }
                    return Err(CaptureError::pool_error(format!(
                        "falha do frame pool (HRESULT {:?}): {err}",
                        err.code()
                    )));
                }
            };
            let size = frame.ContentSize().map_err(|err| {
                CaptureError::invalid_frame(format!("quadro sem dimensões: {err}"))
            })?;
            let width = size.Width.max(0) as u32;
            let height = size.Height.max(0) as u32;
            if width == 0 || height == 0 {
                return Err(CaptureError::invalid_frame("quadro com dimensão zero."));
            }
            // Fase 08.3 (item 11): o ContentSize é o sinal de
            // redimensionamento do PROVEDOR — qualquer divergência do
            // tamanho configurado do pool é registrada (não só acima da
            // tolerância de 48 px, que existe para a contabilidade de
            // bordas do DWM na geometria externa, não para a
            // compatibilidade do pool). O sinal é limpo quando o
            // ContentSize volta a coincidir ou na reconfiguração.
            if width != self.width || height != self.height {
                self.pending_resize = Some((width, height));
            } else {
                self.pending_resize = None;
            }
            let surface = frame.Surface().map_err(|err| {
                CaptureError::invalid_frame(format!("quadro sem superfície: {err}"))
            })?;
            let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(|err| {
                CaptureError::invalid_frame(format!("superfície sem acesso DXGI: {err}"))
            })?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(|err| {
                CaptureError::invalid_frame(format!("superfície sem textura D3D11: {err}"))
            })?;
            let (row_pitch, bytes) = self.read_frame_pixels(&texture, width, height)?;
            Ok(Some(RawCaptureFrame {
                width,
                height,
                pixel_format: PixelFormat::Bgra8,
                row_pitch,
                bytes,
                captured_at: SystemTime::now(),
                geometry_revision: self.geometry_revision,
            }))
        }

        fn reconfigure(&mut self, width: u32, height: u32) -> CaptureResult<()> {
            if !self.alive {
                return Err(CaptureError::device_failed("sessão WGC encerrada."));
            }
            // Reconfiguração do frame pool (item 17): as dimensões reais
            // vêm do provedor, não só do Window Manager.
            let dxgi_device: IDXGIDevice = self.device.cast().map_err(|err| {
                CaptureError::device_failed(format!("falha ao obter IDXGIDevice: {err}"))
            })?;
            let direct3d_inspectable =
                unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }.map_err(|err| {
                    CaptureError::device_failed(format!("falha ao criar IDirect3DDevice: {err}"))
                })?;
            let direct3d_device: IDirect3DDevice =
                direct3d_inspectable.cast().map_err(|err| {
                    CaptureError::device_failed(format!("falha ao converter IDirect3DDevice: {err}"))
                })?;
            self.pool
                .Recreate(
                    &direct3d_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    SizeInt32 { Width: width as i32, Height: height as i32 },
                )
                .map_err(|err| {
                    CaptureError::device_failed(format!("falha ao reconfigurar frame pool: {err}"))
                })?;
            self.width = width;
            self.height = height;
            // A textura de staging é invalidada: as dimensões mudaram.
            self.staging = None;
            // Fase 08.3 (item 11): a reconfiguração consome o sinal de
            // redimensionamento pendente.
            self.pending_resize = None;
            self.geometry_revision += 1;
            Ok(())
        }

        fn is_alive(&self) -> bool {
            self.alive
        }

        fn native_bytes(&self) -> u64 {
            // Textura de staging em cache (0 antes do primeiro quadro).
            self.staging
                .as_ref()
                .map(|(desc, _)| desc.Width as u64 * desc.Height as u64 * 4)
                .unwrap_or(0)
        }

        fn pending_resize(&self) -> Option<(u32, u32)> {
            self.pending_resize
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_frame_validation_rejects_oversized_content_size() {
        // Fase 08.1 (item 5/17): ContentSize maior que a textura real →
        // descarte ANTES da cópia (nunca leitura fora dos limites).
        // Textura real 1280×720, ContentSize 1600×900.
        let err = validate_mapped_frame(1280, 720, 1600, 900, 1600 * 4, false, MAX_CAPTURE_BYTES)
            .expect_err("ContentSize maior que a textura");
        assert_eq!(err.kind, super::super::capture_errors::CaptureErrorKind::InvalidFrame);
        // Altura maior que a textura, largura compatível.
        assert!(validate_mapped_frame(1280, 720, 1280, 721, 1280 * 4, false, MAX_CAPTURE_BYTES).is_err());
        // Dimensões compatíveis passam.
        assert!(validate_mapped_frame(1280, 720, 1280, 720, 1280 * 4, false, MAX_CAPTURE_BYTES).is_ok());
        // Row pitch menor que largura × 4.
        assert!(validate_mapped_frame(1280, 720, 1280, 720, 1280 * 4 - 4, false, MAX_CAPTURE_BYTES).is_err());
    }

    #[test]
    fn mapped_frame_validation_rejects_null_pointer_and_overflow() {
        // Fase 08.1 (item 5/17): ponteiro mapeado inválido → erro controlado.
        assert!(validate_mapped_frame(640, 480, 640, 480, 640 * 4, true, MAX_CAPTURE_BYTES).is_err());
        // Dimensões com overflow → alocação rejeitada.
        assert!(validate_mapped_frame(u32::MAX, u32::MAX, u32::MAX, u32::MAX, u32::MAX, false, MAX_CAPTURE_BYTES)
            .is_err());
        // Alocação acima do orçamento → rejeitada.
        assert!(validate_mapped_frame(7680, 4320, 7680, 4320, 7680 * 4, false, 1024).is_err());
        // Dimensão zero.
        assert!(validate_mapped_frame(640, 480, 0, 480, 0, false, MAX_CAPTURE_BYTES).is_err());
    }

    #[test]
    fn wgc_capabilities_report_support_explicitly() {
        let provider = WgcCaptureProvider::new();
        let caps = provider.capabilities();
        #[cfg(not(target_os = "windows"))]
        {
            assert!(!caps.supported);
            assert!(caps.reason.is_some());
            assert_eq!(provider.provider_name(), "wgc");
        }
        #[cfg(target_os = "windows")]
        {
            // No Windows a capacidade reflete o dispositivo real — sem
            // presumir o resultado aqui (a homologação registra o valor).
            let _ = caps;
        }
    }
}

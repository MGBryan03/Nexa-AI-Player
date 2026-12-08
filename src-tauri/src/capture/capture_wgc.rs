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
use super::capture_types::{CaptureCapabilities, CaptureProfile, PixelFormat};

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
        let supported = device.available;
        CaptureCapabilities {
            supported,
            platform: "windows".to_string(),
            reason: if supported {
                None
            } else {
                Some(format!(
                    "Captura visual indisponível: {}. O Windows Graphics Capture exige Windows 10 (1803+) com Direct3D 11.",
                    device.description
                ))
            },
            wgc_available: supported,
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
    use super::{CaptureError, CaptureResult, CaptureSessionRequest, PixelFormat, RawCaptureFrame};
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
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::{
        CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
    };
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use std::time::SystemTime;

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
    }

    impl WgcCaptureSession {
        pub fn new(request: &CaptureSessionRequest) -> CaptureResult<Self> {
            unsafe {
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
                })
            }
        }

        /// Copia um quadro da textura da GPU para a CPU, respeitando o
        /// `RowPitch` real da textura de staging (item 12).
        fn read_frame_pixels(
            &self,
            texture: &ID3D11Texture2D,
            _width: u32,
            height: u32,
        ) -> CaptureResult<(u32, Vec<u8>)> {
            unsafe {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut desc);
                let mut staging_desc = desc;
                staging_desc.Usage = D3D11_USAGE_STAGING;
                staging_desc.BindFlags = 0;
                staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                staging_desc.MiscFlags = 0;
                let mut staging: Option<ID3D11Texture2D> = None;
                self.device
                    .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                    .map_err(|err| {
                        CaptureError::device_failed(format!("falha ao criar textura de staging: {err}"))
                    })?;
                let staging = staging.ok_or_else(|| {
                    CaptureError::device_failed("textura de staging não devolvida.")
                })?;
                self.context.CopyResource(&staging, texture);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|err| {
                        CaptureError::device_failed(format!("falha ao mapear textura: {err}"))
                    })?;
                // `RowPitch` REAL da textura (item 12): pode ser maior que
                // `width × 4` por alinhamento — as linhas são copiadas uma
                // a uma pelo pitch real.
                let row_pitch = mapped.RowPitch;
                let mut bytes = vec![0u8; row_pitch as usize * height as usize];
                let src = mapped.pData as *const u8;
                for y in 0..height as usize {
                    let src_row = src.add(y * row_pitch as usize);
                    let dst_row = &mut bytes[y * row_pitch as usize..(y + 1) * row_pitch as usize];
                    std::ptr::copy_nonoverlapping(src_row, dst_row.as_mut_ptr(), row_pitch as usize);
                }
                self.context.Unmap(&staging, 0);
                Ok((row_pitch, bytes))
            }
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
            if self.started {
                let _ = self.session.Close();
                self.started = false;
            }
            let _ = self.pool.Close();
            self.alive = false;
            Ok(())
        }

        fn try_next_frame(&mut self) -> CaptureResult<Option<RawCaptureFrame>> {
            if !self.started || !self.alive {
                return Ok(None);
            }
            let frame = match self.pool.TryGetNextFrame() {
                Ok(frame) => frame,
                Err(err) => {
                    // Sem quadro disponível no momento: não é erro.
                    let _ = err;
                    return Ok(None);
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
            self.geometry_revision += 1;
            Ok(())
        }

        fn is_alive(&self) -> bool {
            self.alive
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

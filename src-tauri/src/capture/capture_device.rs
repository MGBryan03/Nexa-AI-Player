//! Gerenciamento Direct3D — Fase 08 (item 9).
//!
//! Criação e sondagem do dispositivo Direct3D 11 usado pelo Windows
//! Graphics Capture. Fora do Windows, o dispositivo é indisponível e a
//! captura responde com a limitação explícita — nunca com falha silenciosa.
//!
//! O dispositivo é criado com `D3D11_CREATE_DEVICE_BGRA_SUPPORT`, exigido
//! pelo WGC para texturas BGRA8 compartilhadas com o frame pool.

use super::capture_errors::{CaptureError, CaptureResult};

/// Informações do dispositivo gráfico disponível.
#[derive(Debug, Clone)]
pub struct CaptureDeviceInfo {
    pub available: bool,
    pub description: String,
    pub supports_bgra: bool,
}

/// Sonda a disponibilidade do Direct3D 11 sem criar uma sessão.
///
/// No Windows, tenta criar o dispositivo; fora dele, responde
/// indisponível. A sondagem é barata e sem efeitos colaterais — o
/// dispositivo criado aqui é descartado; a sessão cria o seu próprio.
pub fn probe_device() -> CaptureDeviceInfo {
    #[cfg(target_os = "windows")]
    {
        match create_d3d11_device() {
            Ok(_) => CaptureDeviceInfo {
                available: true,
                description: "Direct3D 11 (BGRA)".to_string(),
                supports_bgra: true,
            },
            Err(err) => CaptureDeviceInfo {
                available: false,
                description: format!("Direct3D 11 indisponível: {err}"),
                supports_bgra: false,
            },
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        CaptureDeviceInfo {
            available: false,
            description: "Direct3D 11 exige Windows.".to_string(),
            supports_bgra: false,
        }
    }
}

#[cfg(target_os = "windows")]
pub use windows_impl::create_d3d11_device;

#[cfg(target_os = "windows")]
pub use windows_impl::{ensure_com_initialized, probe_wgc};

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::{CaptureError, CaptureResult};
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_SDK_VERSION,
    };

    /// Inicializa o COM/WinRT na thread atual (Fase 08.1, item 15).
    ///
    /// As APIs WinRT (WGC) exigem COM inicializado na thread que as usa.
    /// O Capture Manager chama isto no início da thread de fundo e na
    /// criação da sessão WGC. `S_FALSE` (já inicializado nesta thread) é
    /// aceito — só falha de fato é erro. É idempotente por thread.
    ///
    /// PENDENTE DE HOMOLOGAÇÃO: o comportamento em threads do Tauri só é
    /// confirmado no Windows (`cargo test`/build — ver
    /// `docs/relatorio-fase-08.md`).
    pub fn ensure_com_initialized() -> CaptureResult<()> {
        use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() || hr == RPC_E_CHANGED_MODE {
            Ok(())
        } else {
            Err(CaptureError::device_failed(format!(
                "falha ao inicializar COM/WinRT: {:?}",
                hr.message()
            )))
        }
    }

    /// Sonda a disponibilidade do Windows Graphics Capture (Fase 08.1,
    /// item 15): cria a fábrica de `GraphicsCaptureItem`. Antes, a
    /// disponibilidade do D3D11 era usada como indicação do WGC — agora
    /// as duas são validadas explicitamente e separadamente.
    pub fn probe_wgc() -> bool {
        use windows::core::factory;
        use windows::Graphics::Capture::GraphicsCaptureItem;
        use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
        factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().is_ok()
    }

    /// Cria o dispositivo D3D11 com suporte a BGRA (exigido pelo WGC).
    ///
    /// PENDENTE DE HOMOLOGAÇÃO: este caminho só é exercido no Windows
    /// (`cargo check`/`cargo test` na máquina Windows — ver
    /// `docs/relatorio-fase-08.md`). Nenhum número ou comportamento é
    /// presumido aqui.
    pub fn create_d3d11_device() -> CaptureResult<(ID3D11Device, ID3D11DeviceContext)> {
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let mut feature_level = D3D_FEATURE_LEVEL_11_0;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut feature_level),
                Some(&mut context),
            )
            .map_err(|err| {
                CaptureError::device_failed(format!("falha ao criar dispositivo D3D11: {err}"))
            })?;
            match (device, context) {
                (Some(device), Some(context)) => Ok((device, context)),
                _ => Err(CaptureError::device_failed(
                    "D3D11CreateDevice não devolveu dispositivo/contexto.",
                )),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_reports_platform_support() {
        // Fora do Windows: indisponível, com motivo explícito.
        let info = probe_device();
        #[cfg(not(target_os = "windows"))]
        {
            assert!(!info.available);
            assert!(!info.supports_bgra);
            assert!(info.description.contains("Windows"));
        }
        #[cfg(target_os = "windows")]
        {
            // No Windows a sonda reflete o dispositivo real — sem presumir
            // o resultado aqui (a homologação registra o valor observado).
            let _ = info;
        }
    }
}

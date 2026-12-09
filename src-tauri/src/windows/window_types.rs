//! Contratos do Window Manager — Fase 07, revisão Fase 07.2 (itens 10–11).
//!
//! Todos os contratos usam `snake_case` (mesmo padrão dos contratos de
//! recursos da Fase 06.2) e são validados no frontend com Zod. Nenhum campo
//! transporta identificadores opacos sem tipagem: o HWND nativo é exposto
//! como `u64` (valor bruto) e a identidade da janela é o conjunto
//! (HWND, PID, início do processo, geração interna) — nunca o título.
//!
//! Fase 07.2:
//! - Item 10: o status expõe o estado de encerramento do hook
//!   (`hook_shutdown_state`), com o contrato Zod correspondente.
//! - Item 11: `classify_operational_state` é a ÚNICA função de
//!   classificação do estado operacional (a partir da leitura nativa).

use serde::{Deserialize, Serialize};

/// Versão do contrato de janelas (padronizada com a versão do app, 0.8.1).
pub const WINDOW_CONTRACT_VERSION: &str = "0.8.1";

/// Unidade das coordenadas em cada contrato de geometria.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateUnit {
    /// Pixels físicos (escala 100% = 96 DPI).
    PhysicalPx,
    /// Pixels lógicos (já divididos pelo fator de escala do monitor).
    LogicalPx,
}

/// Sistema de coordenadas das medidas de geometria.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateSystem {
    /// Coordenadas globais da área de trabalho virtual (origem no monitor principal).
    Screen,
    /// Coordenadas relativas à área cliente da janela.
    Client,
}

/// Retângulo com unidade e sistema de coordenadas explícitos (itens 14–15).
///
/// `x`/`y` podem ser negativos: monitores à esquerda ou acima do principal
/// têm origem negativa na área de trabalho virtual (item 16).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub unit: CoordinateUnit,
    pub coordinate_system: CoordinateSystem,
}

impl Bounds {
    pub fn physical_screen(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self { x, y, width, height, unit: CoordinateUnit::PhysicalPx, coordinate_system: CoordinateSystem::Screen }
    }

    pub fn physical_client(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self { x, y, width, height, unit: CoordinateUnit::PhysicalPx, coordinate_system: CoordinateSystem::Client }
    }

    pub fn right(&self) -> i64 {
        self.x as i64 + self.width as i64
    }

    pub fn bottom(&self) -> i64 {
        self.y as i64 + self.height as i64
    }

    /// Área utilizável (Fase 07.2, item 11): largura e altura maiores que
    /// zero. Consistente com `has_area` de `window_discovery.rs` — uma
    /// janela minimizada pode ter área zero, mas a minimização é
    /// classificada antes da geometria.
    pub fn has_area(&self) -> bool {
        self.width > 0 && self.height > 0
    }
}

/// Disponibilidade visual da janela (item 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WindowAvailability {
    Available,
    Minimized,
    Hidden,
    Cloaked,
    Unavailable,
    Lost,
}

/// Estado da máquina de estados da janela selecionada (item 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WindowTrackingState {
    Unselected,
    Validating,
    Tracking,
    Minimized,
    Hidden,
    Unavailable,
    Lost,
    Error,
}

/// Classifica o estado operacional de uma janela a partir da leitura
/// nativa mais recente (Fase 07.2, item 11) — ÚNICA função de
/// classificação. Usada na seleção inicial (`select`) e na reclassificação
/// após releitura (`refresh_selected_from_native`).
///
/// Regras (nesta ordem de precedência):
/// - MINIMIZED: a janela está minimizada.
/// - HIDDEN: a janela está oculta ou cloaked pelo compositor.
/// - UNAVAILABLE: identidade preservada, mas superfície ou geometria
///   indisponível — `availability` Unavailable ou bounds sem área
///   utilizável (nem a janela nem o cliente têm área).
/// - TRACKING: identidade válida e geometria utilizável.
///
/// LOST e ERROR ficam fora do classificador: são decididos por validação
/// de identidade ou por falha, nunca por uma leitura bem-sucedida.
pub fn classify_operational_state(
    minimized: bool,
    visible: bool,
    cloaked: bool,
    availability: WindowAvailability,
    bounds_usable: bool,
) -> WindowTrackingState {
    if minimized {
        return WindowTrackingState::Minimized;
    }
    if !visible || cloaked {
        return WindowTrackingState::Hidden;
    }
    if availability == WindowAvailability::Unavailable || !bounds_usable {
        return WindowTrackingState::Unavailable;
    }
    WindowTrackingState::Tracking
}

/// Identidade de uma janela (item 12).
///
/// O Windows reutiliza HWNDs depois que uma janela é destruída, por isso a
/// identidade inclui PID, instante de criação do processo (FILETIME, em
/// intervalos de 100 ns desde 1601-01-01; `0` = desconhecido) e uma geração
/// interna do registro. Título nunca é identidade.
///
/// Limitação documentada (Fase 07.1, item 6; Fase 07.2, item 6): não existe
/// garantia absoluta de identidade baseada só em HWND e PID. Um HWND pode
/// ser reutilizado pelo mesmo processo (mesmo PID, mesmo início de processo)
/// depois que a janela original foi destruída e recriada; nesse caso os dados
/// observáveis são idênticos aos da janela anterior. O registro mitiga isso
/// com tombstones (identidades removidas, limitadas a 64) E com um contador
/// monotônico global de gerações, que nunca é reutilizado durante a sessão
/// — nem quando o tombstone já foi evictado. A seleção é invalidada sempre
/// que a identidade não puder ser distinguida com segurança — nunca é
/// reassociada silenciosamente. A confirmação final de que a janela é a
/// autorizada cabe ao usuário, com nova seleção.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowIdentity {
    pub hwnd: u64,
    pub pid: u32,
    pub process_start_time: u64,
    pub generation: u32,
}

impl WindowIdentity {
    pub fn window_id(&self) -> String {
        format!("w-{}-{}-{}", self.hwnd, self.pid, self.generation)
    }
}

/// Contrato completo de uma janela (item 11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub window_id: String,
    pub hwnd: u64,
    pub pid: u32,
    pub title: String,
    pub class_name: String,
    pub process_name: Option<String>,
    pub visible: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub focused: bool,
    pub cloaked: bool,
    pub window_bounds: Bounds,
    pub client_bounds: Bounds,
    pub monitor_id: Option<String>,
    pub dpi: u32,
    pub scale_factor: f64,
    pub last_updated: String,
    pub availability: WindowAvailability,
    pub identity: WindowIdentity,
}

/// Informações de um monitor (item 16).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub monitor_id: String,
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: u32,
    pub work_height: u32,
    pub dpi: u32,
    pub scale_factor: f64,
    pub orientation: Option<String>,
    pub refresh_rate_hz: Option<u32>,
}

/// Filtro de descoberta (item 13).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowFilter {
    /// Substring (título ou processo), sem diferenciar maiúsculas/minúsculas.
    pub query: Option<String>,
    pub monitor_id: Option<String>,
    /// "all" | "visible" | "minimized" (ausente = "all").
    pub visibility: Option<String>,
    /// Incluir janelas ocultas pelo compositor (padrão: excluir).
    #[serde(default)]
    pub include_cloaked: bool,
    /// Incluir janelas sem título (padrão: excluir).
    #[serde(default)]
    pub include_untitled: bool,
}

/// Resposta do inventário de janelas (item 20: `window_list` / `window_refresh`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowListResponse {
    pub contract_version: String,
    pub revision: u64,
    pub timestamp: String,
    pub windows: Vec<WindowInfo>,
    pub total: u32,
    pub truncated: bool,
}

/// Seleção validada (item 20: `window_select` / `window_get_selected`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowSelection {
    pub window_id: String,
    pub state: WindowTrackingState,
    pub validated_at: String,
    pub revision: u64,
}

/// Seleção + dados atuais da janela (item 20: `window_get_selected`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectedWindowInfo {
    pub selection: WindowSelection,
    pub window: WindowInfo,
    pub state: WindowTrackingState,
}

/// Snapshot ATÔMICO da origem autorizada (Fase 08.3, item 8).
///
/// É a leitura CONSISTENTE que o Capture Manager usa para validar e
/// revalidar a autorização: identidade, geração da seleção, estado,
/// geometria, revisão e dados nativos relevantes — todos lidos sob a
/// MESMA proteção da seleção (`selection_guard`), sem que uma troca de
/// seleção possa se intercalar entre eles (o defeito de `validate_source`
/// na Fase 08.1, que lia `get_selected` e `selection_generation` em
/// duas consultas separadas).
///
/// Tipo interno (sem serialização): nunca trafega por IPC — só entre o
/// Window Manager e o validador de captura.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthorizedSourceSnapshot {
    pub window_id: String,
    pub hwnd: u64,
    pub pid: u32,
    /// Horário de criação do processo dono (parte da identidade: PID
    /// reutilizado por outro processo não confirma a mesma janela).
    pub process_start_time: u64,
    pub title: String,
    pub class_name: String,
    pub process_name: Option<String>,
    /// Posição da janela em pixels FÍSICOS na tela global (Fase 09.1,
    /// §10): a origem autorizada é acompanhada também em X/Y — uma
    /// janela movida sem redimensionar mudava de lugar sem o overlay
    /// perceber. Coordenadas negativas são válidas (monitor à
    /// esquerda/acima).
    pub x: i32,
    pub y: i32,
    /// Origem da ÁREA CLIENTE em pixels físicos na tela global (§10.2):
    /// é a referência de posicionamento do overlay. `client_bounds` do
    /// Window Manager já vem em coordenadas de tela (não relativo à
    /// janela), verificado em `window_discovery::transform_raw`.
    pub client_x: i32,
    pub client_y: i32,
    pub width: u32,
    pub height: u32,
    pub client_width: u32,
    pub client_height: u32,
    /// A origem está em primeiro plano (§12, Fase 09.1): o
    /// `always_on_top` do overlay é condicionado a ela — quando a origem
    /// deixa de estar em primeiro plano, o overlay não permanece sobre
    /// outros aplicativos sem relação com a sessão.
    pub focused: bool,
    pub state: WindowTrackingState,
    /// Revisão do inventário no momento do snapshot.
    pub revision: u64,
    /// Geração da identidade da janela no momento do snapshot.
    pub identity_generation: u32,
    /// Geração da seleção no momento do snapshot.
    pub selection_generation: u64,
    pub monitor_id: Option<String>,
    pub dpi: u32,
}

/// Geometria atual de uma janela (item 20: `window_get_geometry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometryResponse {
    pub window_id: String,
    pub window_bounds: Bounds,
    pub client_bounds: Bounds,
    pub monitor_id: Option<String>,
    pub dpi: u32,
    pub scale_factor: f64,
}

/// Estado do gerenciador (item 20: `window_get_status`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowManagerStatus {
    pub contract_version: String,
    pub state: String,
    pub revision: u64,
    pub tracked_window_id: Option<String>,
    pub inventory_count: u32,
    pub monitors_count: u32,
    pub reconciliation_interval_ms: u64,
    pub optional_discovery_suspended: bool,
    pub hook_active: bool,
    /// Estado de encerramento do hook (Fase 07.2, item 10): "idle"
    /// (nunca iniciado ou encerramento confirmado), "active" (em execução),
    /// "stopping" (encerramento solicitado, não confirmado) ou "failed" (o
    /// encerramento falhou de forma verificável). Diferencia encerramento
    /// solicitado de encerramento confirmado.
    pub hook_shutdown_state: String,
    pub provider: String,
    pub last_error: Option<String>,
    /// Contexto de DPI Awareness verificado da thread de consulta
    /// ("per_monitor_v2" | "unaware" | "mock" | "unsupported" | "unknown").
    /// Fase 07.1, item 13.
    pub dpi_awareness: String,
    /// Eventos nativos descartados por saturação da fila limitada do hook
    /// (item 8). Quando > 0, o manager executa reconciliação segura.
    pub hook_events_dropped: u64,
}

/// Uma transição da máquina de estados (item 18).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateTransition {
    pub from: Option<WindowTrackingState>,
    pub to: WindowTrackingState,
    pub reason: String,
    pub at: String,
    pub window_id: Option<String>,
    pub revision: u64,
}

/// Diagnóstico do gerenciador (item 20: `window_get_diagnostics`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowDiagnostics {
    pub contract_version: String,
    pub status: WindowManagerStatus,
    pub event_history: Vec<StateTransition>,
    pub recent_errors: Vec<String>,
    pub resource_profile: String,
}

/// Nome de evento Tauri emitido pelo Window Manager (item 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowEventKind {
    InventoryChanged,
    SelectionChanged,
    GeometryChanged,
    StateChanged,
    MonitorChanged,
    TargetLost,
}

/// Payload de um evento `windows://*` (item 21).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowEventPayload {
    pub event: WindowEventKind,
    pub revision: u64,
    pub window_id: Option<String>,
    pub state: Option<WindowTrackingState>,
    pub window: Option<WindowInfo>,
    pub windows: Option<Vec<WindowInfo>>,
    pub monitors: Option<Vec<MonitorInfo>>,
    pub at: String,
}

/// Formata um `SystemTime` como RFC 3339 (UTC).
///
/// Implementação própria (sem dependência de `chrono`): converte dias desde
/// a época civil com o algoritmo de Howard Hinnant.
pub fn format_rfc3339(time: std::time::SystemTime) -> String {
    let secs = time.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let (hh, mm, ss) = (
        secs_of_day / 3_600,
        (secs_of_day % 3_600) / 60,
        secs_of_day % 60,
    );
    format!("{year:04}-{month:02}-{day:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_epoch_is_known() {
        assert_eq!(format_rfc3339(std::time::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn window_id_is_not_the_title() {
        let id = WindowIdentity { hwnd: 1234, pid: 5678, process_start_time: 99, generation: 2 };
        assert_eq!(id.window_id(), "w-1234-5678-2");
    }

    #[test]
    fn classify_operational_state_matrix() {
        // Fase 07.2 (item 11): classificador central único.
        use WindowAvailability::*;
        assert_eq!(
            classify_operational_state(false, true, false, Available, true),
            WindowTrackingState::Tracking
        );
        assert_eq!(
            classify_operational_state(true, true, false, Available, true),
            WindowTrackingState::Minimized
        );
        // Minimizada tem precedência sobre geometria sem área.
        assert_eq!(
            classify_operational_state(true, false, false, Available, false),
            WindowTrackingState::Minimized
        );
        assert_eq!(
            classify_operational_state(false, false, false, Available, true),
            WindowTrackingState::Hidden
        );
        assert_eq!(
            classify_operational_state(false, true, true, Available, true),
            WindowTrackingState::Hidden
        );
        assert_eq!(
            classify_operational_state(false, true, false, Unavailable, true),
            WindowTrackingState::Unavailable
        );
        // Visível, mas sem área utilizável (janela nem cliente têm área).
        assert_eq!(
            classify_operational_state(false, true, false, Available, false),
            WindowTrackingState::Unavailable
        );
    }
}

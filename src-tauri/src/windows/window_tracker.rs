//! Window Tracker — Fase 07 (itens 17–18), revisão Fase 07.1 (itens 8 e 9),
//! revisão Fase 07.2 (itens 10–11).
//!
//! Acompanhamento da janela selecionada com máquina de estados
//! (UNSELECTED → VALIDATING → TRACKING → MINIMIZED/HIDDEN/UNAVAILABLE →
//! LOST/ERROR) e eventos nativos via `SetWinEventHook` fora de contexto,
//! sem injeção no processo observado. A verificação periódica existe só
//! para reconciliação (o manager a dispara); os eventos nativos continuam
//! sendo a fonte principal de mudanças.
//!
//! Minimizada não é encerrada: MINIMIZED e LOST são estados distintos.
//!
//! Fase 07.1 (item 8): o hook usa fila limitada (`sync_channel`, 512
//! eventos), inicialização com timeout, encerramento verificável e faixas
//! de eventos restritas às relevantes. Eventos descartados por saturação
//! são contados (`hook_events_dropped`) — o manager executa reconciliação
//! segura quando há descarte, e eventos de destruição da janela
//! selecionada nunca são descartados silenciosamente.
//!
//! Fase 07.2:
//! - Item 10: encerramento do hook com limite no join (`join_thread_with_timeout`,
//!   sem abandonar a thread em timeout), diagnóstico distinto para falha de
//!   `PostThreadMessageW`, verificação do resultado de `UnhookWinEvent` e
//!   estado de encerramento (`shutdown_state`) — solicitado vs. confirmado.
//! - Item 11: `reclassify` aplica a classificação central do estado
//!   operacional só quando o estado muda (sem transição redundante).

use super::window_errors::{WindowError, WindowResult};
use super::window_types::{format_rfc3339, StateTransition, WindowIdentity, WindowTrackingState};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::SystemTime;

/// Histórico máximo de transições (item 25: até 200 registros).
pub const MAX_HISTORY: usize = 200;

/// Capacidade da fila de eventos nativos do hook (item 8: fila limitada).
pub const HOOK_EVENT_QUEUE_CAPACITY: usize = 512;

/// Tempo máximo de espera pela inicialização do hook (item 8).
pub const HOOK_START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Tempo máximo de espera pelo encerramento da thread do hook (item 10,
/// Fase 07.2): o `join` tem limite — em timeout, o handle é retido para
/// nova tentativa em `stop()` posterior, nunca abandonado.
pub const HOOK_STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Tempo máximo de espera para recolher a thread do hook após uma
/// inicialização malsucedida (item 10, Fase 07.2).
pub const HOOK_START_CLEANUP_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

/// Eventos nativos descartados por saturação da fila do hook.
///
/// Contador global (a fila é alimentada pelo callback estático do Win32).
/// Lido pelo manager (`status`) e zerado por ele após a reconciliação
/// segura. Eventos de destruição da janela selecionada nunca são
/// descartados silenciosamente: qualquer descarte dispara reconciliação.
static HOOK_EVENTS_DROPPED: AtomicU64 = AtomicU64::new(0);

/// Quantos eventos nativos foram descartados por saturação da fila.
pub fn hook_events_dropped() -> u64 {
    HOOK_EVENTS_DROPPED.load(Ordering::SeqCst)
}

/// Zera e devolve o contador de eventos descartados (usado pelo manager).
pub(crate) fn take_hook_events_dropped() -> u64 {
    HOOK_EVENTS_DROPPED.swap(0, Ordering::SeqCst)
}

/// Só usado no Windows (callback do hook) e nos testes — fora do Windows,
/// em build sem testes, não há quem registre descartes.
#[cfg(any(target_os = "windows", test))]
fn record_hook_event_dropped() {
    HOOK_EVENTS_DROPPED.fetch_add(1, Ordering::SeqCst);
}

/// Evento nativo recebido do hook do Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    Moved,
    Resized,
    Minimized,
    Restored,
    Maximized,
    TitleChanged,
    ForegroundChanged,
    Destroyed,
    Hidden,
    Shown,
    LocationChanged,
}

/// Evento nativo com HWND e instante.
#[derive(Debug, Clone, Copy)]
pub struct NativeWindowEvent {
    pub hwnd: u64,
    pub kind: HookEvent,
    pub at_ms: u64,
}

/// Hook de eventos nativos (item 17).
///
/// `stop` é verificável (Fase 07.1, item 8): devolve erro quando a thread
/// de eventos não encerra (pânico) ou o encerramento não pode ser
/// confirmado — o chamador registra o erro em vez de presumir sucesso.
pub trait NativeHook: Send {
    fn start(&mut self, sender: SyncSender<NativeWindowEvent>) -> WindowResult<()>;
    fn stop(&mut self) -> WindowResult<()>;
    fn is_active(&self) -> bool;
    /// Estado de encerramento do hook (Fase 07.2, item 10): "idle"
    /// (nunca iniciado ou encerramento confirmado), "active" (em execução),
    /// "stopping" (encerramento solicitado, não confirmado) ou "failed" (o
    /// encerramento falhou de forma verificável). O padrão "idle" vale
    /// para hooks sem thread própria (ex.: `NoopHook`).
    fn shutdown_state(&self) -> &'static str {
        "idle"
    }
}

/// Resultado de `join_thread_with_timeout` (Fase 07.2, item 10).
pub enum JoinOutcome {
    /// A thread encerrou dentro do limite (`Ok` = retorno normal,
    /// `Err` = pânico).
    Joined(std::thread::Result<()>),
    /// A thread não encerrou no limite — o handle é DEVOLVIDO, nunca
    /// abandonado: o chamador o guarda para nova tentativa posterior.
    TimedOut(std::thread::JoinHandle<()>),
}

/// Aguarda o encerramento de uma thread com limite (Fase 07.2, item 10).
///
/// `JoinHandle::join` não tem timeout; a espera usa sondagem com
/// `is_finished` (intervalo curto, 2 ms, para não atrasar o encerramento
/// confirmado). O handle NÃO é movido para uma thread auxiliar de espera:
/// uma thread auxiliar que recebesse o handle não poderia devolvê-lo em
/// timeout — e o handle precisa ser retido para nova tentativa em
/// `stop()` posterior (divergência documentada da sugestão de
/// thread-espera + canal, que abandonaria o handle em timeout).
pub fn join_thread_with_timeout(
    handle: std::thread::JoinHandle<()>,
    timeout: std::time::Duration,
) -> JoinOutcome {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if handle.is_finished() {
            return JoinOutcome::Joined(handle.join());
        }
        if std::time::Instant::now() >= deadline {
            return JoinOutcome::TimedOut(handle);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Hook inativo (fora do Windows ou sem janela selecionada).
#[derive(Default)]
pub struct NoopHook;

impl NativeHook for NoopHook {
    fn start(&mut self, _sender: SyncSender<NativeWindowEvent>) -> WindowResult<()> {
        Err(WindowError::unsupported_platform())
    }

    fn stop(&mut self) -> WindowResult<()> {
        Ok(())
    }

    fn is_active(&self) -> bool {
        false
    }
}

/// Transições permitidas da máquina de estados (item 18).
///
/// Fase 07.1 (item 9): VALIDATING pode ir direto para MINIMIZED ou HIDDEN
/// — a janela pode já estar minimizada ou oculta no momento da seleção.
pub fn can_transition(from: WindowTrackingState, to: WindowTrackingState) -> bool {
    use WindowTrackingState::*;
    matches!(
        (from, to),
        (Unselected, Validating)
            | (Validating, Tracking)
            | (Validating, Minimized)
            | (Validating, Hidden)
            | (Validating, Unavailable)
            | (Validating, Lost)
            | (Validating, Error)
            | (Validating, Unselected)
            | (Tracking, Minimized)
            | (Tracking, Hidden)
            | (Tracking, Unavailable)
            | (Tracking, Lost)
            | (Tracking, Error)
            | (Tracking, Unselected)
            | (Minimized, Tracking)
            | (Minimized, Hidden)
            | (Minimized, Unavailable)
            | (Minimized, Lost)
            | (Minimized, Error)
            | (Minimized, Unselected)
            | (Hidden, Tracking)
            | (Hidden, Minimized)
            | (Hidden, Unavailable)
            | (Hidden, Lost)
            | (Hidden, Error)
            | (Hidden, Unselected)
            | (Unavailable, Tracking)
            | (Unavailable, Minimized)
            | (Unavailable, Hidden)
            | (Unavailable, Lost)
            | (Unavailable, Error)
            | (Unavailable, Unselected)
            | (Lost, Unselected)
            | (Lost, Validating)
            | (Error, Unselected)
            | (Error, Validating)
    )
}

/// Rastreador da janela selecionada (lógica independente de plataforma).
pub struct WindowTracker {
    state: WindowTrackingState,
    selected: Option<WindowIdentity>,
    history: VecDeque<StateTransition>,
    revision: u64,
}

impl WindowTracker {
    pub fn new() -> Self {
        Self { state: WindowTrackingState::Unselected, selected: None, history: VecDeque::new(), revision: 0 }
    }

    pub fn state(&self) -> WindowTrackingState {
        self.state
    }

    pub fn selected(&self) -> Option<&WindowIdentity> {
        self.selected.as_ref()
    }

    pub fn history(&self) -> &VecDeque<StateTransition> {
        &self.history
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn push_transition(
        &mut self,
        to: WindowTrackingState,
        reason: &str,
        at: SystemTime,
    ) -> WindowResult<StateTransition> {
        if !can_transition(self.state, to) {
            return Err(WindowError::invalid_argument(format!(
                "Transição de estado inválida: {:?} -> {to:?}.",
                self.state
            )));
        }
        self.revision += 1;
        let transition = StateTransition {
            from: Some(self.state),
            to,
            reason: reason.to_string(),
            at: format_rfc3339(at),
            window_id: self.selected.as_ref().map(WindowIdentity::window_id),
            revision: self.revision,
        };
        self.state = to;
        self.history.push_back(transition.clone());
        while self.history.len() > MAX_HISTORY {
            self.history.pop_front();
        }
        Ok(transition)
    }

    /// Inicia a validação de uma janela (UNSELECTED/LOST/ERROR → VALIDATING).
    pub fn select(&mut self, identity: WindowIdentity, at: SystemTime) -> WindowResult<StateTransition> {
        if self.selected.is_some() && self.state != WindowTrackingState::Lost && self.state != WindowTrackingState::Error
        {
            return Err(WindowError::invalid_argument(
                "Já existe uma janela selecionada; remova a seleção antes de selecionar outra.",
            ));
        }
        self.selected = Some(identity);
        self.push_transition(WindowTrackingState::Validating, "Seleção solicitada pelo usuário.", at)
    }

    /// Confirma a identidade validada (VALIDATING → TRACKING).
    pub fn confirm_validated(&mut self, at: SystemTime) -> WindowResult<StateTransition> {
        self.push_transition(WindowTrackingState::Tracking, "Identidade validada.", at)
    }

    /// Confirma a seleção com o estado inicial observado na leitura nativa
    /// mais recente (Fase 07.1, item 9): TRACKING quando válida e
    /// disponível, MINIMIZED quando minimizada, HIDDEN quando oculta,
    /// UNAVAILABLE quando temporariamente inacessível.
    pub fn confirm_with_state(
        &mut self,
        state: WindowTrackingState,
        at: SystemTime,
    ) -> WindowResult<StateTransition> {
        let reason = match state {
            WindowTrackingState::Tracking => "Identidade validada; janela disponível.",
            WindowTrackingState::Minimized => "Identidade validada; janela já minimizada.",
            WindowTrackingState::Hidden => "Identidade validada; janela já oculta.",
            WindowTrackingState::Unavailable => "Identidade validada; janela temporariamente inacessível.",
            _ => "Identidade validada.",
        };
        self.push_transition(state, reason, at)
    }

    /// Aplica um evento nativo ao estado atual.
    ///
    /// Retorna a transição, quando o evento muda o estado. Eventos de
    /// movimento/redimensionamento/título não mudam o estado (só a geometria,
    /// atualizada pelo manager) e retornam `Ok(None)`.
    pub fn apply_native_event(
        &mut self,
        event: NativeWindowEvent,
        at: SystemTime,
    ) -> WindowResult<Option<StateTransition>> {
        use WindowTrackingState::*;
        if self.selected.is_none() {
            return Ok(None);
        }
        let selected_hwnd = self.selected.as_ref().map(|i| i.hwnd).unwrap_or(0);
        if event.hwnd != selected_hwnd {
            return Ok(None);
        }
        let target = match event.kind {
            HookEvent::Minimized => Some(Minimized),
            HookEvent::Restored | HookEvent::Maximized | HookEvent::Shown => Some(Tracking),
            HookEvent::Hidden => Some(Hidden),
            HookEvent::Destroyed => Some(Lost),
            _ => None,
        };
        match target {
            Some(to) if to != self.state => {
                let reason = match event.kind {
                    HookEvent::Minimized => "Janela minimizada.",
                    HookEvent::Restored => "Janela restaurada.",
                    HookEvent::Maximized => "Janela maximizada.",
                    HookEvent::Shown => "Janela exibida novamente.",
                    HookEvent::Hidden => "Janela ocultada.",
                    HookEvent::Destroyed => "Janela encerrada.",
                    _ => "Evento nativo.",
                };
                Ok(Some(self.push_transition(to, reason, at)?))
            }
            _ => Ok(None),
        }
    }

    /// Marca a janela como perdida (encerrada ou identidade perdida).
    pub fn mark_lost(&mut self, reason: &str, at: SystemTime) -> WindowResult<StateTransition> {
        self.push_transition(WindowTrackingState::Lost, reason, at)
    }

    /// Reclassifica o estado operacional a partir de uma releitura nativa
    /// (Fase 07.2, item 11): aplica a transição SÓ quando o estado
    /// classificado difere do atual e a transição é permitida — sem
    /// mudança, não há transição nem evento redundante. LOST, ERROR,
    /// UNSELECTED e VALIDATING ficam fora do classificador e são
    /// rejeitados aqui (decididos por validação/falha, nunca por leitura).
    pub fn reclassify(
        &mut self,
        state: WindowTrackingState,
        at: SystemTime,
    ) -> WindowResult<Option<StateTransition>> {
        use WindowTrackingState::*;
        if state == self.state {
            return Ok(None);
        }
        match state {
            Tracking | Minimized | Hidden | Unavailable => {}
            _ => {
                return Err(WindowError::invalid_argument(format!(
                    "Estado {state:?} fora do classificador operacional (só TRACKING, MINIMIZED, HIDDEN e UNAVAILABLE podem vir de releitura)."
                )));
            }
        }
        Ok(Some(self.push_transition(state, "Estado operacional reclassificado pela releitura nativa.", at)?))
    }

    /// Marca falha interna do gerenciador.
    pub fn mark_error(&mut self, reason: &str, at: SystemTime) -> WindowResult<StateTransition> {
        self.push_transition(WindowTrackingState::Error, reason, at)
    }

    /// Remove a seleção (→ UNSELECTED).
    pub fn deselect(&mut self, at: SystemTime) -> WindowResult<StateTransition> {
        let transition = self.push_transition(WindowTrackingState::Unselected, "Seleção removida.", at)?;
        self.selected = None;
        Ok(transition)
    }
}

// ---------------------------------------------------------------------------
// Hook Win32 (somente Windows): SetWinEventHook fora de contexto.
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
pub struct Win32EventHook {
    thread: Option<std::thread::JoinHandle<()>>,
    thread_id: std::sync::Arc<std::sync::atomic::AtomicU32>,
    active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Estado de encerramento ("idle" | "active" | "stopping" | "failed"),
    /// ver `shutdown_state` (item 10, Fase 07.2).
    shutdown: std::sync::atomic::AtomicU8,
    /// Falha de `UnhookWinEvent` registrada pela thread ao sair (item 10,
    /// Fase 07.2): exposta por `stop()` em vez de ignorada.
    unhook_error: std::sync::Arc<std::sync::Mutex<Option<WindowError>>>,
}

/// Estados de encerramento do hook (item 10, Fase 07.2).
#[cfg(target_os = "windows")]
const HOOK_SHUTDOWN_IDLE: u8 = 0;
#[cfg(target_os = "windows")]
const HOOK_SHUTDOWN_ACTIVE: u8 = 1;
#[cfg(target_os = "windows")]
const HOOK_SHUTDOWN_STOPPING: u8 = 2;
#[cfg(target_os = "windows")]
const HOOK_SHUTDOWN_FAILED: u8 = 3;

#[cfg(target_os = "windows")]
fn shutdown_state_str(state: u8) -> &'static str {
    match state {
        HOOK_SHUTDOWN_ACTIVE => "active",
        HOOK_SHUTDOWN_STOPPING => "stopping",
        HOOK_SHUTDOWN_FAILED => "failed",
        _ => "idle",
    }
}

#[cfg(target_os = "windows")]
static HOOK_SENDER: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::mpsc::SyncSender<NativeWindowEvent>>>> =
    std::sync::OnceLock::new();

/// Desinstala os dois hooks, devolvendo o primeiro erro (item 10, Fase
/// 07.2): o resultado de `UnhookWinEvent` é verificado no caminho de saída
/// da thread — nunca ignorado com `let _ =`. Um hook inválido (falha de
/// `SetWinEventHook`) não é desinstalado.
#[cfg(target_os = "windows")]
fn unhook_event_hooks(
    system: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    object: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
) -> Option<WindowError> {
    use windows::Win32::UI::Accessibility::UnhookWinEvent;
    let mut failure = None;
    unsafe {
        if !system.is_invalid() && !UnhookWinEvent(system).as_bool() {
            failure = Some(WindowError::hook_failed(
                "UnhookWinEvent (sistema) falhou ao encerrar o hook de eventos.",
            ));
        }
        if !object.is_invalid() && !UnhookWinEvent(object).as_bool() {
            failure = Some(WindowError::hook_failed(
                "UnhookWinEvent (objeto) falhou ao encerrar o hook de eventos.",
            ));
        }
    }
    failure
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn win_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: windows::Win32::Foundation::HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time_ms: u32,
) {
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
        EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW,
        EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
        EVENT_SYSTEM_MINIMIZESTART,
    };
    if id_object != 0 {
        return; // OBJID_WINDOW apenas.
    }
    let kind = match event {
        EVENT_OBJECT_LOCATIONCHANGE => HookEvent::LocationChanged,
        EVENT_OBJECT_NAMECHANGE => HookEvent::TitleChanged,
        EVENT_OBJECT_DESTROY => HookEvent::Destroyed,
        EVENT_OBJECT_SHOW => HookEvent::Shown,
        EVENT_OBJECT_HIDE => HookEvent::Hidden,
        EVENT_SYSTEM_MINIMIZESTART => HookEvent::Minimized,
        EVENT_SYSTEM_MINIMIZEEND => HookEvent::Restored,
        EVENT_SYSTEM_FOREGROUND => HookEvent::ForegroundChanged,
        EVENT_OBJECT_CLOAKED => HookEvent::Hidden,
        EVENT_OBJECT_UNCLOAKED => HookEvent::Shown,
        _ => return,
    };
    if let Some(sender) = HOOK_SENDER
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.as_ref().cloned())
    {
        // Fila limitada (item 8): `try_send` nunca bloqueia o callback.
        // Saturação é contada — o manager executa reconciliação segura
        // quando há descarte, em vez de perder eventos silenciosamente.
        let event = NativeWindowEvent {
            hwnd: hwnd.0 as usize as u64,
            kind,
            at_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        };
        if sender.try_send(event).is_err() {
            record_hook_event_dropped();
        }
    }
}

#[cfg(target_os = "windows")]
impl Win32EventHook {
    pub fn new() -> Self {
        Self {
            thread: None,
            thread_id: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0)),
            active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            shutdown: std::sync::atomic::AtomicU8::new(HOOK_SHUTDOWN_IDLE),
            unhook_error: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }
}

#[cfg(target_os = "windows")]
impl NativeHook for Win32EventHook {
    fn start(&mut self, sender: SyncSender<NativeWindowEvent>) -> WindowResult<()> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, MSG,
            PM_NOREMOVE, PM_REMOVE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
        };
        if self.is_active() {
            return Ok(());
        }
        // Inicialização anterior malsucedida pode ter retido o handle da
        // thread (item 10, Fase 07.2): tenta recolhê-la antes de iniciar
        // outra — o handle nunca é abandonado; se a thread ainda não
        // encerrou, a inicialização é recusada em vez de duplicar o hook.
        if let Some(handle) = self.thread.take() {
            match join_thread_with_timeout(handle, HOOK_START_CLEANUP_TIMEOUT) {
                JoinOutcome::Joined(_) => {
                    self.thread_id.store(0, std::sync::atomic::Ordering::SeqCst);
                }
                JoinOutcome::TimedOut(handle) => {
                    self.thread = Some(handle);
                    return Err(WindowError::hook_failed(
                        "o hook anterior ainda está encerrando; aguarde antes de reiniciar.",
                    ));
                }
            }
        }
        // Substitui o remetente em reinícios (o `OnceLock` anterior
        // ignorava o novo remetente e mantinha o antigo, já descartado).
        let mutex = HOOK_SENDER.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(mut guard) = mutex.lock() {
            *guard = Some(sender);
        }
        let thread_id = self.thread_id.clone();
        let active = self.active.clone();
        let cancelled = self.cancelled.clone();
        let unhook_error = self.unhook_error.clone();
        cancelled.store(false, std::sync::atomic::Ordering::SeqCst);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<WindowResult<()>>();
        let handle = std::thread::Builder::new()
            .name("nexa-win-events".to_string())
            .spawn(move || {
                // Registra eventual falha de `UnhookWinEvent` no slot
                // compartilhado (item 10, Fase 07.2): `stop()` a expõe.
                let record_unhook_failure = |err: Option<WindowError>| {
                    if let Some(err) = err {
                        if let Ok(mut slot) = unhook_error.lock() {
                            *slot = Some(err);
                        }
                    }
                };
                // Faixas restritas aos eventos relevantes (item 8): sistema
                // (foreground + minimize) e objeto (destroy/show/hide/
                // location/name/cloaked) — nada de EVENT_MIN..EVENT_MAX.
                let hook_system = unsafe {
                    SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_MINIMIZEEND,
                        windows::Win32::Foundation::HMODULE::default(),
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    )
                };
                if hook_system.is_invalid() {
                    let _ = ready_tx.send(Err(WindowError::hook_failed(
                        "SetWinEventHook (sistema) não retornou um hook válido.",
                    )));
                    return;
                }
                let hook_object = unsafe {
                    SetWinEventHook(
                        EVENT_OBJECT_DESTROY,
                        EVENT_OBJECT_UNCLOAKED,
                        windows::Win32::Foundation::HMODULE::default(),
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    )
                };
                if hook_object.is_invalid() {
                    // Inicialização parcial: desinstala o hook de sistema
                    // já criado (com o resultado verificado, item 10).
                    record_unhook_failure(unhook_event_hooks(hook_system, hook_object));
                    let _ = ready_tx.send(Err(WindowError::hook_failed(
                        "SetWinEventHook (objeto) não retornou um hook válido.",
                    )));
                    return;
                }
                thread_id.store(unsafe { GetCurrentThreadId() }, std::sync::atomic::Ordering::SeqCst);
                if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                    record_unhook_failure(unhook_event_hooks(hook_system, hook_object));
                    return;
                }
                // Prepara a fila de mensagens da thread *antes* de informar
                // inicialização concluída: sem ela, `PostThreadMessageW`
                // de outra thread pode falhar silenciosamente (item 8).
                let mut probe = MSG::default();
                unsafe {
                    let _ = PeekMessageW(&mut probe, HWND::default(), 0, 0, PM_NOREMOVE);
                }
                active.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = ready_tx.send(Ok(()));
                // Loop de mensagens com sondagem: sem ele, os eventos fora
                // de contexto não são entregues. `PeekMessageW` + pausa
                // curta permite encerrar sem depender de `GetMessageW`
                // bloqueante; WM_QUIT ou o sinal de cancelamento encerram.
                let mut msg = MSG::default();
                loop {
                    if !active.load(std::sync::atomic::Ordering::SeqCst)
                        || cancelled.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        break;
                    }
                    let has = unsafe { PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE) };
                    if has.as_bool() {
                        if msg.message == WM_QUIT {
                            break;
                        }
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                }
                record_unhook_failure(unhook_event_hooks(hook_system, hook_object));
                active.store(false, std::sync::atomic::Ordering::SeqCst);
            })
            .map_err(|e| WindowError::hook_failed(format!("não foi possível iniciar a thread de eventos: {e}")))?;
        self.thread = Some(handle);
        // Inicialização com timeout (item 8): sem ele, `recv()` bloqueia
        // para sempre se a thread travar antes de sinalizar.
        let started = match ready_rx.recv_timeout(HOOK_START_TIMEOUT) {
            Ok(result) => result,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // `cancelled` foi movido para a thread: sinaliza pelo campo.
                self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
                Err(WindowError::hook_failed(
                    "tempo esgotado ao inicializar o hook de eventos (5 s).",
                ))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err(WindowError::hook_failed(
                    "thread de eventos encerrada antes de iniciar.",
                ))
            }
        };
        if let Err(err) = started {
            // Inicialização malsucedida (item 10, Fase 07.2): limpa os
            // recursos parcialmente criados — remetente global, id da
            // thread e, quando a thread já encerrou, o handle (join com
            // limite). Uma thread ainda em execução tem o handle retido
            // para nova tentativa em `stop()` posterior; nunca é abandonada.
            if let Some(mutex) = HOOK_SENDER.get() {
                if let Ok(mut guard) = mutex.lock() {
                    *guard = None;
                }
            }
            self.active.store(false, std::sync::atomic::Ordering::SeqCst);
            match self.thread.take() {
                Some(handle) => match join_thread_with_timeout(handle, HOOK_START_CLEANUP_TIMEOUT) {
                    JoinOutcome::Joined(_) => {
                        self.thread_id.store(0, std::sync::atomic::Ordering::SeqCst);
                    }
                    JoinOutcome::TimedOut(handle) => {
                        self.thread = Some(handle);
                        self.shutdown.store(HOOK_SHUTDOWN_STOPPING, std::sync::atomic::Ordering::SeqCst);
                    }
                },
                None => {
                    self.thread_id.store(0, std::sync::atomic::Ordering::SeqCst);
                }
            }
            return Err(err);
        }
        self.shutdown.store(HOOK_SHUTDOWN_ACTIVE, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn stop(&mut self) -> WindowResult<()> {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        self.active.store(false, std::sync::atomic::Ordering::SeqCst);
        self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
        let id = self.thread_id.load(std::sync::atomic::Ordering::SeqCst);
        // Falha de `PostThreadMessageW` gera diagnóstico específico (item
        // 10, Fase 07.2): o pedido de encerramento pode não ter chegado à
        // thread — o loop também observa o sinal de cancelamento, e o
        // join abaixo confirma se o encerramento foi efetivo. O erro só é
        // devolvido após o join, para não perder a confirmação.
        let mut post_error: Option<WindowError> = None;
        if id != 0 {
            if unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_err() {
                post_error = Some(WindowError::hook_failed(
                    "PostThreadMessageW (WM_QUIT) falhou: a thread de eventos pode não ter recebido o pedido de encerramento; o encerramento depende do sinal de cancelamento.",
                ));
            }
        }
        match self.thread.take() {
            Some(handle) => match join_thread_with_timeout(handle, HOOK_STOP_TIMEOUT) {
                JoinOutcome::Joined(Ok(())) => {
                    self.thread_id.store(0, std::sync::atomic::Ordering::SeqCst);
                    if let Some(err) = post_error {
                        self.shutdown.store(HOOK_SHUTDOWN_FAILED, std::sync::atomic::Ordering::SeqCst);
                        return Err(err);
                    }
                    // Falha de `UnhookWinEvent` registrada pela thread ao
                    // sair (item 10, Fase 07.2): exposta aqui, em vez de
                    // presumir o encerramento como sucesso.
                    if let Ok(mut slot) = self.unhook_error.lock() {
                        if let Some(err) = slot.take() {
                            self.shutdown.store(HOOK_SHUTDOWN_FAILED, std::sync::atomic::Ordering::SeqCst);
                            return Err(err);
                        }
                    }
                    self.shutdown.store(HOOK_SHUTDOWN_IDLE, std::sync::atomic::Ordering::SeqCst);
                    Ok(())
                }
                JoinOutcome::Joined(Err(_)) => {
                    self.thread_id.store(0, std::sync::atomic::Ordering::SeqCst);
                    self.shutdown.store(HOOK_SHUTDOWN_FAILED, std::sync::atomic::Ordering::SeqCst);
                    Err(WindowError::hook_failed(
                        "a thread de eventos do hook encerrou com pânico.",
                    ))
                }
                JoinOutcome::TimedOut(handle) => {
                    // Encerramento solicitado, NÃO confirmado (item 10,
                    // Fase 07.2): o handle é guardado para nova tentativa
                    // em `stop()` posterior — a thread nunca é abandonada.
                    self.thread = Some(handle);
                    self.shutdown.store(HOOK_SHUTDOWN_STOPPING, std::sync::atomic::Ordering::SeqCst);
                    Err(WindowError::hook_failed(format!(
                        "tempo esgotado ao encerrar o hook de eventos ({} s); o encerramento não foi confirmado — o handle foi retido para nova tentativa.",
                        HOOK_STOP_TIMEOUT.as_secs()
                    )))
                }
            },
            None => {
                if let Some(err) = post_error {
                    self.shutdown.store(HOOK_SHUTDOWN_FAILED, std::sync::atomic::Ordering::SeqCst);
                    return Err(err);
                }
                self.shutdown.store(HOOK_SHUTDOWN_IDLE, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
        }
    }

    fn is_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn shutdown_state(&self) -> &'static str {
        shutdown_state_str(self.shutdown.load(std::sync::atomic::Ordering::SeqCst))
    }
}

/// Recebe eventos nativos do hook sem bloquear (usado pelo manager).
pub fn drain_hook_events(rx: &Receiver<NativeWindowEvent>) -> Vec<NativeWindowEvent> {
    let mut out = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        out.push(ev);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ident() -> WindowIdentity {
        WindowIdentity { hwnd: 100, pid: 111, process_start_time: 1_000_000, generation: 0 }
    }

    fn ev(kind: HookEvent) -> NativeWindowEvent {
        NativeWindowEvent { hwnd: 100, kind, at_ms: 0 }
    }

    #[test]
    fn minimize_is_not_lost() {
        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        t.confirm_validated(SystemTime::now()).expect("validate");
        let tr = t.apply_native_event(ev(HookEvent::Minimized), SystemTime::now()).expect("evento");
        assert!(tr.is_some());
        assert_eq!(t.state(), WindowTrackingState::Minimized);
        let tr = t.apply_native_event(ev(HookEvent::Restored), SystemTime::now()).expect("evento");
        assert!(tr.is_some());
        assert_eq!(t.state(), WindowTrackingState::Tracking);
    }

    #[test]
    fn destroyed_window_goes_to_lost() {
        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        t.confirm_validated(SystemTime::now()).expect("validate");
        t.apply_native_event(ev(HookEvent::Destroyed), SystemTime::now()).expect("evento");
        assert_eq!(t.state(), WindowTrackingState::Lost);
    }

    #[test]
    fn illegal_transition_is_rejected() {
        let mut t = WindowTracker::new();
        // UNSELECTED -> TRACKING direto não é permitido.
        assert!(t.push_transition(WindowTrackingState::Tracking, "x", SystemTime::now()).is_err());
        assert_eq!(t.state(), WindowTrackingState::Unselected);
    }

    #[test]
    fn move_events_do_not_change_state() {
        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        t.confirm_validated(SystemTime::now()).expect("validate");
        let tr = t.apply_native_event(ev(HookEvent::Moved), SystemTime::now()).expect("evento");
        assert!(tr.is_none());
        assert_eq!(t.state(), WindowTrackingState::Tracking);
    }

    #[test]
    fn events_for_other_windows_are_ignored() {
        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        t.confirm_validated(SystemTime::now()).expect("validate");
        let other = NativeWindowEvent { hwnd: 999, kind: HookEvent::Destroyed, at_ms: 0 };
        let tr = t.apply_native_event(other, SystemTime::now()).expect("evento");
        assert!(tr.is_none());
        assert_eq!(t.state(), WindowTrackingState::Tracking);
    }

    #[test]
    fn validating_can_confirm_as_minimized_or_hidden() {
        // Fase 07.1 (item 9): a janela pode já estar minimizada ou oculta
        // no momento da seleção — o estado inicial reflete a leitura nativa.
        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        let tr = t
            .confirm_with_state(WindowTrackingState::Minimized, SystemTime::now())
            .expect("confirmar minimizada");
        assert_eq!(tr.to, WindowTrackingState::Minimized);
        assert_eq!(t.state(), WindowTrackingState::Minimized);

        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        t.confirm_with_state(WindowTrackingState::Hidden, SystemTime::now())
            .expect("confirmar oculta");
        assert_eq!(t.state(), WindowTrackingState::Hidden);

        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        t.confirm_with_state(WindowTrackingState::Tracking, SystemTime::now())
            .expect("confirmar tracking");
        assert_eq!(t.state(), WindowTrackingState::Tracking);
    }

    #[test]
    fn dropped_events_counter_is_observable() {
        // Fase 07.1 (item 8): o contador começa em zero e pode ser zerado
        // (o manager o consome ao executar a reconciliação segura).
        assert_eq!(hook_events_dropped(), 0);
        record_hook_event_dropped();
        assert_eq!(hook_events_dropped(), 1);
        assert_eq!(take_hook_events_dropped(), 1);
        assert_eq!(hook_events_dropped(), 0);
    }

    #[test]
    fn noop_hook_stop_is_verifiable() {
        let mut hook = NoopHook;
        assert!(hook.stop().is_ok());
        assert!(!hook.is_active());
    }

    #[test]
    fn noop_hook_shutdown_state_is_idle() {
        // Fase 07.2 (item 10): hook sem thread própria relata "idle".
        let hook = NoopHook;
        assert_eq!(hook.shutdown_state(), "idle");
    }

    #[test]
    fn reclassify_only_transitions_when_different() {
        // Fase 07.2 (item 11): sem mudança de estado, nenhuma transição
        // (e nenhum evento redundante); LOST/ERROR fora do classificador.
        let mut t = WindowTracker::new();
        t.select(ident(), SystemTime::now()).expect("select");
        t.confirm_validated(SystemTime::now()).expect("validate");
        let history = t.history().len();
        assert!(t
            .reclassify(WindowTrackingState::Tracking, SystemTime::now())
            .expect("reclassificar")
            .is_none());
        assert_eq!(t.history().len(), history);
        let tr = t
            .reclassify(WindowTrackingState::Minimized, SystemTime::now())
            .expect("reclassificar")
            .expect("transição");
        assert_eq!(tr.to, WindowTrackingState::Minimized);
        assert_eq!(t.state(), WindowTrackingState::Minimized);
        assert!(t.reclassify(WindowTrackingState::Lost, SystemTime::now()).is_err());
        assert!(t.reclassify(WindowTrackingState::Error, SystemTime::now()).is_err());
        assert!(t.reclassify(WindowTrackingState::Unselected, SystemTime::now()).is_err());
    }

    #[test]
    fn join_with_timeout_returns_fast_thread_result() {
        // Fase 07.2 (item 10): thread rápida encerra dentro do limite.
        let handle = std::thread::spawn(|| {});
        assert!(matches!(
            join_thread_with_timeout(handle, std::time::Duration::from_secs(1)),
            JoinOutcome::Joined(Ok(()))
        ));
    }

    #[test]
    fn join_with_timeout_reports_panic() {
        // Fase 07.2 (item 10): pânico da thread é devolvido, não perdido.
        let handle = std::thread::spawn(|| panic!("pânico de teste"));
        assert!(matches!(
            join_thread_with_timeout(handle, std::time::Duration::from_secs(1)),
            JoinOutcome::Joined(Err(_))
        ));
    }

    #[test]
    fn join_with_timeout_keeps_slow_thread_handle_for_retry() {
        // Fase 07.2 (item 10): em timeout, o handle é DEVOLVIDO para nova
        // tentativa — a thread nunca é abandonada.
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            let _ = rx.recv();
        });
        let started = std::time::Instant::now();
        let outcome = join_thread_with_timeout(handle, std::time::Duration::from_millis(100));
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "o join com limite não esperou além do timeout");
        let handle = match outcome {
            JoinOutcome::TimedOut(handle) => handle,
            JoinOutcome::Joined(_) => panic!("esperava timeout com a thread lenta"),
        };
        tx.send(()).expect("sinalizar encerramento");
        assert!(matches!(
            join_thread_with_timeout(handle, std::time::Duration::from_secs(2)),
            JoinOutcome::Joined(Ok(()))
        ));
    }
}

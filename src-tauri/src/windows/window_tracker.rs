//! Window Tracker — Fase 07 (itens 17–18).
//!
//! Acompanhamento da janela selecionada com máquina de estados
//! (UNSELECTED → VALIDATING → TRACKING → MINIMIZED/HIDDEN/UNAVAILABLE →
//! LOST/ERROR) e eventos nativos via `SetWinEventHook` fora de contexto,
//! sem injeção no processo observado. A verificação periódica existe só
//! para reconciliação (o manager a dispara); os eventos nativos continuam
//! sendo a fonte principal de mudanças.
//!
//! Minimizada não é encerrada: MINIMIZED e LOST são estados distintos.

use super::window_errors::{WindowError, WindowResult};
use super::window_types::{format_rfc3339, StateTransition, WindowIdentity, WindowTrackingState};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::time::SystemTime;

/// Histórico máximo de transições (item 25: até 200 registros).
pub const MAX_HISTORY: usize = 200;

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
pub trait NativeHook: Send {
    fn start(&mut self, sender: Sender<NativeWindowEvent>) -> WindowResult<()>;
    fn stop(&mut self);
    fn is_active(&self) -> bool;
}

/// Hook inativo (fora do Windows ou sem janela selecionada).
#[derive(Default)]
pub struct NoopHook;

impl NativeHook for NoopHook {
    fn start(&mut self, _sender: Sender<NativeWindowEvent>) -> WindowResult<()> {
        Err(WindowError::unsupported_platform())
    }

    fn stop(&mut self) {}

    fn is_active(&self) -> bool {
        false
    }
}

/// Transições permitidas da máquina de estados (item 18).
pub fn can_transition(from: WindowTrackingState, to: WindowTrackingState) -> bool {
    use WindowTrackingState::*;
    matches!(
        (from, to),
        (Unselected, Validating)
            | (Validating, Tracking)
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
}

#[cfg(target_os = "windows")]
static HOOK_SENDER: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<NativeWindowEvent>>> =
    std::sync::OnceLock::new();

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
    if let Some(sender) = HOOK_SENDER.get().and_then(|m| m.lock().ok()) {
        let _ = sender.send(NativeWindowEvent {
            hwnd: hwnd.0 as usize as u64,
            kind,
            at_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        });
    }
}

#[cfg(target_os = "windows")]
impl Win32EventHook {
    pub fn new() -> Self {
        Self {
            thread: None,
            thread_id: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0)),
            active: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

#[cfg(target_os = "windows")]
impl NativeHook for Win32EventHook {
    fn start(&mut self, sender: Sender<NativeWindowEvent>) -> WindowResult<()> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, TranslateMessage, EVENT_MAX, EVENT_MIN, MSG,
            WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
        };
        if self.is_active() {
            return Ok(());
        }
        let _ = HOOK_SENDER.set(std::sync::Mutex::new(sender));
        let thread_id = self.thread_id.clone();
        let active = self.active.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<WindowResult<()>>();
        let handle = std::thread::Builder::new()
            .name("nexa-win-events".to_string())
            .spawn(move || {
                let hook = unsafe {
                    SetWinEventHook(
                        EVENT_MIN,
                        EVENT_MAX,
                        windows::Win32::Foundation::HMODULE::default(),
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    )
                };
                if hook.is_invalid() {
                    let _ = ready_tx.send(Err(WindowError::hook_failed(
                        "SetWinEventHook não retornou um hook válido.",
                    )));
                    return;
                }
                thread_id.store(unsafe { GetCurrentThreadId() }, std::sync::atomic::Ordering::SeqCst);
                active.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = ready_tx.send(Ok(()));
                // Loop de mensagens da thread: sem ele, os eventos
                // fora de contexto não são entregues. 0 = WM_QUIT,
                // -1 = erro: ambos encerram o loop.
                let mut msg = MSG::default();
                loop {
                    let ret = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) };
                    if ret.0 <= 0 {
                        break;
                    }
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                unsafe {
                    let _ = UnhookWinEvent(hook);
                }
                active.store(false, std::sync::atomic::Ordering::SeqCst);
            })
            .map_err(|e| WindowError::hook_failed(format!("não foi possível iniciar a thread de eventos: {e}")))?;
        self.thread = Some(handle);
        ready_rx.recv().map_err(|_| WindowError::hook_failed("thread de eventos encerrada antes de iniciar"))??;
        Ok(())
    }

    fn stop(&mut self) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        let id = self.thread_id.load(std::sync::atomic::Ordering::SeqCst);
        if id != 0 {
            unsafe {
                let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.active.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    fn is_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::SeqCst)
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
}

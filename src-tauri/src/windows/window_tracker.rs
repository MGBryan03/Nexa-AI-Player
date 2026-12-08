//! Window Tracker — Fase 07 (itens 17–18), revisão Fase 07.1 (itens 8 e 9).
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
}

#[cfg(target_os = "windows")]
static HOOK_SENDER: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::SyncSender<NativeWindowEvent>>> =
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
        }
    }
}

#[cfg(target_os = "windows")]
impl NativeHook for Win32EventHook {
    fn start(&mut self, sender: SyncSender<NativeWindowEvent>) -> WindowResult<()> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, MSG,
            PM_NOREMOVE, PM_REMOVE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
        };
        if self.is_active() {
            return Ok(());
        }
        // Substitui o remetente em reinícios (o `OnceLock` anterior
        // ignorava o novo remetente e mantinha o antigo, já descartado).
        let mutex = HOOK_SENDER.get_or_init(|| std::sync::Mutex::new(sender.clone()));
        if let Ok(mut guard) = mutex.lock() {
            *guard = sender;
        }
        let thread_id = self.thread_id.clone();
        let active = self.active.clone();
        let cancelled = self.cancelled.clone();
        cancelled.store(false, std::sync::atomic::Ordering::SeqCst);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<WindowResult<()>>();
        let handle = std::thread::Builder::new()
            .name("nexa-win-events".to_string())
            .spawn(move || {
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
                    unsafe {
                        let _ = UnhookWinEvent(hook_system);
                    }
                    let _ = ready_tx.send(Err(WindowError::hook_failed(
                        "SetWinEventHook (objeto) não retornou um hook válido.",
                    )));
                    return;
                }
                thread_id.store(unsafe { GetCurrentThreadId() }, std::sync::atomic::Ordering::SeqCst);
                if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                    unsafe {
                        let _ = UnhookWinEvent(hook_system);
                        let _ = UnhookWinEvent(hook_object);
                    }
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
                unsafe {
                    let _ = UnhookWinEvent(hook_system);
                    let _ = UnhookWinEvent(hook_object);
                }
                active.store(false, std::sync::atomic::Ordering::SeqCst);
            })
            .map_err(|e| WindowError::hook_failed(format!("não foi possível iniciar a thread de eventos: {e}")))?;
        self.thread = Some(handle);
        // Inicialização com timeout (item 8): sem ele, `recv()` bloqueia
        // para sempre se a thread travar antes de sinalizar.
        match ready_rx.recv_timeout(HOOK_START_TIMEOUT) {
            Ok(result) => result?,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // `cancelled` foi movido para a thread: sinaliza pelo campo.
                self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
                return Err(WindowError::hook_failed(
                    "tempo esgotado ao inicializar o hook de eventos (5 s).",
                ));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(WindowError::hook_failed(
                    "thread de eventos encerrada antes de iniciar.",
                ));
            }
        }
        Ok(())
    }

    fn stop(&mut self) -> WindowResult<()> {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        self.active.store(false, std::sync::atomic::Ordering::SeqCst);
        self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
        let id = self.thread_id.load(std::sync::atomic::Ordering::SeqCst);
        if id != 0 {
            // O resultado é verificado (item 8): uma falha aqui significa
            // que a thread pode não receber o pedido de encerramento — o
            // loop também observa o sinal de cancelamento e o `join`
            // abaixo confirma o encerramento.
            if unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_err() {
                // Não retorna erro ainda: o join decide se o encerramento
                // foi efetivo.
            }
        }
        match self.thread.take() {
            Some(handle) => match handle.join() {
                Ok(()) => Ok(()),
                Err(_) => Err(WindowError::hook_failed(
                    "a thread de eventos do hook encerrou com pânico.",
                )),
            },
            None => Ok(()),
        }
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
}

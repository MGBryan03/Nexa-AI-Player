use futures_util::{SinkExt, StreamExt};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::{Mutex as AsyncMutex, Notify},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, http::HeaderValue, Message},
};

pub const BACKEND_HOST: &str = "127.0.0.1";
pub const BACKEND_PORT: u16 = 8765;
pub const EXPECTED_BACKEND_VERSION: &str = "0.4.1";
pub const EXPECTED_PROTOCOL_VERSION: &str = "0.4.1";
pub const MAX_LOG_ENTRIES: usize = 500;
pub const MAX_RECONNECT_ATTEMPTS: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectionState {
    Disconnected,
    Starting,
    Connecting,
    Connected,
    Reconnecting,
    Error,
    Stopping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendDiagnosticIssue {
    pub code: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub action_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendLogEntry {
    pub id: u64,
    pub timestamp_ms: u64,
    pub source: String,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendBridgeSnapshot {
    pub state: ConnectionState,
    pub managed_pid: Option<u32>,
    pub instance_id: Option<String>,
    pub backend_version: Option<String>,
    pub expected_version: String,
    pub host: String,
    pub port: u16,
    pub http_latency_ms: Option<u64>,
    pub ws_connected: bool,
    pub reconnect_attempts: u32,
    pub last_error: Option<BackendDiagnosticIssue>,
    pub last_telemetry: Option<Value>,
    pub last_updated_ms: u64,
}

#[derive(Debug, Deserialize)]
struct RootIdentityPayload {
    name: String,
    version: String,
}

#[derive(Debug, Deserialize)]
struct HealthIdentityPayload {
    version: String,
    #[serde(default)]
    protocol_version: String,
    instance_id: String,
    pid: u32,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn sanitize_log_line(raw: &str, session_token: Option<&str>) -> String {
    let mut cleaned = raw.trim().to_string();
    if let Some(tok) = session_token {
        if !tok.is_empty() {
            cleaned = cleaned.replace(tok, "[REDACTED]");
        }
    }
    if cleaned.len() > 1500 {
        let mut end = 1500;
        while !cleaned.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        cleaned.truncate(end);
        cleaned.push_str("...[truncated]");
    }
    cleaned
}

pub fn is_ipv4_port_available(port: u16) -> bool {
    TcpListener::bind((BACKEND_HOST, port)).is_ok()
}

pub fn is_local_port_in_use(port: u16) -> bool {
    !is_ipv4_port_available(port)
}

pub fn validate_backend_version(version: &str) -> Result<(), BackendDiagnosticIssue> {
    if version.trim() != EXPECTED_BACKEND_VERSION {
        return Err(BackendDiagnosticIssue {
            code: "VERSION_MISMATCH".into(),
            severity: "error".into(),
            title: "Versão incompatível do backend".into(),
            detail: format!(
                "Esperada versão {}, mas o backend respondeu {}.",
                EXPECTED_BACKEND_VERSION, version
            ),
            action_hint: "Atualize o ambiente Python com 'bun run backend:setup'.".into(),
        });
    }
    Ok(())
}

pub fn resolve_backend_paths() -> Result<(PathBuf, PathBuf), BackendDiagnosticIssue> {
    let mut candidates: Vec<(PathBuf, PathBuf)> = Vec::new();

    if let Ok(cwd) = std::env::current_dir() {
        for base in [cwd.clone(), cwd.parent().map(Path::to_path_buf).unwrap_or(cwd)] {
            let py = if cfg!(windows) {
                base.join("backend").join(".venv").join("Scripts").join("python.exe")
            } else {
                base.join("backend").join(".venv").join("bin").join("python")
            };
            let script = base.join("backend").join("run.py");
            candidates.push((py, script));
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let py = if cfg!(windows) {
                dir.join("backend").join(".venv").join("Scripts").join("python.exe")
            } else {
                dir.join("backend").join(".venv").join("bin").join("python")
            };
            let script = dir.join("backend").join("run.py");
            candidates.push((py, script));
        }
    }

    for (py, script) in candidates {
        if py.is_file() && script.is_file() {
            return Ok((py, script));
        }
    }

    Err(BackendDiagnosticIssue {
        code: "PYTHON_MISSING".into(),
        severity: "error".into(),
        title: "Interpretador Python 3.11 não encontrado".into(),
        detail: "O ambiente virtual 'backend/.venv' ou 'backend/run.py' não foi localizado.".into(),
        action_hint: "Execute 'bun run backend:setup' na raiz do projeto para preparar o ambiente Python.".into(),
    })
}

struct InnerBridge {
    state: ConnectionState,
    child: Option<Child>,
    managed_pid: Option<u32>,
    instance_id: Option<String>,
    session_token: Option<String>,
    backend_version: Option<String>,
    http_latency_ms: Option<u64>,
    ws_connected: bool,
    reconnect_attempts: u32,
    last_error: Option<BackendDiagnosticIssue>,
    last_telemetry: Option<Value>,
    last_updated_ms: u64,
    logs: VecDeque<BackendLogEntry>,
    next_log_id: u64,
}

impl Drop for InnerBridge {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
    }
}

#[derive(Clone)]
pub struct BackendBridge {
    inner: Arc<Mutex<InnerBridge>>,
    lifecycle_lock: Arc<AsyncMutex<()>>,
    stop_signal: Arc<Notify>,
    http: reqwest::Client,
}

impl BackendBridge {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .no_proxy()
            .build()
            .expect("Falha ao construir cliente HTTP local");

        Self {
            inner: Arc::new(Mutex::new(InnerBridge {
                state: ConnectionState::Disconnected,
                child: None,
                managed_pid: None,
                instance_id: None,
                session_token: None,
                backend_version: None,
                http_latency_ms: None,
                ws_connected: false,
                reconnect_attempts: 0,
                last_error: None,
                last_telemetry: None,
                last_updated_ms: now_epoch_ms(),
                logs: VecDeque::with_capacity(MAX_LOG_ENTRIES),
                next_log_id: 1,
            })),
            lifecycle_lock: Arc::new(AsyncMutex::new(())),
            stop_signal: Arc::new(Notify::new()),
            http,
        }
    }

    pub fn snapshot(&self) -> BackendBridgeSnapshot {
        let guard = self.inner.lock().unwrap();
        BackendBridgeSnapshot {
            state: guard.state,
            managed_pid: guard.managed_pid,
            instance_id: guard.instance_id.clone(),
            backend_version: guard.backend_version.clone(),
            expected_version: EXPECTED_BACKEND_VERSION.to_string(),
            host: BACKEND_HOST.to_string(),
            port: BACKEND_PORT,
            http_latency_ms: guard.http_latency_ms,
            ws_connected: guard.ws_connected,
            reconnect_attempts: guard.reconnect_attempts,
            last_error: guard.last_error.clone(),
            last_telemetry: guard.last_telemetry.clone(),
            last_updated_ms: guard.last_updated_ms,
        }
    }

    pub fn recent_logs(&self, limit: usize) -> Vec<BackendLogEntry> {
        let guard = self.inner.lock().unwrap();
        let take = limit.clamp(1, MAX_LOG_ENTRIES);
        guard.logs.iter().rev().take(take).cloned().collect::<Vec<_>>().into_iter().rev().collect()
    }

    fn push_log(&self, app: Option<&AppHandle>, source: &str, level: &str, raw_msg: &str) {
        let entry = {
            let mut guard = self.inner.lock().unwrap();
            let clean = sanitize_log_line(raw_msg, guard.session_token.as_deref());
            if clean.is_empty() {
                return;
            }
            if guard.logs.len() >= MAX_LOG_ENTRIES {
                guard.logs.pop_front();
            }
            let entry = BackendLogEntry {
                id: guard.next_log_id,
                timestamp_ms: now_epoch_ms(),
                source: source.to_string(),
                level: level.to_uppercase(),
                message: clean,
            };
            guard.next_log_id += 1;
            guard.logs.push_back(entry.clone());
            entry
        };
        if let Some(handle) = app {
            let _ = handle.emit("nexa://backend-log", &entry);
        }
    }

    fn transition(
        &self,
        app: Option<&AppHandle>,
        new_state: ConnectionState,
        error: Option<BackendDiagnosticIssue>,
    ) {
        let snap = {
            let mut guard = self.inner.lock().unwrap();
            guard.state = new_state;
            guard.last_error = error;
            guard.last_updated_ms = now_epoch_ms();
            if matches!(new_state, ConnectionState::Disconnected | ConnectionState::Error | ConnectionState::Stopping) {
                guard.ws_connected = false;
            }
            BackendBridgeSnapshot {
                state: guard.state,
                managed_pid: guard.managed_pid,
                instance_id: guard.instance_id.clone(),
                backend_version: guard.backend_version.clone(),
                expected_version: EXPECTED_BACKEND_VERSION.to_string(),
                host: BACKEND_HOST.to_string(),
                port: BACKEND_PORT,
                http_latency_ms: guard.http_latency_ms,
                ws_connected: guard.ws_connected,
                reconnect_attempts: guard.reconnect_attempts,
                last_error: guard.last_error.clone(),
                last_telemetry: guard.last_telemetry.clone(),
                last_updated_ms: guard.last_updated_ms,
            }
        };
        if let Some(handle) = app {
            let _ = handle.emit("nexa://backend-state", &snap);
        }
    }

    async fn classify_occupied_port(&self) -> BackendDiagnosticIssue {
        let root_url = format!("http://{}:{}/", BACKEND_HOST, BACKEND_PORT);
        if let Ok(resp) = self.http.get(&root_url).send().await {
            if let Ok(val) = resp.json().await {
                let v: serde_json::Value = val;
                let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("");
                let ver = v.get("version").and_then(|x| x.as_str()).unwrap_or("desconhecida");
                if name.to_lowercase().contains("nexa") {
                    return BackendDiagnosticIssue {
                        code: "PORT_OCCUPIED_BY_OTHER_INSTANCE".into(),
                        severity: "error".into(),
                        title: format!("Outra instância do Nexa AI Player já usa a porta {}", BACKEND_PORT),
                        detail: format!("Existe um backend Nexa ativo (v{}) em 127.0.0.1:{} com outro token de sessão. O desktop não assume sessões de instâncias antigas.", ver, BACKEND_PORT),
                        action_hint: "Feche a instância anterior do Nexa AI Player ou encerre o processo residual antes de reconectar.".into(),
                    };
                }
            }
        }
        BackendDiagnosticIssue {
            code: "PORT_OCCUPIED".into(),
            severity: "error".into(),
            title: format!("Porta local {} já está em uso", BACKEND_PORT),
            detail: "Outro processo já ocupa 127.0.0.1:8765. O Nexa não encerra processos de terceiros automaticamente.".into(),
            action_hint: "Feche o processo externo que está usando a porta 8765 e clique em Reconectar.".into(),
        }
    }

    pub async fn start_managed(&self, app: Option<AppHandle>) -> Result<BackendBridgeSnapshot, BackendDiagnosticIssue> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        self.start_managed_inner(app).await
    }

    async fn start_managed_inner(&self, app: Option<AppHandle>) -> Result<BackendBridgeSnapshot, BackendDiagnosticIssue> {
        {
            let guard = self.inner.lock().unwrap();
            if matches!(
                guard.state,
                ConnectionState::Starting | ConnectionState::Connecting | ConnectionState::Connected | ConnectionState::Reconnecting
            ) {
                return Ok(self.snapshot());
            }
        }

        self.transition(app.as_ref(), ConnectionState::Starting, None);
        self.push_log(app.as_ref(), "rust.orchestrator", "INFO", "Iniciando validação do ambiente Python...");

        let (python_exe, run_script) = match resolve_backend_paths() {
            Ok(paths) => paths,
            Err(issue) => {
                self.push_log(app.as_ref(), "rust.orchestrator", "ERROR", &issue.detail);
                self.transition(app.as_ref(), ConnectionState::Error, Some(issue.clone()));
                return Err(issue);
            }
        };

        if !is_ipv4_port_available(BACKEND_PORT) {
            let issue = self.classify_occupied_port().await;
            self.push_log(app.as_ref(), "rust.orchestrator", "ERROR", &issue.detail);
            self.transition(app.as_ref(), ConnectionState::Error, Some(issue.clone()));
            return Err(issue);
        }

        let token = generate_session_token();
        let backend_dir = run_script.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();

        let mut cmd = Command::new(&python_exe);
        cmd.arg(&run_script)
            .current_dir(&backend_dir)
            .env("NEXA_SESSION_TOKEN", &token)
            .env("PYTHONUNBUFFERED", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let issue = BackendDiagnosticIssue {
                    code: "SPAWN_FAILED".into(),
                    severity: "error".into(),
                    title: "Falha ao iniciar processo Python".into(),
                    detail: format!("Não foi possível executar o interpretador local: {}", err),
                    action_hint: "Verifique permissões e integridade de backend/.venv.".into(),
                };
                self.push_log(app.as_ref(), "rust.orchestrator", "ERROR", &issue.detail);
                self.transition(app.as_ref(), ConnectionState::Error, Some(issue.clone()));
                return Err(issue);
            }
        };

        let pid = child.id();
        if let Some(stdout) = child.stdout.take() {
            let bridge_clone = self.clone();
            let app_clone = app.clone();
            tauri::async_runtime::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    bridge_clone.push_log(app_clone.as_ref(), "python.stdout", "INFO", &line);
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let bridge_clone = self.clone();
            let app_clone = app.clone();
            tauri::async_runtime::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    bridge_clone.push_log(app_clone.as_ref(), "python.stderr", "WARN", &line);
                }
            });
        }

        {
            let mut guard = self.inner.lock().unwrap();
            guard.child = Some(child);
            guard.managed_pid = pid;
            guard.instance_id = None;
            guard.session_token = Some(token.clone());
            guard.reconnect_attempts = 0;
        }

        self.push_log(
            app.as_ref(),
            "rust.orchestrator",
            "INFO",
            &format!("Processo Python iniciado (PID={:?}). Aguardando readiness...", pid),
        );
        self.transition(app.as_ref(), ConnectionState::Connecting, None);

        let deadline = Instant::now() + Duration::from_secs(8);
        let mut verified = false;
        while Instant::now() < deadline {
            if let Ok(ok) = self.verify_identity_and_health(&token, pid).await {
                if ok {
                    verified = true;
                    break;
                }
            }
            sleep(Duration::from_millis(250)).await;
        }

        if !verified {
            let issue = {
                let guard = self.inner.lock().unwrap();
                guard.last_error.clone().unwrap_or_else(|| BackendDiagnosticIssue {
                    code: "STARTUP_TIMEOUT".into(),
                    severity: "error".into(),
                    title: "Tempo esgotado aguardando o backend Python".into(),
                    detail: "O backend não respondeu em 127.0.0.1:8765 dentro de 8 segundos.".into(),
                    action_hint: "Consulte os logs sanitizados na Central de Diagnóstico.".into(),
                })
            };
            self.stop_managed_inner(app.clone()).await;
            self.transition(app.as_ref(), ConnectionState::Error, Some(issue.clone()));
            return Err(issue);
        }

        self.transition(app.as_ref(), ConnectionState::Connected, None);
        self.push_log(app.as_ref(), "rust.orchestrator", "INFO", "Handshake autenticado concluído com sucesso.");

        let bridge_ws = self.clone();
        let app_ws = app.clone();
        tauri::async_runtime::spawn(async move {
            bridge_ws.run_ws_supervisor(app_ws).await;
        });

        Ok(self.snapshot())
    }

    async fn verify_identity_and_health(&self, token: &str, expected_pid: Option<u32>) -> Result<bool, ()> {
        let root_url = format!("http://{}:{}/", BACKEND_HOST, BACKEND_PORT);
        let t0 = Instant::now();
        let root_resp = self.http.get(&root_url).send().await.map_err(|_| ())?;
        if !root_resp.status().is_success() {
            return Ok(false);
        }
        let identity: RootIdentityPayload = root_resp.json().await.map_err(|_| ())?;
        if !identity.name.to_lowercase().contains("nexa") {
            return Ok(false);
        }
        if let Err(version_issue) = validate_backend_version(&identity.version) {
            let mut guard = self.inner.lock().unwrap();
            guard.backend_version = Some(identity.version);
            guard.last_error = Some(version_issue);
            return Ok(false);
        }

        let health_url = format!("http://{}:{}/api/v1/health", BACKEND_HOST, BACKEND_PORT);
        let health_resp = self
            .http
            .get(&health_url)
            .header("X-Nexa-Token", token)
            .send()
            .await
            .map_err(|_| ())?;

        if health_resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            let mut guard = self.inner.lock().unwrap();
            guard.last_error = Some(BackendDiagnosticIssue {
                code: "AUTH_REJECTED".into(),
                severity: "error".into(),
                title: "Falha de autenticação entre processos".into(),
                detail: "O backend rejeitou o token de sessão enviado pelo Rust.".into(),
                action_hint: "Reinicie o backend pela Central de Diagnóstico.".into(),
            });
            return Ok(false);
        }

        if !health_resp.status().is_success() {
            return Ok(false);
        }

        let health_info: HealthIdentityPayload = health_resp.json().await.map_err(|_| ())?;
        if !health_info.protocol_version.is_empty() && health_info.protocol_version.trim() != EXPECTED_PROTOCOL_VERSION {
            let mut guard = self.inner.lock().unwrap();
            guard.last_error = Some(BackendDiagnosticIssue {
                code: "PROTOCOL_MISMATCH".into(),
                severity: "error".into(),
                title: "Versão de protocolo incompatível".into(),
                detail: format!(
                    "Esperado protocolo {}, mas o backend respondeu {}.",
                    EXPECTED_PROTOCOL_VERSION, health_info.protocol_version
                ),
                action_hint: "Execute 'bun run backend:setup' para sincronizar o backend.".into(),
            });
            return Ok(false);
        }

        if let Some(exp_pid) = expected_pid {
            if health_info.pid != exp_pid {
                let mut guard = self.inner.lock().unwrap();
                guard.last_error = Some(BackendDiagnosticIssue {
                    code: "PID_MISMATCH".into(),
                    severity: "error".into(),
                    title: "Conflito de identidade de processo".into(),
                    detail: format!(
                        "O servidor em 127.0.0.1:{} pertence ao PID {}, diferente do processo iniciado ({}).",
                        BACKEND_PORT, health_info.pid, exp_pid
                    ),
                    action_hint: "Encerre instâncias anteriores do Nexa AI Player.".into(),
                });
                return Ok(false);
            }
        }

        let latency = t0.elapsed().as_millis() as u64;
        let mut guard = self.inner.lock().unwrap();
        guard.backend_version = Some(health_info.version);
        guard.instance_id = Some(health_info.instance_id);
        guard.http_latency_ms = Some(latency);
        Ok(true)
    }

    pub async fn fetch_authenticated_get(&self, allowed_path: &str) -> Result<Value, BackendDiagnosticIssue> {
        const ALLOWED_PATHS: &[&str] = &[
            "/api/v1/health",
            "/api/v1/system/info",
            "/api/v1/system/metrics",
            "/api/v1/services",
        ];
        if !ALLOWED_PATHS.contains(&allowed_path) {
            return Err(BackendDiagnosticIssue {
                code: "FORBIDDEN_OPERATION".into(),
                severity: "error".into(),
                title: "Operação HTTP não permitida".into(),
                detail: format!("O endpoint '{}' não faz parte da lista explícita permitida.", allowed_path),
                action_hint: "Utilize apenas endpoints registrados no contrato IPC.".into(),
            });
        }

        let token = {
            let guard = self.inner.lock().unwrap();
            guard.session_token.clone()
        }
        .ok_or_else(|| BackendDiagnosticIssue {
            code: "BACKEND_UNAVAILABLE".into(),
            severity: "warning".into(),
            title: "Backend não conectado".into(),
            detail: "Nenhuma sessão autenticada ativa no momento.".into(),
            action_hint: "Inicie ou reconecte o backend.".into(),
        })?;

        let url = format!("http://{}:{}{}", BACKEND_HOST, BACKEND_PORT, allowed_path);
        let t0 = Instant::now();
        let resp = self
            .http
            .get(&url)
            .header("X-Nexa-Token", token)
            .send()
            .await
            .map_err(|e| BackendDiagnosticIssue {
                code: "HTTP_UNREACHABLE".into(),
                severity: "error".into(),
                title: "Falha de comunicação HTTP local".into(),
                detail: format!("Erro ao consultar {}: {}", allowed_path, e),
                action_hint: "Verifique o estado do processo Python na Central de Diagnóstico.".into(),
            })?;

        let latency = t0.elapsed().as_millis() as u64;
        {
            let mut guard = self.inner.lock().unwrap();
            guard.http_latency_ms = Some(latency);
        }

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(BackendDiagnosticIssue {
                code: "AUTH_REJECTED".into(),
                severity: "error".into(),
                title: "Token de sessão inválido".into(),
                detail: "A requisição autenticada foi rejeitada com HTTP 401.".into(),
                action_hint: "Reinicie o backend para renovar a credencial de sessão.".into(),
            });
        }

        if !resp.status().is_success() {
            return Err(BackendDiagnosticIssue {
                code: "HTTP_STATUS_ERROR".into(),
                severity: "error".into(),
                title: format!("Erro HTTP {}", resp.status().as_u16()),
                detail: format!("Resposta inesperada em {}.", allowed_path),
                action_hint: "Verifique os logs sanitizados do backend.".into(),
            });
        }

        resp.json::<Value>().await.map_err(|_| BackendDiagnosticIssue {
            code: "INVALID_JSON".into(),
            severity: "error".into(),
            title: "Resposta inválida do backend".into(),
            detail: "O corpo retornado não é um JSON válido.".into(),
            action_hint: "Reinicie o backend e verifique se há conflito na porta.".into(),
        })
    }

    async fn run_ws_supervisor(&self, app: Option<AppHandle>) {
        loop {
            let (state, token, expected_instance_id) = {
                let guard = self.inner.lock().unwrap();
                (guard.state, guard.session_token.clone(), guard.instance_id.clone())
            };

            if matches!(state, ConnectionState::Stopping | ConnectionState::Disconnected) {
                break;
            }
            let Some(token) = token else {
                break;
            };

            let ws_url = format!("ws://{}:{}/api/v1/ws/telemetry", BACKEND_HOST, BACKEND_PORT);
            let mut req = match ws_url.into_client_request() {
                Ok(r) => r,
                Err(_) => break,
            };
            if let Ok(hv) = HeaderValue::from_str(&token) {
                req.headers_mut().insert("X-Nexa-Token", hv);
            }

            if let Ok((ws_stream, _)) = connect_async(req).await {
                {
                    let mut guard = self.inner.lock().unwrap();
                    guard.ws_connected = true;
                    guard.reconnect_attempts = 0;
                }
                self.transition(app.as_ref(), ConnectionState::Connected, None);
                self.push_log(app.as_ref(), "rust.ws", "INFO", "Canal WebSocket de telemetria conectado.");

                let (mut write, mut read) = ws_stream.split();
                let mut heartbeat = tokio::time::interval(Duration::from_secs(5));

                loop {
                    tokio::select! {
                        _ = self.stop_signal.notified() => {
                            let _ = write.send(Message::Close(None)).await;
                            return;
                        }
                        _ = heartbeat.tick() => {
                            if write.send(Message::Text("ping".into())).await.is_err() {
                                break;
                            }
                        }
                        msg = read.next() => {
                            match msg {
                                Some(Ok(Message::Text(txt))) => {
                                    if let Ok(parsed) = serde_json::from_str::<Value>(&txt) {
                                        if parsed.get("type").and_then(Value::as_str) == Some("telemetry") {
                                            let msg_instance = parsed.get("instance_id").and_then(Value::as_str);
                                            if let (Some(exp), Some(got)) = (expected_instance_id.as_deref(), msg_instance) {
                                                if exp != got {
                                                    self.push_log(app.as_ref(), "rust.ws", "WARN", "Pacote de telemetria descartado por instance_id divergente.");
                                                    break;
                                                }
                                            }
                                            {
                                                let mut guard = self.inner.lock().unwrap();
                                                guard.last_telemetry = Some(parsed.clone());
                                                guard.last_updated_ms = now_epoch_ms();
                                            }
                                            if let Some(ref handle) = app {
                                                let _ = handle.emit("nexa://telemetry", &parsed);
                                            }
                                        }
                                    }
                                }
                                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                                _ => {}
                            }
                        }
                    }
                }
            }

            let attempt = {
                let mut guard = self.inner.lock().unwrap();
                guard.ws_connected = false;
                if matches!(guard.state, ConnectionState::Stopping | ConnectionState::Disconnected) {
                    return;
                }
                guard.reconnect_attempts += 1;
                guard.reconnect_attempts
            };

            if attempt > MAX_RECONNECT_ATTEMPTS {
                let issue = BackendDiagnosticIssue {
                    code: "WS_RECONNECT_EXHAUSTED".into(),
                    severity: "error".into(),
                    title: "Conexão perdida com o backend Python".into(),
                    detail: format!("Falha após {} tentativas de reconexão automática.", MAX_RECONNECT_ATTEMPTS),
                    action_hint: "Clique em 'Reiniciar Backend' na Central de Diagnóstico.".into(),
                };
                self.push_log(app.as_ref(), "rust.ws", "ERROR", &issue.detail);
                self.transition(app.as_ref(), ConnectionState::Error, Some(issue));
                break;
            }

            self.transition(app.as_ref(), ConnectionState::Reconnecting, None);
            self.push_log(
                app.as_ref(),
                "rust.ws",
                "WARN",
                &format!("Reconectando canal de telemetria (tentativa {}/{})...", attempt, MAX_RECONNECT_ATTEMPTS),
            );
            let backoff = Duration::from_millis(500 * u64::from(attempt));
            sleep(backoff).await;
        }
    }

    pub async fn stop_managed(&self, app: Option<AppHandle>) -> BackendBridgeSnapshot {
        let _lifecycle = self.lifecycle_lock.lock().await;
        self.stop_managed_inner(app).await
    }

    async fn stop_managed_inner(&self, app: Option<AppHandle>) -> BackendBridgeSnapshot {
        self.transition(app.as_ref(), ConnectionState::Stopping, None);
        self.stop_signal.notify_waiters();

        let (token_opt, child_opt, pid_opt) = {
            let mut guard = self.inner.lock().unwrap();
            guard.instance_id = None;
            (guard.session_token.take(), guard.child.take(), guard.managed_pid.take())
        };

        if let Some(token) = token_opt {
            let shutdown_url = format!("http://{}:{}/api/v1/system/shutdown", BACKEND_HOST, BACKEND_PORT);
            let _ = timeout(
                Duration::from_millis(1200),
                self.http.post(&shutdown_url).header("X-Nexa-Token", token).send(),
            )
            .await;
        }

        if let Some(mut child) = child_opt {
            if timeout(Duration::from_secs(4), child.wait()).await.is_err() {
                self.push_log(
                    app.as_ref(),
                    "rust.orchestrator",
                    "WARN",
                    &format!("Timeout no encerramento gracioso; finalizando processo gerenciado PID={:?}.", pid_opt),
                );
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
        }

        self.push_log(app.as_ref(), "rust.orchestrator", "INFO", "Backend Python encerrado sem processos órfãos.");
        self.transition(app.as_ref(), ConnectionState::Disconnected, None);
        self.snapshot()
    }

    pub async fn restart_managed(&self, app: Option<AppHandle>) -> Result<BackendBridgeSnapshot, BackendDiagnosticIssue> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        self.stop_managed_inner(app.clone()).await;
        sleep(Duration::from_millis(250)).await;
        self.start_managed_inner(app).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn test_session_token_is_cryptographically_random_and_unique() {
        let t1 = generate_session_token();
        let t2 = generate_session_token();
        assert_eq!(t1.len(), 64);
        assert_eq!(t2.len(), 64);
        assert_ne!(t1, t2);
        assert!(t1.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_log_sanitization_redacts_session_token_and_unicode_safe() {
        let secret = "abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890";
        let line = format!("Header X-Nexa-Token={} enviado com acentuação çãõ", secret);
        let sanitized = sanitize_log_line(&line, Some(secret));
        assert!(!sanitized.contains(secret));
        assert!(sanitized.contains("[REDACTED]"));
        assert!(sanitized.contains("çãõ"));
    }

    #[test]
    fn test_version_validation_blocks_incompatible_versions() {
        assert!(validate_backend_version("0.4.1").is_ok());
        assert!(validate_backend_version("0.4.0").is_err());
        let err = validate_backend_version("0.3.1").unwrap_err();
        assert_eq!(err.code, "VERSION_MISMATCH");
    }

    #[test]
    fn test_port_occupied_detection_via_bind() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(!is_ipv4_port_available(port));
        assert!(is_local_port_in_use(port));
        drop(listener);
        assert!(is_ipv4_port_available(port));
        assert!(!is_local_port_in_use(port));
    }

    #[tokio::test]
    async fn test_forbidden_http_path_rejected() {
        let bridge = BackendBridge::new();
        let err = bridge.fetch_authenticated_get("/api/v1/arbitrary").await.unwrap_err();
        assert_eq!(err.code, "FORBIDDEN_OPERATION");
    }
}

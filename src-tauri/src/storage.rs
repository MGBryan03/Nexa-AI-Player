use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{fs::{self, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}};

const MAX_BYTES: u64 = 1_048_576;
pub const STORAGE_KEYS: [&str; 5] = ["performance", "preferences", "agents", "models", "scenarios"];
#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode { InvalidArgument, Io, ShuttingDown }
#[derive(Debug, Serialize)]
pub struct NativeError { pub code: ErrorCode, pub message: String }
impl NativeError {
    pub fn io(message: &str) -> Self { Self { code: ErrorCode::Io, message: message.into() } }
    pub fn invalid(message: &str) -> Self { Self { code: ErrorCode::InvalidArgument, message: message.into() } }
}
pub type NativeResult<T> = Result<T, NativeError>;

pub fn reject_link(path: &Path) -> NativeResult<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() { return Err(NativeError::io("Links simbólicos não são permitidos nos dados do aplicativo.")); }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { return Err(NativeError::io("Reparse points não são permitidos nos dados do aplicativo.")); }
        }
    }
    Ok(())
}
pub fn ensure_dir(path: &Path) -> NativeResult<()> {
    reject_link(path)?;
    fs::create_dir_all(path).map_err(|_| NativeError::io("Não foi possível criar o diretório do aplicativo."))?;
    reject_link(path)?;
    Ok(())
}
pub fn read_json(path: &Path) -> NativeResult<Value> {
    reject_link(path)?;
    if !path.exists() { return Ok(Value::Object(Map::new())); }
    let file = fs::File::open(path).map_err(|_| NativeError::io("Não foi possível ler o arquivo de configuração."))?;
    if file.metadata().map_err(|_| NativeError::io("Falha ao consultar arquivo."))?.len() > MAX_BYTES { return Err(NativeError::invalid("Arquivo de configuração excede 1 MB.")); }
    let mut raw = String::new();
    file.take(MAX_BYTES + 1).read_to_string(&mut raw).map_err(|_| NativeError::io("Não foi possível ler a configuração."))?;
    if raw.len() > MAX_BYTES as usize { return Err(NativeError::invalid("Configuração excede o limite.")); }
    serde_json::from_str(&raw).map_err(|_| NativeError::invalid("Arquivo de configuração JSON inválido. Nada foi sobrescrito."))
}
pub fn atomic_json(path: &Path, value: &Value) -> NativeResult<()> {
    let parent = path.parent().ok_or_else(|| NativeError::io("Diretório de configuração inválido."))?;
    reject_link(parent)?; reject_link(path)?;
    let bytes = serde_json::to_vec_pretty(value).map_err(|_| NativeError::invalid("JSON inválido."))?;
    if bytes.len() > MAX_BYTES as usize { return Err(NativeError::invalid("Configuração excede 1 MB.")); }
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| NativeError::io("Falha ao preparar gravação."))?;
    temp.write_all(&bytes).and_then(|_| temp.as_file().sync_all()).map_err(|_| NativeError::io("Falha ao gravar configuração."))?;
    temp.persist(path).map_err(|_| NativeError::io("Falha ao substituir configuração de forma atômica."))?;
    Ok(())
}
pub fn validate_record(key: &str, value: &Value) -> NativeResult<()> {
    if !STORAGE_KEYS.contains(&key) { return Err(NativeError::invalid("Chave de configuração não permitida.")); }
    if ["agents", "models", "scenarios"].contains(&key) {
        let list = value.as_array().ok_or_else(|| NativeError::invalid("O registro deve ser uma lista."))?;
        if list.len() > 1000 || list.iter().any(|v| !v.is_object()) { return Err(NativeError::invalid("Lista de registros inválida.")); }
    } else if !value.is_object() { return Err(NativeError::invalid("Configuração deve ser um objeto.")); }
    if key == "performance" {
        for (name, min, max, integer) in [("captureFps", 1.0, 60.0, true), ("inferenceWidth",128.0,1920.0,true), ("inferenceHeight",128.0,1920.0,true), ("telemetryHz",0.2,10.0,false), ("ramLimitMb",512.0,4096.0,true), ("maxQueuedFrames",1.0,4.0,true)] {
            let n = value.get(name).and_then(Value::as_f64).ok_or_else(|| NativeError::invalid("Parâmetro de desempenho ausente."))?;
            if n < min || n > max || (integer && n.fract() != 0.0) { return Err(NativeError::invalid("Parâmetro de desempenho fora dos limites.")); }
        }
        if !["economico", "equilibrado", "desempenho"].contains(&value.get("profile").and_then(Value::as_str).unwrap_or("")) { return Err(NativeError::invalid("Perfil desconhecido.")); }
        for name in ["reducedEffects", "adaptive", "preferGpu"] { if value.get(name).and_then(Value::as_bool).is_none() { return Err(NativeError::invalid("Opção de desempenho inválida.")); } }
    }
    if key == "preferences" {
        let endpoint = value.get("endpoint").and_then(Value::as_str).ok_or_else(|| NativeError::invalid("Endpoint ausente."))?;
        let url = url::Url::parse(endpoint).map_err(|_| NativeError::invalid("Endpoint inválido."))?;
        if url.scheme() != "http" || !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) || !url.username().is_empty() || url.password().is_some() { return Err(NativeError::invalid("Somente endpoints HTTP loopback são permitidos.")); }
        if !["observation", "recordings", "diagnostic", "simulation", "training", "evaluation", "autonomous"].contains(&value.get("mode").and_then(Value::as_str).unwrap_or("")) { return Err(NativeError::invalid("Modo operacional inválido.")); }
    }
    Ok(())
}
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowPreferences { pub remember: bool, pub width: Option<f64>, pub height: Option<f64>, pub x: Option<i32>, pub y: Option<i32> }
impl WindowPreferences {
    pub fn validate(&self) -> NativeResult<()> {
        for (n, min) in [(self.width, 900.0), (self.height, 650.0)] { if let Some(n) = n { if !n.is_finite() || !(min..=7680.0).contains(&n) { return Err(NativeError::invalid("Dimensão de janela inválida.")); } } }
        Ok(())
    }
}
pub struct DiskStorage { pub data: PathBuf, pub log: PathBuf, pub cache: PathBuf }
impl DiskStorage {
    pub fn initialize(data: PathBuf, log: PathBuf, cache: PathBuf) -> NativeResult<Self> {
        for root in [&data, &log, &cache] { ensure_dir(root)?; }
        for sub in ["configurations", "models", "datasets", "training-sessions", "simulation-results"] { ensure_dir(&data.join(sub))?; }
        let storage = Self { data, log, cache };
        storage.event("startup")?;
        Ok(storage)
    }
    pub fn config_path(&self, name: &str) -> NativeResult<PathBuf> { let parent = self.data.join("configurations"); reject_link(&self.data)?; reject_link(&parent)?; Ok(parent.join(name)) }
    pub fn read_all(&self) -> NativeResult<Value> {
        let value = read_json(&self.config_path("records.json")?)?;
        let obj = value.as_object().ok_or_else(|| NativeError::invalid("Armazenamento não é um objeto."))?;
        for (key, value) in obj { validate_record(key, value)?; }
        Ok(value)
    }
    pub fn write(&self, key: &str, value: Value) -> NativeResult<()> {
        validate_record(key, &value)?;
        let mut all = self.read_all()?;
        let obj = all.as_object_mut().ok_or_else(|| NativeError::invalid("Registro inválido."))?;
        obj.insert(key.into(), value);
        atomic_json(&self.config_path("records.json")?, &all)
    }
    pub fn window_preferences(&self) -> NativeResult<WindowPreferences> {
        let path = self.config_path("window.json")?;
        if !path.exists() { return Ok(WindowPreferences::default()); }
        let p: WindowPreferences = serde_json::from_value(read_json(&path)?).map_err(|_| NativeError::invalid("Preferências da janela inválidas."))?;
        p.validate()?; Ok(p)
    }
    pub fn save_window(&self, preferences: &WindowPreferences) -> NativeResult<()> {
        preferences.validate()?;
        atomic_json(&self.config_path("window.json")?, &serde_json::to_value(preferences).map_err(|_| NativeError::invalid("Preferências inválidas."))?)
    }
    pub fn event(&self, event: &str) -> NativeResult<()> {
        reject_link(&self.log)?;
        let file = self.log.join("lifecycle.jsonl"); reject_link(&file)?;
        if file.exists() && fs::metadata(&file).map_err(|_| NativeError::io("Falha ao ler log."))?.len() > MAX_BYTES {
            let archive = self.log.join("lifecycle.previous.jsonl"); reject_link(&archive)?;
            if archive.exists() { fs::remove_file(&archive).map_err(|_| NativeError::io("Falha ao rotacionar log."))?; }
            fs::rename(&file, archive).map_err(|_| NativeError::io("Falha ao rotacionar log."))?;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_| NativeError::io("Relógio inválido."))?.as_secs();
        let mut log = OpenOptions::new().create(true).append(true).open(file).map_err(|_| NativeError::io("Falha ao abrir log de ciclo de vida."))?;
        writeln!(log, "{}", serde_json::json!({"timestampUnix":now,"event":event,"pid":std::process::id()})).and_then(|_| log.sync_all()).map_err(|_| NativeError::io("Falha ao registrar evento."))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn paths_cannot_be_supplied_as_keys() { assert!(validate_record("../../secret", &serde_json::json!({})).is_err()); }
    #[test] fn local_records_survive_reopen() { let tmp = tempfile::tempdir().unwrap(); let s = DiskStorage::initialize(tmp.path().join("data"),tmp.path().join("logs"),tmp.path().join("cache")).unwrap(); let v = serde_json::json!([]); s.write("agents",v.clone()).unwrap(); assert_eq!(s.read_all().unwrap()["agents"], v); }
    #[test] fn external_endpoint_is_rejected() { assert!(validate_record("preferences", &serde_json::json!({"endpoint":"https://example.com","mode":"observation"})).is_err()); }
    #[test] fn arbitrary_window_size_is_rejected() { assert!(WindowPreferences { width:Some(1.0), ..Default::default() }.validate().is_err()); }
    #[test] fn initialization_creates_app_owned_directories_and_log() {
        let tmp = tempfile::tempdir().unwrap();
        let s = DiskStorage::initialize(tmp.path().join("data"),tmp.path().join("logs"),tmp.path().join("cache")).unwrap();
        for name in ["configurations","models","datasets","training-sessions","simulation-results"] { assert!(s.data.join(name).is_dir()); }
        assert!(s.cache.is_dir()); assert!(fs::read_to_string(s.log.join("lifecycle.jsonl")).unwrap().contains("startup"));
    }
    #[test] fn corrupted_records_are_not_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let s = DiskStorage::initialize(tmp.path().join("data"),tmp.path().join("logs"),tmp.path().join("cache")).unwrap();
        let file = s.config_path("records.json").unwrap(); fs::write(&file,"broken json").unwrap();
        assert!(s.write("agents",serde_json::json!([])).is_err()); assert_eq!(fs::read_to_string(file).unwrap(),"broken json");
    }
}

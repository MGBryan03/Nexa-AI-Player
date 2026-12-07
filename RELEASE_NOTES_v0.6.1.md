# Nexa AI Player ? Release Notes v0.6.1

**Data:** 2026-12-07
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.6.1_x64-setup.exe` (3.42 MiB)
**SHA-256:** `dfe8ef6e8657523346a5e8a9035ed2edc399a6634119122be97aebc8ee3c2ba7`

---

## Principais Melhorias e Corre??es

### 1. Telemetria Unificada & Elimina??o de Polling Duplicado
* **Stream WebSocket ?nico (`0.6.1`)**: O pacote de telemetria em tempo real agora inclui o estado de governan?a de recursos (`resources`), eliminando as 5 chamadas HTTP simult?neas disparadas a cada 2 segundos na tela de Recursos.
* **Fallback Inteligente**: O frontend (`ResourcesPage.tsx`) sincroniza diretamente com `useBackendStore` quando o WebSocket est? ativo e aciona fallback HTTP de baixa frequ?ncia apenas se desconectado.

### 2. Seguran?a e Valida??o de Contrato no Rust Bridge (`src-tauri`)
* **Whitelist Expl?cita de Rotas**: Bloqueio estrito contra *path traversal* (`..`), caracteres inv?lidos e rotas `GET`/`POST` n?o homologadas.
* **Valida??o de Par?metros e Tipagem `serde`**: Valida??o rigorosa do par?metro `limit` (`1..=500`) e desserializa??o tipada dos contratos `/api/v1/resources/*`.
* **Alinhamento de Protocolo (`0.6.1`)**: Vers?es de contrato e metadados sincronizados entre Backend Python, Rust Bridge, `Cargo.toml`, `tauri.conf.json` e `package.json`.

### 3. Otimiza??o de Empacotamento Frontend (Rolldown)
* **Code Splitting**: Separa??o dedicada dos chunks `react-vendor`, `tanstack-vendor`, `ui-vendor` e `vendor` em `vite.desktop.config.ts`, mantendo todos os bundles abaixo de 201 kB e eliminando avisos de build.

---

## Verifica??o de Integridade (PowerShell)

```powershell
(Get-FileHash "Nexa AI Player_0.6.1_x64-setup.exe" -Algorithm SHA256).Hash -eq "DFE8EF6E8657523346A5E8A9035ED2EDC399A6634119122BE97AEBC8EE3C2BA7"
```

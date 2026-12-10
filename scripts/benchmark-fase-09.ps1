<#
.SYNOPSIS
    Benchmark do Nexa AI Player — Fase 09.2 (v0.9.2). Coletor corrigido (§12–§14 da
    especificação da Fase 09.2).

.DESCRIPTION
    Correções em relação ao coletor da v0.9.1 (auditoria da Fase 09.1, §5):

    1. PROCESSOS ISOLADOS (§12.1): a coleta NÃO usa mais Get-Process por nome
       ("nexa-ai-player","msedgewebview2","python","conhost") em todo o sistema.
       O PID do Nexa lançado por este script (Start-Process -PassThru) é a raiz
       e os descendentes são enumerados recursivamente via Win32_Process
       (ParentProcessId). O backend Python é tratado como descendente quando o
       PID pai pertence à árvore; um Python já rodando antes (órfão) NÃO é
       somado — vai para "unattributed_processes". Processos compartilhados ou
       de propriedade incerta (ex.: outro msedgewebview2 que não é descendente
       do Nexa) são registrados SEPARADAMENTE em "unattributed_processes"
       (pid, nome, RAM, CPU) e NUNCA somados ao total do Nexa.

    2. SEM ENCERRAMENTO INDISCRIMINADO (§12.2): o script NÃO mata processos
       pela porta 8765. Antes de iniciar, verifica quem ocupa a porta:
       - ocupante pertence à árvore do Nexa (ou é um backend gerenciado
         anterior conhecido, isto é, descendente de um nexa-ai-player) ->
         encerramento gerenciado da árvore (CloseMainWindow, espera, e só
         então Stop-Process nos PIDs restantes da árvore);
       - ocupante DESCONHECIDO -> registra o conflito no arquivo bruto e
         INTERROMPE o benchmark com segurança, sem matar nada.

    3. MÉTRICAS NATIVAS VIA diagnostics.jsonl (§12.3): nenhuma requisição HTTP
       (o endereço antigo http://127.0.0 estava errado e não é usado; nenhum
       token é exposto; nenhum servidor HTTP é criado). O app é lançado com
       NEXA_BENCHMARK_EXPORT=1 e NEXA_BENCHMARK_DIR=<dir da corrida> e o
       exportador Rust escreve <dir>/diagnostics.jsonl (uma linha JSON por
       registro, UTF-8 sem BOM). A cada amostra (2 s) o coletor usa a linha
       "sample" mais recente com ts <= instante da amostra; se não houver
       arquivo ou a linha mais recente tiver mais de 5 s, as métricas ficam
       null e um erro de coleta é registrado na amostra (collection_error).
       Nenhum valor é inventado.

    4. MODOS (§13): -Mode quick (225 s: 15/15/30/15/30/15/90/15) valida o
       coletor; -Mode full mantém os 8 cenários originais (75 min). A duração
       EFETIVAMENTE decorrida de cada estágio é medida (relógio) e registrada
       — a duração planejada nunca é apresentada como medida.

    5. CICLOS (§14): 10 ciclos de Iniciar→Parar overlay, executados pelo
       usuário na interface. NÃO há Read-Host de contagem (número digitado
       não é evidência). O script registra o instante de início/fim da etapa
       de ciclos e copia as linhas de evento window_created/window_destroyed
       do diagnostics.jsonl no período para o arquivo bruto; o
       merge_benchmark.py reconstrói cada ciclo a partir dos eventos.

    6. ARQUIVO BRUTO PRESERVADO (§12.4): as amostras são escritas
       incrementalmente em JSON Lines (uma amostra por linha) em
       scripts/benchmark-raw-<mode>-<timestamp>.jsonl (timestamp UTC,
       yyyyMMdd-HHmmss) e o arquivo NÃO é apagado ao final. Tamanho esperado:
       1 linha/amostra a cada 2 s → quick ≈ 115 linhas (≈ 60–120 KB);
       full ≈ 2250 linhas (≈ 1,5–3 MB).

    7. CONSOLIDAÇÃO: scripts/merge_benchmark.py <bruto> <diagnostics.jsonl>
       <saída> --mode <mode> gera docs/benchmark-fase-09-2-windows.json
       (version "0.9.2") SOMENTE a partir dos valores coletados; valores
       ausentes viram null, nunca números ideais. O arquivo
       docs/benchmark-fase-09-windows.json (0.9.1) NÃO é alterado: é registro
       histórico (medição preliminar não isolada) e serve apenas como modelo
       de estrutura para o merge.

.EXAMPLE
    .\scripts\benchmark-fase-09.ps1 -Mode quick
    .\scripts\benchmark-fase-09.ps1 -Mode full

.NOTES
    Requer: Windows PowerShell 5.1+ (ou PowerShell 7), o executável Release
    em src-tauri\target\release\nexa-ai-player.exe e o exportador de
    diagnóstico Rust (Fase 09.2, outro agente) escrevendo diagnostics.jsonl.
    Pendente de validação no Windows: execução quick, depois full (§18).
    O SHA-256 do instalador 0.9.2 NÃO é preenchido por este script: ele só
    existe após o build Release e deve ser registrado separadamente.
#>
param(
    [ValidateSet("full", "quick")]
    [string]$Mode = "quick",
    [switch]$SkipMerge
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$scriptsDir = $PSScriptRoot
$exePath = Join-Path $repoRoot "src-tauri\target\release\nexa-ai-player.exe"
if (-not (Test-Path $exePath)) {
    throw "Executavel Release nao encontrado: $exePath. Execute o build Release antes do benchmark."
}

$runStamp = (Get-Date).ToUniversalTime().ToString("yyyyMMdd-HHmmss")
$rawPath = Join-Path $scriptsDir "benchmark-raw-$Mode-$runStamp.jsonl"
$benchDir = Join-Path $scriptsDir "benchmark-run-$runStamp"
$diagPath = Join-Path $benchDir "diagnostics.jsonl"
$outPath = Join-Path $repoRoot "docs\benchmark-fase-09-2-windows.json"
New-Item -ItemType Directory -Path $benchDir -Force | Out-Null

$logicalCores = (Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfLogicalProcessors -Sum).Sum
if (-not $logicalCores) { $logicalCores = 16 }

# Cache incremental do diagnostics.jsonl (o arquivo cresce 1 linha/s; reler tudo
# a cada amostra seria O(n^2) no modo full). Somente linhas novas são parseadas.
$script:diagRecords = New-Object System.Collections.Generic.List[object]
$script:diagLinesSeen = 0
$script:prevCpu = @{}

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$rawWriter = New-Object System.IO.StreamWriter($rawPath, $false, $utf8NoBom)
$rawWriter.AutoFlush = $true

function Write-RawLine([object]$obj) {
    $rawWriter.WriteLine(($obj | ConvertTo-Json -Compress -Depth 8))
}

function Get-DescendantPids {
    param([int]$RootPid)
    $all = Get-CimInstance Win32_Process
    $children = @{}
    $names = @{}
    foreach ($p in $all) {
        $names[$p.ProcessId] = $p.Name
        $pp = $p.ParentProcessId
        if (-not $children.ContainsKey($pp)) { $children[$pp] = @() }
        $children[$pp] += $p.ProcessId
    }
    $result = @()
    $seen = @{}
    $queue = @($RootPid)
    while ($queue.Count -gt 0) {
        $pid = $queue[0]
        if ($queue.Count -gt 1) { $queue = $queue[1..($queue.Count - 1)] } else { $queue = @() }
        if ($seen.ContainsKey($pid)) { continue }
        $seen[$pid] = $true
        $result += $pid
        if ($children.ContainsKey($pid)) { $queue += $children[$pid] }
    }
    return @{ pids = $result; names = $names; children = $children }
}

function Get-AncestorNames {
    param([int]$Pid, [hashtable]$Children, [hashtable]$Names)
    # Reconstrói a cadeia de pais via mapa filho->pai derivado de Children.
    $parentOf = @{}
    foreach ($pp in $Children.Keys) {
        foreach ($c in $Children[$pp]) { $parentOf[$c] = $pp }
    }
    $chain = @()
    $cur = $Pid
    $guard = 0
    while ($parentOf.ContainsKey($cur) -and $guard -lt 64) {
        $cur = $parentOf[$cur]
        if ($Names.ContainsKey($cur)) { $chain += $Names[$cur] }
        $guard++
    }
    return $chain
}

function Stop-NexaTree {
    param([int]$RootPid)
    # Encerramento gerenciado: tenta fechar a janela principal, espera até 10 s
    # e só então encerra à força os PIDs restantes da árvore (folhas primeiro).
    $tree = Get-DescendantPids -RootPid $RootPid
    $pids = $tree.pids
    try {
        $root = Get-Process -Id $RootPid -ErrorAction SilentlyContinue
        if ($root -and $root.CloseMainWindow()) {
            $root.WaitForExit(10000)
        }
    } catch {}
    $remaining = @()
    foreach ($pid in $pids) {
        if (Get-Process -Id $pid -ErrorAction SilentlyContinue) { $remaining += $pid }
    }
    if ($remaining.Count -gt 0) {
        [array]::Reverse($remaining)
        foreach ($pid in $remaining) {
            Stop-Process -Id $pid -Force -ErrorAction SilentlyContinue
        }
        Start-Sleep -Seconds 2
    }
    $stillAlive = @()
    foreach ($pid in $pids) {
        if (Get-Process -Id $pid -ErrorAction SilentlyContinue) { $stillAlive += $pid }
    }
    return $stillAlive
}

function Test-Port8765 {
    # Retorna @{ occupied=[bool]; owners=@(@{pid; name; managed=[bool]}); error=[string|null] }
    $result = @{ occupied = $false; owners = @(); error = $null }
    try {
        $conns = Get-NetTCPConnection -LocalPort 8765 -State Listen -ErrorAction Stop
    } catch {
        $result.error = "Get-NetTCPConnection falhou: $($_.Exception.Message)"
        return $result
    }
    $ownerPids = $conns | Select-Object -ExpandProperty OwningProcess -Unique
    if (-not $ownerPids) { return $result }
    $result.occupied = $true
    $tree = Get-DescendantPids -RootPid 0  # só para obter Names/Children (raiz 0 não existe; mapa completo)
    foreach ($opid in $ownerPids) {
        $name = $tree.names[$opid]
        if (-not $name) {
            $p = Get-Process -Id $opid -ErrorAction SilentlyContinue
            $name = if ($p) { $p.ProcessName } else { "desconhecido" }
        }
        $ancestors = Get-AncestorNames -Pid $opid -Children $tree.children -Names $tree.names
        $managed = ($name -eq "nexa-ai-player") -or ($ancestors -contains "nexa-ai-player.exe") -or ($ancestors -contains "nexa-ai-player")
        $result.owners += @{ pid = [int]$opid; name = $name; managed = [bool]$managed; ancestors = $ancestors }
    }
    return $result
}

function Update-DiagCache {
    if (-not (Test-Path $diagPath)) { return }
    try { $lines = [System.IO.File]::ReadAllLines($diagPath) } catch { return }
    if ($lines.Count -lt $script:diagLinesSeen) {
        # Arquivo truncado/recriado: recomeça o cache.
        $script:diagRecords.Clear()
        $script:diagLinesSeen = 0
    }
    for ($i = $script:diagLinesSeen; $i -lt $lines.Count; $i++) {
        $line = $lines[$i]
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        try {
            $rec = $line | ConvertFrom-Json
            $ts = $null
            if ($rec.ts) { $ts = [DateTimeOffset]::Parse($rec.ts, [System.Globalization.CultureInfo]::InvariantCulture) }
            elseif ($rec.started_at) { $ts = [DateTimeOffset]::Parse($rec.started_at, [System.Globalization.CultureInfo]::InvariantCulture) }
            $script:diagRecords.Add([PSCustomObject]@{ raw = $rec; ts = $ts; kind = $rec.kind })
        } catch {}
    }
    $script:diagLinesSeen = $lines.Count
}

function Get-LatestDiagSample {
    param([DateTimeOffset]$AsOf)
    Update-DiagCache
    for ($i = $script:diagRecords.Count - 1; $i -ge 0; $i--) {
        $r = $script:diagRecords[$i]
        if ($r.kind -eq "sample" -and $null -ne $r.ts -and $r.ts -le $AsOf) { return $r }
    }
    return $null
}

function Get-TreeSnapshot {
    param([int]$RootPid, [DateTime]$PrevTime)
    $now = Get-Date
    $dt = [Math]::Max(0.1, ($now - $PrevTime).TotalSeconds)
    $tree = Get-DescendantPids -RootPid $RootPid
    $treeSet = @{}
    foreach ($pid in $tree.pids) { $treeSet[$pid] = $true }

    $totalRamMb = 0.0
    $totalCpuPct = 0.0
    $wvCount = 0
    $procList = @()
    $unattributed = @()

    $calc = {
        param($p)
        $ramMb = [Math]::Round($p.WorkingSet64 / 1MB, 2)
        $prev = if ($script:prevCpu.ContainsKey($p.Id)) { $script:prevCpu[$p.Id] } else { $p.CPU }
        $dCpu = [Math]::Max(0.0, ($p.CPU - $prev))
        $cpuPct = [Math]::Round(($dCpu / ($dt * $logicalCores)) * 100.0, 2)
        $script:prevCpu[$p.Id] = $p.CPU
        return @{ pid = $p.Id; name = $p.ProcessName; ram_mb = $ramMb; cpu_pct = $cpuPct }
    }

    foreach ($p in (Get-Process -Id $tree.pids -ErrorAction SilentlyContinue)) {
        try {
            $entry = & $calc $p
            $totalRamMb += $entry.ram_mb
            $totalCpuPct += $entry.cpu_pct
            if ($p.ProcessName -eq "msedgewebview2") { $wvCount++ }
            $procList += $entry
        } catch {}
    }

    # Processos com nomes conhecidos que NÃO pertencem à árvore: registrados
    # separadamente e NUNCA somados ao total do Nexa.
    foreach ($p in (Get-Process -Name "nexa-ai-player", "msedgewebview2", "python", "conhost" -ErrorAction SilentlyContinue)) {
        if ($treeSet.ContainsKey($p.Id)) { continue }
        try { $unattributed += & $calc $p } catch {}
    }

    return @{
        ram_mb = [Math]::Round($totalRamMb, 2)
        cpu_pct = [Math]::Round($totalCpuPct, 2)
        proc_count = $procList.Count
        wv_count = $wvCount
        procs = $procList
        unattributed = $unattributed
    }
}

function Sample-Stage {
    param(
        [string]$StageId,
        [string]$StageName,
        [int]$PlannedSeconds,
        [int]$RootPid
    )
    $stageStart = Get-Date
    $stageStartUtc = $stageStart.ToUniversalTime().ToString("o")
    Write-RawLine ([ordered]@{ kind = "stage_meta"; stage = $StageId; event = "stage_started"; started_at = $stageStartUtc; planned_seconds = $PlannedSeconds })
    Write-Host "  Coletando por ${PlannedSeconds}s (amostra a cada 2 s)..." -ForegroundColor DarkGray
    $sampleCount = 0
    $stageErrors = @()
    $prevTime = Get-Date
    while (((Get-Date) - $stageStart).TotalSeconds -lt $PlannedSeconds) {
        Start-Sleep -Seconds 2
        $now = Get-Date
        if (-not (Get-Process -Id $RootPid -ErrorAction SilentlyContinue)) {
            $stageErrors += "app_process_exited"
            Write-Host "  ERRO: processo raiz do Nexa (PID $RootPid) encerrou durante o estagio $StageId." -ForegroundColor Red
            break
        }
        $snap = Get-TreeSnapshot -RootPid $RootPid -PrevTime $prevTime
        $prevTime = $now
        $asOf = [DateTimeOffset]::new($now.ToUniversalTime())
        $diag = Get-LatestDiagSample -AsOf $asOf

        $sample = [ordered]@{
            kind = "sample"; stage = $StageId; ts = $now.ToUniversalTime().ToString("o")
            elapsed_stage_s = [Math]::Round(($now - $stageStart).TotalSeconds, 2)
            ram_mb = $snap.ram_mb; cpu_pct = $snap.cpu_pct
            proc_count = $snap.proc_count; wv_count = $snap.wv_count
            cap_fps = $null; proc_fps = $null; prev_fps = $null; lat_ms = $null
            capture_state = $null; overlay_state = $null; overlay_session_id = $null
            resource_pressure = $null; granted_ram_mb = $null; grant_state = $null
            floating_window_created = $null; floating_window_count = $null
            diag_available = $false; diag_age_ms = $null; collection_error = $null
            procs = $snap.procs; unattributed_processes = $snap.unattributed; diag = $null
        }

        if ($null -eq $diag) {
            $sample.collection_error = "diagnostics_unavailable"
            if ($stageErrors -notcontains "diagnostics_unavailable") { $stageErrors += "diagnostics_unavailable" }
        } else {
            $ageMs = [Math]::Round(($asOf - $diag.ts).TotalMilliseconds)
            $sample.diag_age_ms = $ageMs
            if ($ageMs -gt 5000) {
                $sample.collection_error = "diagnostics_stale:${ageMs}ms"
                if ($stageErrors -notcontains "diagnostics_stale") { $stageErrors += "diagnostics_stale" }
            } else {
                $sample.diag_available = $true
                $d = $diag.raw
                if ($d.capture) {
                    $sample.cap_fps = $d.capture.capture_fps
                    $sample.proc_fps = $d.capture.processing_fps
                    $sample.prev_fps = $d.capture.preview_fps
                    $sample.lat_ms = $d.capture.capture_latency_ms
                    $sample.capture_state = $d.capture.state
                }
                if ($d.overlay) {
                    $sample.overlay_state = $d.overlay.state
                    $sample.overlay_session_id = $d.overlay.session_id
                }
                if ($d.resource) {
                    $sample.resource_pressure = $d.resource.pressure
                    $sample.granted_ram_mb = $d.resource.granted_ram_mb
                    $sample.grant_state = $d.resource.grant_state
                }
                if ($d.window) {
                    $sample.floating_window_created = $d.window.floating_window_created
                    $sample.floating_window_count = $d.window.floating_window_count
                }
                $sample.diag = [ordered]@{
                    capture_state = $sample.capture_state
                    dropped_frames = $d.capture.dropped_frames; received_frames = $d.capture.received_frames
                    presented_frames = $d.capture.presented_frames; frame_age_ms = $d.capture.frame_age_ms
                    overlay_state = $sample.overlay_state; session_id = $sample.overlay_session_id
                    generation = $d.overlay.generation; effective_hz = $d.overlay.effective_hz
                    configured_hz = $d.overlay.configured_hz
                    snapshots_built = $d.overlay.snapshots_built; snapshots_emitted = $d.overlay.snapshots_emitted
                    snapshots_coalesced = $d.overlay.snapshots_coalesced; cache_hits = $d.overlay.cache_hits
                    native_hardware_reads = $d.overlay.native_hardware_reads
                    rejected_snapshots = $d.overlay.rejected_snapshots; auth_checks = $d.overlay.auth_checks
                    pressure = $sample.resource_pressure; granted_ram_mb = $sample.granted_ram_mb
                    granted_vram_mb = $d.resource.granted_vram_mb; grant_state = $sample.grant_state
                    floating_window_created = $sample.floating_window_created
                    floating_window_count = $sample.floating_window_count
                }
            }
        }

        Write-RawLine $sample
        $sampleCount++
        $rem = [Math]::Max(0, [int]($PlannedSeconds - ($now - $stageStart).TotalSeconds))
        Write-Progress -Activity "Coletando: $StageName" -Status "Restam ${rem}s | RAM: $($snap.ram_mb) MB | CPU: $($snap.cpu_pct)% | diag: $(if ($sample.diag_available) { 'ok' } else { 'INDISPONIVEL' })" -PercentComplete ([Math]::Min(100, [int]((($now - $stageStart).TotalSeconds / [Math]::Max(1, $PlannedSeconds)) * 100)))
    }
    Write-Progress -Activity "Coletando: $StageName" -Completed
    $stageEnd = Get-Date
    $elapsed = [Math]::Round(($stageEnd - $stageStart).TotalSeconds, 2)
    Write-RawLine ([ordered]@{ kind = "stage_meta"; stage = $StageId; event = "stage_ended"; started_at = $stageStartUtc; ended_at = $stageEnd.ToUniversalTime().ToString("o"); planned_seconds = $PlannedSeconds; elapsed_seconds = $elapsed; sample_count = $sampleCount; collection_errors = $stageErrors })
    return @{ elapsed_seconds = $elapsed; sample_count = $sampleCount; errors = $stageErrors }
}

# ---------------------------------------------------------------------------
# Durações por modo (§13). QUICK: 225 s. FULL: 8 cenários originais, 75 min.
# ---------------------------------------------------------------------------
if ($Mode -eq "quick") {
    $durations = @{ "1_open_no_capture_no_overlay" = 15; "2_capturing_low_no_overlay" = 15; "3_capturing_low_with_overlay" = 30; "4_capturing_balanced_no_overlay" = 15; "5_capturing_balanced_with_overlay" = 30; "6_overlay_hidden" = 15; "7_stability_continuous" = 90; "8_after_stop" = 15 }
} else {
    $durations = @{ "1_open_no_capture_no_overlay" = 300; "2_capturing_low_no_overlay" = 300; "3_capturing_low_with_overlay" = 600; "4_capturing_balanced_no_overlay" = 300; "5_capturing_balanced_with_overlay" = 600; "6_overlay_hidden" = 300; "7_stability_continuous" = 1800; "8_after_stop" = 300 }
}
$stages = @(
    @{ id = "1_open_no_capture_no_overlay";   name = "1. Aplicativo inativo (sem captura, sem overlay)"; instr = "Deixe o Nexa aberto na aba Overlay, SEM captura e SEM overlay." },
    @{ id = "2_capturing_low_no_overlay";     name = "2. Captura Low SEM overlay";                       instr = "Abra a Central de Captura, selecione a janela de teste, perfil Low e INICIE a captura (sem overlay)." },
    @{ id = "3_capturing_low_with_overlay";   name = "3. Captura Low COM overlay";                       instr = "Mantenha a captura Low ativa, va na aba Overlay, autorize e INICIE o overlay (2 Hz)." },
    @{ id = "4_capturing_balanced_no_overlay"; name = "4. Captura Balanced SEM overlay";               instr = "PARE o overlay e troque o perfil da captura para Balanced (mantenha a captura ativa)." },
    @{ id = "5_capturing_balanced_with_overlay"; name = "5. Captura Balanced COM overlay";             instr = "Mantenha a captura Balanced ativa e INICIE o overlay novamente." },
    @{ id = "6_overlay_hidden";               name = "6. Overlay oculto";                               instr = "Clique em OCULTAR overlay (mantendo a captura ativa)." },
    @{ id = "7_stability_continuous";         name = "7. Estabilidade continua";                        instr = "Exiba o overlay novamente e deixe captura + overlay rodando continuamente." },
    @{ id = "8_after_stop";                   name = "8. Apos encerramento";                            instr = "PARE o overlay e PARE a captura." }
)

# ---------------------------------------------------------------------------
# Pré-voo: porta 8765 (§12.2). Nunca mata processo desconhecido.
# ---------------------------------------------------------------------------
Write-Host "Verificando a porta 8765 antes de iniciar..." -ForegroundColor Cyan
$port = Test-Port8765
$preflightErrors = @()
if ($port.error) {
    $preflightErrors += "port_check_unavailable"
    Write-Host "  AVISO: nao foi possivel verificar a porta 8765 ($($port.error)). Prosseguindo com o registro do aviso." -ForegroundColor Yellow
}
if ($port.occupied) {
    $unknown = $port.owners | Where-Object { -not $_.managed }
    $managed = $port.owners | Where-Object { $_.managed }
    if ($unknown.Count -gt 0) {
        $desc = ($unknown | ForEach-Object { "PID $($_.pid) ($($_.name))" }) -join ", "
        Write-Host "  CONFLITO: porta 8765 ocupada por processo DESCONHECIDO: $desc." -ForegroundColor Red
        Write-Host "  Benchmark INTERROMPIDO com seguranca. Nenhum processo foi encerrado." -ForegroundColor Red
        Write-RawLine ([ordered]@{ kind = "preflight_abort"; reason = "port_conflict_unknown_process"; port = 8765; owners = $port.owners; ts = (Get-Date).ToUniversalTime().ToString("o") })
        $rawWriter.Close()
        exit 1
    }
    foreach ($m in $managed) {
        Write-Host "  Porta 8765 ocupada por backend gerenciado anterior (PID $($m.pid), $($m.name)). Encerrando a arvore de forma gerenciada..." -ForegroundColor Yellow
        # A raiz gerenciada é o próprio nexa-ai-player se ele for o ocupante,
        # ou o ancestral nexa-ai-player mais próximo do ocupante.
        $rootPid = $m.pid
        if ($m.name -ne "nexa-ai-player") {
            $tree = Get-DescendantPids -RootPid 0
            $parentOf = @{}
            foreach ($pp in $tree.children.Keys) { foreach ($c in $tree.children[$pp]) { $parentOf[$c] = $pp } }
            $cur = $m.pid; $guard = 0
            while ($parentOf.ContainsKey($cur) -and $guard -lt 64) {
                $cur = $parentOf[$cur]
                if ($tree.names[$cur] -eq "nexa-ai-player.exe") { $rootPid = $cur; break }
                $guard++
            }
        }
        $alive = Stop-NexaTree -RootPid $rootPid
        if ($alive.Count -gt 0) {
            Write-Host "  ERRO: nao foi possivel encerrar a arvore gerenciada anterior (PIDs vivos: $($alive -join ',')). Abortando sem matar nada fora da arvore." -ForegroundColor Red
            Write-RawLine ([ordered]@{ kind = "preflight_abort"; reason = "managed_shutdown_failed"; port = 8765; alive_pids = $alive; ts = (Get-Date).ToUniversalTime().ToString("o") })
            $rawWriter.Close()
            exit 1
        }
    }
    $port2 = Test-Port8765
    if ($port2.occupied) {
        Write-Host "  ERRO: porta 8765 continua ocupada apos o encerramento gerenciado. Abortando." -ForegroundColor Red
        Write-RawLine ([ordered]@{ kind = "preflight_abort"; reason = "port_still_occupied_after_managed_shutdown"; port = 8765; ts = (Get-Date).ToUniversalTime().ToString("o") })
        $rawWriter.Close()
        exit 1
    }
    Write-Host "  Porta 8765 liberada." -ForegroundColor Green
}

# ---------------------------------------------------------------------------
# Lançamento do app com o diretório de diagnóstico (§12.3).
# ---------------------------------------------------------------------------
$env:NEXA_BENCHMARK_EXPORT = "1"
$env:NEXA_BENCHMARK_DIR = $benchDir
Write-Host "Iniciando Nexa AI Player (Release): $exePath" -ForegroundColor Cyan
Write-Host "Diretorio de diagnostico (NEXA_BENCHMARK_DIR): $benchDir" -ForegroundColor Cyan
$appProc = Start-Process -FilePath $exePath -PassThru
$rootPid = $appProc.Id
Write-Host "PID raiz do Nexa: $rootPid" -ForegroundColor Cyan

$runStart = Get-Date
Write-RawLine ([ordered]@{
    kind = "meta"; version = "0.9.2"; mode = $Mode; root_pid = $rootPid; exe = $exePath
    started_at = $runStart.ToUniversalTime().ToString("o")
    benchmark_dir = $benchDir; diagnostics_path = $diagPath; raw_path = $rawPath
    logical_cores = $logicalCores; preflight_errors = $preflightErrors
    planned_seconds = $durations
})

# Aguarda a linha run_start do exportador (até 30 s) para confirmar que o
# diagnóstico está ativo. A ausência NÃO aborta a coleta (RAM/CPU da árvore
# continuam válidas), mas é registrada: as métricas nativas ficarão null.
$diagReady = $false
$waitEnd = (Get-Date).AddSeconds(30)
while ((Get-Date) -lt $waitEnd) {
    Update-DiagCache
    $rs = $script:diagRecords | Where-Object { $_.kind -eq "run_start" } | Select-Object -First 1
    if ($rs) {
        if ($rs.raw.pid -and [int]$rs.raw.pid -ne $rootPid) {
            Write-Host "  AVISO: diagnostics.jsonl informa PID $($rs.raw.pid), diferente do PID raiz $rootPid." -ForegroundColor Yellow
            $preflightErrors += "diagnostics_pid_mismatch"
        }
        if ($rs.raw.version -and $rs.raw.version -ne "0.9.2") {
            Write-Host "  AVISO: diagnostics.jsonl informa versao $($rs.raw.version), esperada 0.9.2." -ForegroundColor Yellow
            $preflightErrors += "diagnostics_version_mismatch"
        }
        $diagReady = $true
        break
    }
    if (-not (Get-Process -Id $rootPid -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Seconds 2
}
if ($diagReady) {
    Write-Host "Exportador de diagnostico ativo (run_start recebido)." -ForegroundColor Green
} else {
    Write-Host "  AVISO: nenhuma linha run_start em diagnostics.jsonl apos 30 s. Metricas nativas (FPS/latencia/frequencia) ficarao null com erro de coleta registrado." -ForegroundColor Yellow
    $preflightErrors += "diagnostics_run_start_missing"
}
Write-RawLine ([ordered]@{ kind = "meta"; event = "diagnostics_check"; diagnostics_ready = $diagReady; errors = $preflightErrors; ts = (Get-Date).ToUniversalTime().ToString("o") })

try {
    foreach ($st in $stages) {
        $sec = $durations[$st.id]
        Write-Host "`n============================================================" -ForegroundColor Yellow
        Write-Host "$($st.name) -- Duracao planejada: ${sec}s (modo $Mode)" -ForegroundColor Yellow
        Write-Host "ACAO: $($st.instr)" -ForegroundColor White
        Read-Host "Pressione ENTER quando o cenario estiver pronto para iniciar a medicao"
        $res = Sample-Stage -StageId $st.id -StageName $st.name -PlannedSeconds $sec -RootPid $rootPid
        Write-Host "  => duracao efetiva: $($res.elapsed_seconds)s | amostras: $($res.sample_count)" -ForegroundColor DarkGray
    }

    # -----------------------------------------------------------------------
    # Etapa de ciclos (§14): 10 ciclos na interface; sem contagem digitada.
    # -----------------------------------------------------------------------
    Write-Host "`n============================================================" -ForegroundColor Yellow
    Write-Host "ETAPA FINAL: realize 10 ciclos de Iniciar -> Parar overlay na aba Overlay." -ForegroundColor Yellow
    Write-Host "Os ciclos serao reconstruidos a partir dos eventos window_created / window_destroyed do diagnostics.jsonl." -ForegroundColor White
    $cyclesStart = Get-Date
    Read-Host "Pressione ENTER quando os 10 ciclos estiverem concluidos"
    $cyclesEnd = Get-Date
    Update-DiagCache
    $cycleEvents = @($script:diagRecords | Where-Object {
        $_.kind -eq "event" -and $null -ne $_.ts -and
        $_.ts -ge [DateTimeOffset]::new($cyclesStart.ToUniversalTime()) -and
        $_.ts -le [DateTimeOffset]::new($cyclesEnd.ToUniversalTime()) -and
        ($_.raw.event -eq "window_created" -or $_.raw.event -eq "window_destroyed" -or $_.raw.event -eq "session_started" -or $_.raw.event -eq "session_ended")
    })
    foreach ($e in $cycleEvents) {
        Write-RawLine $e.raw
    }
    Write-RawLine ([ordered]@{
        kind = "cycles_window"; stage = "cycles"
        started_at = $cyclesStart.ToUniversalTime().ToString("o")
        ended_at = $cyclesEnd.ToUniversalTime().ToString("o")
        elapsed_seconds = [Math]::Round(($cyclesEnd - $cyclesStart).TotalSeconds, 2)
        events_copied = $cycleEvents.Count
    })
    Write-Host "  Janela de ciclos: $($cyclesStart.ToUniversalTime().ToString('o')) -> $($cyclesEnd.ToUniversalTime().ToString('o')) | eventos copiados: $($cycleEvents.Count)" -ForegroundColor DarkGray
} finally {
    # Encerramento gerenciado da árvore do app (nunca por porta).
    Write-Host "`nEncerrando o Nexa de forma gerenciada..." -ForegroundColor Cyan
    $alive = Stop-NexaTree -RootPid $rootPid
    if ($alive.Count -gt 0) {
        Write-Host "  AVISO: PIDs da arvore ainda vivos apos encerramento: $($alive -join ', ')." -ForegroundColor Yellow
        Write-RawLine ([ordered]@{ kind = "meta"; event = "shutdown_incomplete"; alive_pids = $alive; ts = (Get-Date).ToUniversalTime().ToString("o") })
    }
    $rawWriter.Close()
    $env:NEXA_BENCHMARK_EXPORT = $null
    $env:NEXA_BENCHMARK_DIR = $null
}

Write-Host "`nArquivo bruto preservado em: $rawPath" -ForegroundColor Green
Write-Host "Diagnostico em: $diagPath" -ForegroundColor Green

if (-not $SkipMerge) {
    Write-Host "Consolidando com merge_benchmark.py..." -ForegroundColor Cyan
    & python (Join-Path $scriptsDir "merge_benchmark.py") $rawPath $diagPath $outPath --mode $Mode
    if ($LASTEXITCODE -ne 0) {
        Write-Host "  ERRO: merge_benchmark.py saiu com codigo $LASTEXITCODE. O arquivo bruto foi preservado; rode o merge manualmente." -ForegroundColor Red
        exit $LASTEXITCODE
    }
    Write-Host "Benchmark 0.9.2 gravado em: $outPath" -ForegroundColor Green
} else {
    Write-Host "Merge ignorado (-SkipMerge). Rode manualmente:" -ForegroundColor Yellow
    Write-Host "  python .\scripts\merge_benchmark.py $rawPath $diagPath $outPath --mode $Mode" -ForegroundColor Yellow
}

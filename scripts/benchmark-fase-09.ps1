param(
    [ValidateSet("full", "quick")]
    [string]$Mode = "full"
)

$ErrorActionPreference = "Stop"
$exePath = (Resolve-Path ".\src-tauri\target\release\nexa-ai-player.exe").Path

Get-NetTCPConnection -LocalPort 8765 -ErrorAction SilentlyContinue |
    Select-Object -ExpandProperty OwningProcess -Unique |
    ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }

Write-Host "Iniciando Nexa AI Player (Release): $exePath" -ForegroundColor Cyan
$appProc = Start-Process -FilePath $exePath -PassThru
Start-Sleep -Seconds 6

$scale = if ($Mode -eq "quick") { 0.05 } else { 1.0 }
$stages = @(
    @{ id = "1_open_no_capture_no_overlay";       name = "1. Aplicativo inativo (sem captura, sem overlay)";     sec = [int][Math]::Max(15, 300 * $scale);  instr = "Deixe o Nexa aberto na aba Overlay, SEM captura e SEM overlay." },
    @{ id = "2_capturing_low_no_overlay";         name = "2. Captura Low SEM overlay";                           sec = [int][Math]::Max(15, 300 * $scale);  instr = "Abra a Central de Captura, selecione a janela de teste, perfil Low e INICIE a captura (sem overlay)." },
    @{ id = "3_capturing_low_with_overlay";       name = "3. Captura Low COM overlay";                           sec = [int][Math]::Max(30, 600 * $scale);  instr = "Mantenha a captura Low ativa, va na aba Overlay, autorize e INICIE o overlay (2 Hz)." },
    @{ id = "4_capturing_balanced_no_overlay";    name = "4. Captura Balanced SEM overlay";                      sec = [int][Math]::Max(15, 300 * $scale);  instr = "PARE o overlay e troque o perfil da captura para Balanced (mantenha a captura ativa)." },
    @{ id = "5_capturing_balanced_with_overlay";  name = "5. Captura Balanced COM overlay";                    sec = [int][Math]::Max(30, 600 * $scale);  instr = "Mantenha a captura Balanced ativa e INICIE o overlay novamente." },
    @{ id = "6_overlay_hidden";                   name = "6. Overlay oculto";                                    sec = [int][Math]::Max(15, 300 * $scale);  instr = "Clique em OCULTAR overlay (mantendo a captura ativa)." },
    @{ id = "7_stability_continuous";             name = "7. Estabilidade continua (30 min)";                    sec = [int][Math]::Max(45, 1800 * $scale); instr = "Exiba o overlay novamente e deixe captura + overlay rodando continuamente." },
    @{ id = "8_after_stop";                       name = "8. Apos encerramento";                                 sec = [int][Math]::Max(15, 300 * $scale);  instr = "PARE o overlay e PARE a captura." }
)

$logicalCores = (Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfLogicalProcessors -Sum).Sum
if (-not $logicalCores) { $logicalCores = 16 }

function Sample-NexaTree([int]$DurationSec) {
    $samples = @()
    $endTime = (Get-Date).AddSeconds($DurationSec)
    while ((Get-Date) -lt $endTime) {
        $t0 = Get-Date
        $procs1 = Get-Process -Name "nexa-ai-player","msedgewebview2","python","conhost" -ErrorAction SilentlyContinue
        $cpu1 = @{}
        foreach ($p in $procs1) { try { $cpu1[$p.Id] = $p.CPU } catch {} }
        Start-Sleep -Seconds 2
        $dt = ((Get-Date) - $t0).TotalSeconds
        $procs2 = Get-Process -Name "nexa-ai-player","msedgewebview2","python","conhost" -ErrorAction SilentlyContinue

        $totalRamMb = 0.0
        $totalCpuPct = 0.0
        $wvCount = 0
        $procList = @()

        foreach ($p in $procs2) {
            try {
                $ramMb = [Math]::Round($p.WorkingSet64 / 1MB, 2)
                $prevCpu = if ($cpu1.ContainsKey($p.Id)) { $cpu1[$p.Id] } else { $p.CPU }
                $dCpu = [Math]::Max(0.0, ($p.CPU - $prevCpu))
                $cpuPct = [Math]::Round(($dCpu / ($dt * $logicalCores)) * 100.0, 2)
                $totalRamMb += $ramMb
                $totalCpuPct += $cpuPct
                if ($p.ProcessName -eq "msedgewebview2") { $wvCount++ }
                $procList += @{ pid = $p.Id; name = $p.ProcessName; ram_mb = $ramMb; cpu_pct = $cpuPct }
            } catch {}
        }

        $capFps = $null; $procFps = $null; $prevFps = $null; $latMs = $null
        try {
            $resp = Invoke-RestMethod -Uri "http://127.0.0" -TimeoutSec 1
            if ($resp.capture) {
                $capFps  = $resp.capture.capture_fps
                $procFps = $resp.capture.processing_fps
                $prevFps = $resp.capture.preview_fps
                $latMs   = $resp.capture.latency_ms
            }
        } catch {}

        $samples += [PSCustomObject]@{
            ram_mb = $totalRamMb
            cpu_pct = $totalCpuPct
            proc_count = $procList.Count
            wv_count = $wvCount
            cap_fps = $capFps
            proc_fps = $procFps
            prev_fps = $prevFps
            lat_ms = $latMs
            procs = $procList
        }
        $rem = [Math]::Max(0, [int]($endTime - (Get-Date)).TotalSeconds)
        Write-Progress -Activity "Coletando metricas da arvore Nexa" -Status "Restam ${rem}s | RAM: $([Math]::Round($totalRamMb,1)) MB | CPU: $([Math]::Round($totalCpuPct,2))%" -PercentComplete ([Math]::Min(100, [int]((($DurationSec - $rem) / [Math]::Max(1, $DurationSec)) * 100)))
    }
    Write-Progress -Activity "Coletando metricas da arvore Nexa" -Completed
    return $samples
}

$resultsMap = @{}
foreach ($st in $stages) {
    Write-Host "`n============================================================" -ForegroundColor Yellow
    Write-Host "$($st.name) -- Duracao: $($st.sec)s" -ForegroundColor Yellow
    Write-Host "ACAO: $($st.instr)" -ForegroundColor White
    Read-Host "Pressione ENTER quando o cenario estiver pronto para iniciar a medicao"
    $resultsMap[$st.id] = Sample-NexaTree -DurationSec $st.sec
}

Write-Host "`n============================================================" -ForegroundColor Yellow
Write-Host "ETAPA FINAL: Realize 10 ciclos de Iniciar -> Parar overlay na aba Overlay." -ForegroundColor Yellow
$cyclesDone = Read-Host "Digite quantos ciclos foram concluidos (padrao: 10)"
if (-not $cyclesDone) { $cyclesDone = 10 }

$rawPath = (Join-Path (Resolve-Path ".\scripts").Path "benchmark-raw-temp.json")
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($rawPath, ($resultsMap | ConvertTo-Json -Depth 6), $utf8NoBom)

python ".\scripts\merge_benchmark.py" $rawPath $cyclesDone $Mode
Remove-Item $rawPath -Force -ErrorAction SilentlyContinue
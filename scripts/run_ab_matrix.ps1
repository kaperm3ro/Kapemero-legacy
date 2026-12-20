<#
.SYNOPSIS
    Reproducible A/B, FrameGen, PGO, and Soak Test harness for Kapemero-Legacy v0.2.0+.
.DESCRIPTION
    Enforces a non-Admin session, clears inherited VICTORY_* variables, captures binary SHA-256
    and warm shader cache integrity (before/after), collects VICTORY_RAM_CENSUS=1 + VICTORY_MEM_IO_LOG=1,
    separates steady-state 3D frames (draws >= 500, being_made == 0) from cold shader compilation,
    computes mean/median/p95/p99 frametime + memory leak slope (MB/min), writes a detailed report,
    and appends a reproducible CSV row.
.EXAMPLE
    .\scripts\run_ab_matrix.ps1 -Case A0_Baseline
    .\scripts\run_ab_matrix.ps1 -Case A1_v020_Native
    .\scripts\run_ab_matrix.ps1 -Case A4_v020_PGO -VictoryExe C:\dev\Kapemero-legacy\target\pgo-use\release\victory.exe
    .\scripts\run_ab_matrix.ps1 -Case Soak_60m
    .\scripts\run_ab_matrix.ps1 -SummarizeOnly
#>
[CmdletBinding()]
param(
    [ValidateSet(
        'A0_Baseline',
        'A1_v020_Native',
        'A2_v020_AdaptiveMips',
        'A3_v020_MaxFPS',
        'A4_v020_PGO',
        'FG_2x_Quality',
        'FG_2x_Fast',
        'FG_3x_Quality',
        'FG_Debug_Visual',
        'Soak_60m'
    )]
    [string]$Case = 'A1_v020_Native',

    [string]$GameExe = 'E:\Grand Theft Auto VI\game\game_scarlett_master.exe',
    [string]$VictoryExe = '',
    [string]$LogDir = '',
    [string]$Note = '',
    [switch]$DryRun,
    [switch]$SummarizeOnly
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
if ([string]::IsNullOrWhiteSpace($LogDir)) {
    if (Test-Path -LiteralPath 'C:\GTA6_Work\logs' -PathType Container) {
        $LogDir = 'C:\GTA6_Work\logs'
    } else {
        $LogDir = Join-Path $repoRoot 'target\ab_logs'
    }
}
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
$csvPath = Join-Path $LogDir 'ab_v020_results.csv'

if ($SummarizeOnly) {
    if (-not (Test-Path -LiteralPath $csvPath -PathType Leaf)) {
        Write-Host "No A/B CSV found yet at: $csvPath" -ForegroundColor Yellow
        exit 0
    }
    Import-Csv -LiteralPath $csvPath | Format-Table -AutoSize case, duration_s, warm_n, mean_fps, median_fps, p95_ms, prep_ms, gpu_ms, peak_shared_mb, mem_slope_mb_min, fg_gpu_ms, dstorage_hit_pct, errors, cache_ok
    exit 0
}

# 1. Enforce non-Admin session.
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw "Refusing to run benchmark as Administrator (isolates AMD DxCache). Open a normal user PowerShell window."
}

# 2. Resolve binaries and D3D12Core.dll.
if ([string]::IsNullOrWhiteSpace($VictoryExe)) {
    if ($Case -eq 'A4_v020_PGO') {
        $VictoryExe = Join-Path $repoRoot 'target\pgo-use\release\victory.exe'
    } else {
        $VictoryExe = Join-Path $repoRoot 'target\release\victory.exe'
    }
}
if (-not (Test-Path -LiteralPath $VictoryExe -PathType Leaf)) {
    throw "victory.exe not found: $VictoryExe"
}
$victoryDir = Split-Path -Parent (Resolve-Path -LiteralPath $VictoryExe).Path
$agilityDll = Join-Path $victoryDir 'D3D12\D3D12Core.dll'
if (-not (Test-Path -LiteralPath $agilityDll -PathType Leaf)) {
    throw "Missing Agility SDK: $agilityDll"
}
if (-not (Test-Path -LiteralPath $GameExe -PathType Leaf)) {
    throw "Game EXE not found: $GameExe"
}

function Get-DirStats([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Container)) {
        return [pscustomobject]@{ Count = 0; MB = 0.0 }
    }
    $files = Get-ChildItem -LiteralPath $Path -File -Recurse -ErrorAction SilentlyContinue
    $bytes = ($files | Measure-Object -Property Length -Sum).Sum
    if ($null -eq $bytes) { $bytes = 0 }
    [pscustomobject]@{
        Count = @($files).Count
        MB    = [math]::Round($bytes / 1MB, 2)
    }
}

function Get-Percentile([double[]]$Sorted, [double]$P) {
    if ($Sorted.Count -eq 0) { return 0.0 }
    $idx = [int][math]::Round(($Sorted.Count - 1) * $P)
    if ($idx -lt 0) { $idx = 0 }
    if ($idx -ge $Sorted.Count) { $idx = $Sorted.Count - 1 }
    return $Sorted[$idx]
}

# 3. Build deterministic environment map for the selected A/B case.
$streamDir = if (Test-Path -LiteralPath 'C:\GTA6_SSD_Cache\stream_cache' -PathType Container) {
    'C:\GTA6_SSD_Cache\stream_cache'
} else {
    Join-Path $env:LOCALAPPDATA 'victory-rx580\stream_cache'
}

$envMap = [ordered]@{
    VICTORY_OUTPUT                    = '1280x720'
    VICTORY_RENDER_SCALE              = '0.67'
    VICTORY_SHARPEN                   = '0.45'
    VICTORY_ANISO                     = '4'
    VICTORY_TEXTURE_DROP_MIPS         = '1'
    VICTORY_AMBIENT                   = '0.75'
    VICTORY_AMBIENT_FLOOR             = '0.12'
    VICTORY_FLOOR_GLOSS_FIX           = '1'
    VICTORY_HALF_SHADOW               = '1'
    VICTORY_MESH_VS                   = '1'
    VICTORY_PRELUDE_BATCH             = '1'
    VICTORY_INDIRECT_SINGLE_FAST      = '1'
    VICTORY_RESIDENCY_PRIORITY        = '1'
    VICTORY_DSTORAGE_INFLATE_CACHE_MB = '32'
    VICTORY_ADAPTIVE_MIPS             = '0'
    VICTORY_DSTORAGE_LIBDEFLATE       = '1'
    VICTORY_AUDIO_MMCSS               = '1'
    VICTORY_ROOT_SIGNATURE_CACHE      = '1'
    VICTORY_OPT_VIEW_MIRROR           = '1'
    VICTORY_OPT_LIST_REUSE            = '1'
    VICTORY_OPT_RELEASE_HELD          = '1'
    VICTORY_LISTS_PER_ALLOCATOR       = '16'
    VICTORY_SEGMENT_TIGHT             = '85'
    VICTORY_CARD_COMPARE_EVERY        = '30'
    VICTORY_CARD_COMPARE_HOT_SPAN     = '90'
    VICTORY_CARD_COMPARE_EVERY_AHEAD  = '1'
    VICTORY_PIPELINE_LOWEST           = '1'
    VICTORY_IGPU_FG                   = '0'
    VICTORY_IGPU_FG_DEVICE            = 'same'
    VICTORY_IGPU_FG_MIN_FPS           = '0'
    VICTORY_IGPU_FG_FLOW              = '1'
    VICTORY_IGPU_FG_DEBUG             = '0'
    VICTORY_BCPACK_CACHE_DIR          = $streamDir
    VICTORY_LOG                       = 'info'
    VICTORY_RAM_CENSUS                = '1'
    VICTORY_MEM_IO_LOG                = '1'
}

switch ($Case) {
    'A0_Baseline' {
        $envMap['VICTORY_INDIRECT_SINGLE_FAST']      = '0'
        $envMap['VICTORY_RESIDENCY_PRIORITY']        = '0'
        $envMap['VICTORY_DSTORAGE_INFLATE_CACHE_MB'] = '0'
        $envMap['VICTORY_PRELUDE_BATCH']             = '0'
    }
    'A1_v020_Native' { }
    'A2_v020_AdaptiveMips' {
        $envMap['VICTORY_ADAPTIVE_MIPS'] = '1'
    }
    'A3_v020_MaxFPS' {
        $envMap['VICTORY_RENDER_SCALE']      = '0.58'
        $envMap['VICTORY_SHARPEN']           = '0.65'
        $envMap['VICTORY_ANISO']             = '2'
        $envMap['VICTORY_TEXTURE_DROP_MIPS'] = '2'
    }
    'A4_v020_PGO' { }
    'FG_2x_Quality' {
        $envMap['VICTORY_IGPU_FG']      = '2'
        $envMap['VICTORY_IGPU_FG_FLOW'] = '1'
    }
    'FG_2x_Fast' {
        $envMap['VICTORY_IGPU_FG']      = '2'
        $envMap['VICTORY_IGPU_FG_FLOW'] = '0'
    }
    'FG_3x_Quality' {
        $envMap['VICTORY_IGPU_FG']      = '3'
        $envMap['VICTORY_IGPU_FG_FLOW'] = '1'
    }
    'FG_Debug_Visual' {
        $envMap['VICTORY_IGPU_FG']       = '2'
        $envMap['VICTORY_IGPU_FG_FLOW']  = '1'
        $envMap['VICTORY_IGPU_FG_DEBUG'] = '1'
    }
    'Soak_60m' {
        $envMap['VICTORY_IGPU_FG']      = '2'
        $envMap['VICTORY_IGPU_FG_FLOW'] = '1'
    }
}

# Immutable safety locks.
$envMap['VICTORY_THIN']             = '0'
$envMap['VICTORY_MESH_PACKED']      = '0'
$envMap['VICTORY_SKIP_CLEAR']       = '0'
$envMap['VICTORY_KEEP_GPU_WRITTEN'] = '1'
$envMap['VICTORY_PLACED_COPIED']    = '1'

$sha256 = (Get-FileHash -LiteralPath $VictoryExe -Algorithm SHA256).Hash
Write-Host "=== Kapemero A/B Harness: $Case ===" -ForegroundColor Cyan
Write-Host "  Binary  : $VictoryExe"
Write-Host "  SHA-256 : $sha256"
Write-Host "  LogDir  : $LogDir"

if ($DryRun) {
    foreach ($k in $envMap.Keys) {
        Write-Host ("  {0,-34} = {1}" -f $k, $envMap[$k])
    }
    exit 0
}

# 4. Clear inherited VICTORY_* and snapshot shader/DX caches before launch.
Get-ChildItem Env:VICTORY_* -ErrorAction SilentlyContinue | ForEach-Object {
    Remove-Item -LiteralPath "Env:$($_.Name)" -ErrorAction SilentlyContinue
}
foreach ($k in $envMap.Keys) {
    Set-Item -LiteralPath "Env:$k" -Value $envMap[$k]
}

$victoryCacheDir = Join-Path $env:LOCALAPPDATA 'victory'
$amdDxCacheDir   = Join-Path $env:LOCALAPPDATA 'AMD\DxCache'
$vcBefore = Get-DirStats $victoryCacheDir
$dxBefore = Get-DirStats $amdDxCacheDir

$ts = Get-Date -Format 'yyyyMMdd_HHmmss'
$stdoutPath = Join-Path $LogDir "ab_${Case}_${ts}_stdout.txt"
$stderrPath = Join-Path $LogDir "ab_${Case}_${ts}_stderr.txt"
$reportPath = Join-Path $LogDir "ab_${Case}_${ts}_report.txt"

Write-Host "`nStarting GTA VI for case '$Case'. Close the game window cleanly (Alt+F4 / X) when done." -ForegroundColor Green
$sw = [Diagnostics.Stopwatch]::StartNew()
$proc = Start-Process -FilePath $VictoryExe `
    -ArgumentList @('run', '--execute', '--console', 'series-s', '--preset', 'kapemero-legacy', "`"$GameExe`"") `
    -WorkingDirectory $victoryDir `
    -RedirectStandardOutput $stdoutPath `
    -RedirectStandardError $stderrPath `
    -Wait -PassThru
$sw.Stop()
$durationS = [math]::Round($sw.Elapsed.TotalSeconds, 1)
$exitCode  = $proc.ExitCode

$vcAfter = Get-DirStats $victoryCacheDir
$dxAfter = Get-DirStats $amdDxCacheDir
$cacheOk = ($vcAfter.MB -ge ($vcBefore.MB * 0.95))

# 5. Stream-parse stderr log for steady-state 3D telemetry, memory slope, FG, and LRU stats.
$warmFps   = New-Object System.Collections.Generic.List[double]
$warmMs    = New-Object System.Collections.Generic.List[double]
$warmPrep  = New-Object System.Collections.Generic.List[double]
$warmGpu   = New-Object System.Collections.Generic.List[double]
$warmDraws = New-Object System.Collections.Generic.List[double]
$coldN     = 0
$commitSeries = New-Object System.Collections.Generic.List[double]
$peakCommit = 0.0
$peakShared = 0.0
$fgGpuMs    = $null
$fgFallback = $null
$dstorageHit = $null
$vsMeshN    = 0
$errorsN    = 0

$ansiRx = [regex]'\x1B\[[0-9;]*[A-Za-z]'
$fpsRx  = [regex]'([0-9]+\.[0-9]+)\s+fps,\s+([0-9]+\.[0-9]+)\s+ms/frame\s+\(([0-9]+\.[0-9]+)\s+preparing:.*?; ([0-9]+\.[0-9]+)\s+on the GPU;.*?\),\s+([0-9]+)\s+draws/frame.*?\(([0-9]+)\s+being made\)'

$reader = [System.IO.StreamReader]::new($stderrPath)
try {
    while ($null -ne ($raw = $reader.ReadLine())) {
        $line = $ansiRx.Replace($raw, '')
        if ($line -match 'vs_mesh=true') { $vsMeshN++ }
        if ($line -match 'ERROR|panicked|0x887A|0xC000001D') { $errorsN++ }

        $m = $fpsRx.Match($line)
        if ($m.Success) {
            $draws = [int]$m.Groups[5].Value
            $bm    = [int]$m.Groups[6].Value
            if ($draws -ge 500) {
                if ($bm -eq 0) {
                    $warmFps.Add([double]$m.Groups[1].Value)
                    $warmMs.Add([double]$m.Groups[2].Value)
                    $warmPrep.Add([double]$m.Groups[3].Value)
                    $warmGpu.Add([double]$m.Groups[4].Value)
                    $warmDraws.Add([double]$draws)
                } else {
                    $coldN++
                }
            }
        }
        if ($line -match 'mem/io 60s') {
            if ($line -match 'commit=([0-9]+)MB') {
                $c = [double]$Matches[1]
                $commitSeries.Add($c)
                if ($c -gt $peakCommit) { $peakCommit = $c }
            }
            if ($line -match 'shared=([0-9]+)MB') {
                $s = [double]$Matches[1]
                if ($s -gt $peakShared) { $peakShared = $s }
            }
        } elseif ($line -match 'RAM/VRAM census') {
            if ($line -match 'proc_priv=([0-9]+)MB') {
                $c = [double]$Matches[1]
                if ($c -gt $peakCommit) { $peakCommit = $c }
            }
            if ($line -match 'sh=([0-9]+)MB') {
                $s = [double]$Matches[1]
                if ($s -gt $peakShared) { $peakShared = $s }
            }
        }
        if ($line -match 'same-card FG:.*GPU ([0-9]+\.[0-9]+) ms per in-between') {
            $fgGpuMs = [double]$Matches[1]
        }
        if ($line -match 'same-card FG:\s*([0-9]+\.[0-9]+)\s*% of pixels fell back') {
            $fgFallback = [double]$Matches[1]
        }
        if ($line -match 'dstorage: sharded zlib LRU cache stats.*hit_pct=([0-9]+\.[0-9]+)%') {
            $dstorageHit = [double]$Matches[1]
        }
    }
} finally {
    $reader.Dispose()
}

$meanFps = 0.0; $medianFps = 0.0; $minFps = 0.0; $maxFps = 0.0
$meanMs = 0.0; $p95Ms = 0.0; $p99Ms = 0.0; $meanPrep = 0.0; $meanGpu = 0.0; $meanDraws = 0
if ($warmFps.Count -gt 0) {
    $sf = [double[]]$warmFps.ToArray(); [Array]::Sort($sf)
    $sm = [double[]]$warmMs.ToArray();  [Array]::Sort($sm)
    $meanFps   = [math]::Round(($warmFps | Measure-Object -Average).Average, 2)
    $medianFps = [math]::Round((Get-Percentile $sf 0.50), 2)
    $minFps    = [math]::Round($sf[0], 2)
    $maxFps    = [math]::Round($sf[$sf.Count - 1], 2)
    $meanMs    = [math]::Round(($warmMs | Measure-Object -Average).Average, 1)
    $p95Ms     = [math]::Round((Get-Percentile $sm 0.95), 1)
    $p99Ms     = [math]::Round((Get-Percentile $sm 0.99), 1)
    $meanPrep  = [math]::Round(($warmPrep | Measure-Object -Average).Average, 1)
    $meanGpu   = [math]::Round(($warmGpu | Measure-Object -Average).Average, 1)
    $meanDraws = [int][math]::Round(($warmDraws | Measure-Object -Average).Average, 0)
}

# Memory leak slope after 10-minute warm-up (commit samples are 1/min).
$memSlope = 0.0
if ($commitSeries.Count -ge 15) {
    $startIdx = 10
    $endIdx   = $commitSeries.Count - 1
    $memSlope = [math]::Round(($commitSeries[$endIdx] - $commitSeries[$startIdx]) / ($endIdx - $startIdx), 2)
} elseif ($commitSeries.Count -ge 2) {
    $memSlope = [math]::Round(($commitSeries[$commitSeries.Count - 1] - $commitSeries[0]) / ($commitSeries.Count - 1), 2)
}

$reportLines = @(
    "=== KAPEMERO-LEGACY A/B REPORT ($Case) ===",
    "Timestamp        : $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')",
    "Binary           : $VictoryExe",
    "SHA-256          : $sha256",
    "Duration         : $durationS s | ExitCode: $exitCode",
    "Victory Cache    : $($vcBefore.MB) MB ($($vcBefore.Count)) -> $($vcAfter.MB) MB ($($vcAfter.Count)) [Intact=$cacheOk]",
    "AMD DxCache      : $($dxBefore.MB) MB ($($dxBefore.Count)) -> $($dxAfter.MB) MB ($($dxAfter.Count))",
    "Warm 3D Samples  : n=$($warmFps.Count) (cold skipped=$coldN) | avg draws=$meanDraws",
    "3D FPS (Warm)    : mean=$meanFps | median=$medianFps | min=$minFps | max=$maxFps",
    "Frametime (Warm) : mean=$meanMs ms | p95=$p95Ms ms | p99=$p99Ms ms | CPU prep=$meanPrep ms | GPU=$meanGpu ms",
    "Memory Peak      : Commit=$peakCommit MB | DDR3 Shared Spill=$peakShared MB | Slope=$memSlope MB/min (n=$($commitSeries.Count))",
    "DStorage LRU Hit : $(if ($null -ne $dstorageHit) { "$dstorageHit%" } else { 'n/a' })",
    "FrameGen         : GPU=$(if ($null -ne $fgGpuMs) { "$fgGpuMs ms" } else { 'off/n/a' }) | Fallback=$(if ($null -ne $fgFallback) { "$fgFallback%" } else { 'n/a' })",
    "vs_mesh=true     : $vsMeshN pipelines",
    "Fatal/Errors     : $errorsN",
    "Note             : $Note",
    "Log              : $stderrPath"
)
$reportLines | Set-Content -LiteralPath $reportPath -Encoding UTF8

$row = [pscustomobject]@{
    timestamp        = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss')
    case             = $Case
    binary_sha256    = $sha256.Substring(0, 12)
    duration_s       = $durationS
    exit_code        = $exitCode
    warm_n           = $warmFps.Count
    cold_skipped     = $coldN
    mean_fps         = $meanFps
    median_fps       = $medianFps
    min_fps          = $minFps
    max_fps          = $maxFps
    mean_ms          = $meanMs
    p95_ms           = $p95Ms
    p99_ms           = $p99Ms
    prep_ms          = $meanPrep
    gpu_ms           = $meanGpu
    mean_draws       = $meanDraws
    peak_commit_mb   = $peakCommit
    peak_shared_mb   = $peakShared
    mem_slope_mb_min = $memSlope
    fg_gpu_ms        = $fgGpuMs
    fg_fallback_pct  = $fgFallback
    dstorage_hit_pct = $dstorageHit
    vs_mesh          = $vsMeshN
    errors           = $errorsN
    cache_ok         = $cacheOk
    note             = $Note
}
$row | Export-Csv -LiteralPath $csvPath -Append -NoTypeInformation

Write-Host ""
$reportLines | ForEach-Object { Write-Host $_ }
Write-Host "`nCSV updated: $csvPath" -ForegroundColor Cyan

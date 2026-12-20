<#
.SYNOPSIS
    Portable, non-Administrator CLI launcher for Kapemero-Legacy (Sandy Bridge + Polaris RX 580).
.EXAMPLE
    .\play-kapemero-legacy.ps1 -GameDir "E:\Grand Theft Auto VI\game"
    .\play-kapemero-legacy.ps1 -GameDir "E:\Grand Theft Auto VI\game" -Preset MaxFps -FrameGen 2 -DryRun
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$GameDir,

    [ValidateSet('Intacta', 'Equilibrado', 'Leve', 'MaxFps')]
    [string]$Preset = 'Equilibrado',

    [ValidateSet(0, 2, 3)]
    [int]$FrameGen = 2,

    [string]$VictoryExe = '',
    [string]$StreamCacheDir = '',
    [switch]$Benchmark,
    [switch]$DryRun,
    [switch]$AllowAdmin
)

$ErrorActionPreference = 'Stop'

# 1. Guard against Administrator session (isolates AMD DxCache).
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
$isAdmin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($isAdmin -and -not $AllowAdmin) {
    throw "Do not run as Administrator: elevated sessions isolate AMD DxCache and hurt shader loading. Re-run in a normal user terminal (or pass -AllowAdmin to override)."
}

# 2. Resolve victory.exe and game_scarlett_master.exe cleanly.
$scriptRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($VictoryExe)) {
    $candidates = @(
        (Join-Path $scriptRoot 'victory.exe'),
        (Join-Path $scriptRoot 'target\release\victory.exe')
    )
    $VictoryExe = $candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if ([string]::IsNullOrWhiteSpace($VictoryExe) -or -not (Test-Path -LiteralPath $VictoryExe -PathType Leaf)) {
    throw "victory.exe not found next to play-kapemero-legacy.ps1 or under target\release\. Pass -VictoryExe explicitly."
}
$victoryDir = Split-Path -Parent (Resolve-Path -LiteralPath $VictoryExe).Path
$agilityDll = Join-Path $victoryDir 'D3D12\D3D12Core.dll'
if (-not (Test-Path -LiteralPath $agilityDll -PathType Leaf)) {
    throw "Missing Microsoft Direct3D 12 Agility SDK at: $agilityDll (place D3D12Core.dll 1.620.2+ in D3D12\ next to victory.exe)."
}

$gameClean = $GameDir.Trim().Trim('"')
if (Test-Path -LiteralPath $gameClean -PathType Leaf) {
    $gameExe = (Resolve-Path -LiteralPath $gameClean).Path
} else {
    $direct = Join-Path $gameClean 'game_scarlett_master.exe'
    $nested = Join-Path $gameClean 'game\game_scarlett_master.exe'
    if (Test-Path -LiteralPath $direct -PathType Leaf) {
        $gameExe = (Resolve-Path -LiteralPath $direct).Path
    } elseif (Test-Path -LiteralPath $nested -PathType Leaf) {
        $gameExe = (Resolve-Path -LiteralPath $nested).Path
    } else {
        throw "game_scarlett_master.exe not found in '$gameClean'."
    }
}

# 3. Portable SSD Stream Cache default (preserves C:\GTA6_SSD_Cache if already present).
if ([string]::IsNullOrWhiteSpace($StreamCacheDir)) {
    if (Test-Path -LiteralPath 'C:\GTA6_SSD_Cache\stream_cache' -PathType Container) {
        $StreamCacheDir = 'C:\GTA6_SSD_Cache\stream_cache'
    } else {
        $StreamCacheDir = Join-Path $env:LOCALAPPDATA 'victory-rx580\stream_cache'
    }
}

# 4. Clear inherited VICTORY_* environment variables for reproducible runs.
Get-ChildItem Env:VICTORY_* -ErrorAction SilentlyContinue | ForEach-Object {
    Remove-Item -LiteralPath "Env:$($_.Name)" -ErrorAction SilentlyContinue
}

# 5. Apply clean v0.2.0 preset environment + immutable safety locks.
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
    VICTORY_RESIDENCY                 = '1'
    VICTORY_RESIDENCY_PRIORITY        = '1'
    VICTORY_DSTORAGE_INFLATE_CACHE_MB = '32'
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
    VICTORY_IGPU_FG                   = "$FrameGen"
    VICTORY_IGPU_FG_DEVICE            = 'same'
    VICTORY_IGPU_FG_MIN_FPS           = '0'
    VICTORY_IGPU_FG_FLOW              = '1'
    VICTORY_BCPACK_CACHE_DIR          = $StreamCacheDir
    VICTORY_LOG                       = 'info'
}

if ($Preset -eq 'MaxFps') {
    $envMap['VICTORY_RENDER_SCALE']      = '0.58'
    $envMap['VICTORY_SHARPEN']           = '0.65'
    $envMap['VICTORY_ANISO']             = '2'
    $envMap['VICTORY_TEXTURE_DROP_MIPS'] = '2'
}
if ($Benchmark) {
    $envMap['VICTORY_RAM_CENSUS'] = '1'
    $envMap['VICTORY_MEM_IO_LOG'] = '1'
}

# Locked safety invariants (always last).
$envMap['VICTORY_THIN']             = '0'
$envMap['VICTORY_MESH_PACKED']      = '0'
$envMap['VICTORY_SKIP_CLEAR']       = '0'
$envMap['VICTORY_KEEP_GPU_WRITTEN'] = '1'
$envMap['VICTORY_PLACED_COPIED']    = '1'

Write-Host "=== Kapemero-Legacy CLI ===" -ForegroundColor Cyan
Write-Host "  victory.exe : $VictoryExe"
Write-Host "  D3D12Core   : $agilityDll"
Write-Host "  Game EXE    : $gameExe"
Write-Host "  Preset      : $Preset | FrameGen: $(if ($FrameGen -eq 0) { 'Off' } else { "${FrameGen}x" }) | Benchmark: $Benchmark"
Write-Host "  StreamCache : $StreamCacheDir"

if ($DryRun) {
    Write-Host "`n[DryRun] Resolved environment (no process launched):" -ForegroundColor Yellow
    foreach ($k in $envMap.Keys) {
        Write-Host ("  {0,-34} = {1}" -f $k, $envMap[$k])
    }
    exit 0
}

foreach ($k in $envMap.Keys) {
    Set-Item -LiteralPath "Env:$k" -Value $envMap[$k]
}

Push-Location $victoryDir
try {
    & $VictoryExe run --execute --console series-s --preset kapemero-legacy $gameExe
    exit $LASTEXITCODE
} finally {
    Pop-Location
}

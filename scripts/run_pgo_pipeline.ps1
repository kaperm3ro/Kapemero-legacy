<#
.SYNOPSIS
    Guided, error-guarded Sandy Bridge PGO pipeline wrapper for Kapemero-Legacy.
.DESCRIPTION
    Automates `cargo xtask pgo` while enforcing every required guard:
      - Non-Admin execution check during live capture (preserves AMD DxCache).
      - Automatic copy of D3D12\D3D12Core.dll beside instrumented and PGO-use binaries.
      - Explicit VICTORY_PGO_FLUSH=1 + LLVM_PROFILE_FILE setup for clean .profraw flush.
      - Verification of hot engine functions via `llvm-profdata show --topn=25` before `pgo build`.
.EXAMPLE
    .\scripts\run_pgo_pipeline.ps1 -Stage Check
    .\scripts\run_pgo_pipeline.ps1 -Stage Instrument
    .\scripts\run_pgo_pipeline.ps1 -Stage Capture
    .\scripts\run_pgo_pipeline.ps1 -Stage MergeAndBuild
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Check', 'Instrument', 'Capture', 'Merge', 'Build', 'MergeAndBuild')]
    [string]$Stage,

    [string]$GameExe = 'E:\Grand Theft Auto VI\game\game_scarlett_master.exe',
    [string]$AgilitySourceDir = ''
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$rawDir   = Join-Path $repoRoot 'target\pgo\raw'
$merged   = Join-Path $repoRoot 'target\pgo\merged.profdata'
$genBin   = Join-Path $repoRoot 'target\pgo-gen\release\victory.exe'
$useBin   = Join-Path $repoRoot 'target\pgo-use\release\victory.exe'

function Resolve-AgilityDir {
    if (-not [string]::IsNullOrWhiteSpace($AgilitySourceDir) -and (Test-Path -LiteralPath (Join-Path $AgilitySourceDir 'D3D12Core.dll'))) {
        return $AgilitySourceDir
    }
    $cands = @(
        (Join-Path $repoRoot 'target\release\D3D12'),
        'C:\GTA6_Work\D3D12'
    )
    foreach ($c in $cands) {
        if (Test-Path -LiteralPath (Join-Path $c 'D3D12Core.dll') -PathType Leaf) {
            return $c
        }
    }
    throw "Could not find D3D12Core.dll automatically. Pass -AgilitySourceDir pointing to your D3D12 folder."
}

function Copy-AgilityBeside([string]$BinPath) {
    $src = Resolve-AgilityDir
    $dst = Join-Path (Split-Path -Parent $BinPath) 'D3D12'
    New-Item -ItemType Directory -Force -Path $dst | Out-Null
    Copy-Item -Path (Join-Path $src '*') -Destination $dst -Recurse -Force
    Write-Host "  Agility SDK staged -> $dst" -ForegroundColor DarkGray
}

function Find-LlvmProfdata {
    $sysroot = (& rustc --print sysroot).Trim()
    $tool = Get-ChildItem -Path (Join-Path $sysroot 'lib\rustlib') -Recurse -Filter 'llvm-profdata.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -eq $tool) {
        throw "llvm-profdata.exe not found. Run: rustup component add llvm-tools"
    }
    return $tool.FullName
}

Push-Location $repoRoot
try {
    switch ($Stage) {
        'Check' {
            & cargo xtask pgo check
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            $ag = Resolve-AgilityDir
            Write-Host "  agility_sdk   : $ag [OK]" -ForegroundColor Green
        }
        'Instrument' {
            & cargo xtask pgo instrument
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            Copy-AgilityBeside $genBin
            Write-Host "`nInstrumented binary ready: $genBin" -ForegroundColor Green
            Write-Host "Next step: run '.\scripts\run_pgo_pipeline.ps1 -Stage Capture' in a NORMAL (non-Admin) session." -ForegroundColor Cyan
        }
        'Capture' {
            $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
            if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
                throw "Refusing to run PGO capture as Administrator (isolates AMD DxCache)."
            }
            if (-not (Test-Path -LiteralPath $genBin -PathType Leaf)) {
                throw "Instrumented binary missing ($genBin). Run -Stage Instrument first."
            }
            if (-not (Test-Path -LiteralPath $GameExe -PathType Leaf)) {
                throw "Game EXE not found: $GameExe"
            }
            Copy-AgilityBeside $genBin
            New-Item -ItemType Directory -Force -Path $rawDir | Out-Null
            Get-ChildItem -LiteralPath $rawDir -Filter '*.profraw' -ErrorAction SilentlyContinue | Remove-Item -Force

            Get-ChildItem Env:VICTORY_* -ErrorAction SilentlyContinue | ForEach-Object {
                Remove-Item -LiteralPath "Env:$($_.Name)" -ErrorAction SilentlyContinue
            }
            $env:VICTORY_PGO_FLUSH = '1'
            $env:LLVM_PROFILE_FILE = (Join-Path $rawDir 'victory_%p_%m.profraw')
            $env:VICTORY_IGPU_FG   = '2'
            $env:VICTORY_IGPU_FG_DEVICE = 'same'
            $env:VICTORY_IGPU_FG_MIN_FPS = '0'
            $env:VICTORY_MESH_VS   = '1'
            $env:VICTORY_LOG       = 'info'

            Write-Host "=== PGO Profile Capture (Sandy Bridge) ===" -ForegroundColor Cyan
            Write-Host "  Play 8-10 min covering: menu -> on foot -> driving (HDD streaming) -> FrameGen 2x."
            Write-Host "  IMPORTANT: Close the game cleanly via Alt+F4 or the window X button (NEVER Task Manager)!" -ForegroundColor Yellow

            $genDir = Split-Path -Parent $genBin
            $proc = Start-Process -FilePath $genBin `
                -ArgumentList @('run', '--execute', '--console', 'series-s', '--preset', 'kapemero-legacy', "`"$GameExe`"") `
                -WorkingDirectory $genDir -Wait -PassThru
            Write-Host "Capture exited with code $($proc.ExitCode)."

            $raws = @(Get-ChildItem -LiteralPath $rawDir -Filter '*.profraw' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 0 })
            if ($raws.Count -eq 0) {
                throw "No non-empty .profraw files captured in $rawDir. Ensure the game was closed cleanly via Alt+F4 / X."
            }
            $totalMB = [math]::Round((($raws | Measure-Object -Property Length -Sum).Sum / 1MB), 2)
            Write-Host "Captured $($raws.Count) .profraw file(s) ($totalMB MB) in $rawDir." -ForegroundColor Green
            Write-Host "Next step: run '.\scripts\run_pgo_pipeline.ps1 -Stage MergeAndBuild'." -ForegroundColor Cyan
        }
        'Merge' {
            & cargo xtask pgo merge
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            $profdataTool = Find-LlvmProfdata
            Write-Host "`nTop 25 hot functions in merged.profdata:" -ForegroundColor Cyan
            $top = & $profdataTool show --topn=25 $merged
            $top | ForEach-Object { Write-Host $_ }
            $joined = $top -join "`n"
            if ($joined -notmatch 'victory_gpu|victory_hle|kapemero') {
                Write-Warning "Top 25 functions did not show victory_gpu/victory_hle/kapemero symbols. Verify that 3D gameplay was captured before relying on this profile."
            }
        }
        'Build' {
            & cargo xtask pgo build
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            Copy-AgilityBeside $useBin
            & $useBin --version
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            $hash = (Get-FileHash -LiteralPath $useBin -Algorithm SHA256).Hash
            Write-Host "`nPGO-optimized Sandy Bridge binary ready:" -ForegroundColor Green
            Write-Host "  Path    : $useBin"
            Write-Host "  SHA-256 : $hash"
            Write-Host "Validate A/B with: .\scripts\run_ab_matrix.ps1 -Case A4_v020_PGO" -ForegroundColor Cyan
        }
        'MergeAndBuild' {
            & $MyInvocation.MyCommand.Path -Stage Merge -GameExe $GameExe -AgilitySourceDir $AgilitySourceDir
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            & $MyInvocation.MyCommand.Path -Stage Build -GameExe $GameExe -AgilitySourceDir $AgilitySourceDir
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        }
    }
} finally {
    Pop-Location
}

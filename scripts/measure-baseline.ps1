#Requires -Version 5.1
<#
.SYNOPSIS
    Baseline measurements for the renderer decision (ADR-011), in one run.

.DESCRIPTION
    Builds the release exe in three renderer variants and, for each one, starts
    it -Runs times and measures:
      * exe size
      * time until the main window is visible (eframe shows it after the first frame)
      * working set and private bytes after -IdleSeconds at rest
      * CPU time consumed while idle, after -SettleSeconds (reactive mode should be ~0)
    Prints a Markdown table and saves it to target\measure\baseline.md.

    Safe: builds WITHOUT the `apply` feature; the app only reads system information.
    Windows will open and close on screen while it runs. Uses --lang=en so every
    run renders the same text.
#>
[CmdletBinding()]
param(
    [int]$Runs = 5,
    [int]$IdleSeconds = 5,
    [int]$SettleSeconds = 2,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
$outDir = 'target\measure'
New-Item -ItemType Directory -Force $outDir | Out-Null

$variants = @(
    [pscustomobject]@{ Name = 'glow';               Features = @() ;                                              ExtraArgs = @() }
    [pscustomobject]@{ Name = 'wgpu';               Features = @('--no-default-features', '--features', 'renderer-wgpu'); ExtraArgs = @() }
    [pscustomobject]@{ Name = 'glow+wgpu fallback'; Features = @('--features', 'renderer-wgpu');                  ExtraArgs = @() }
)

function Get-Median([double[]]$values) {
    $sorted = $values | Sort-Object
    $n = $sorted.Count
    if ($n % 2) { return $sorted[($n - 1) / 2] }
    return ($sorted[$n / 2 - 1] + $sorted[$n / 2]) / 2
}

# --- Build -------------------------------------------------------------------
foreach ($v in $variants) {
    $v | Add-Member -NotePropertyName Exe -NotePropertyValue (Join-Path $outDir ("pc_upgrade-{0}.exe" -f ($v.Name -replace '[^a-z]+', '_')))
    if ($SkipBuild -and (Test-Path $v.Exe)) { continue }
    Write-Host "==> build $($v.Name)" -ForegroundColor Cyan
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    & cargo build --release --locked -p pc_upgrade @($v.Features)
    if ($LASTEXITCODE -ne 0) { throw "build failed: $($v.Name)" }
    Copy-Item 'target\release\pc_upgrade.exe' $v.Exe -Force
    Write-Host ("    built in {0:n0} s" -f $sw.Elapsed.TotalSeconds)
}

# --- Measure -----------------------------------------------------------------
$rows = foreach ($v in $variants) {
    Write-Host "==> measure $($v.Name) ($Runs runs)" -ForegroundColor Cyan
    $startMs = @(); $wsMb = @(); $privMb = @(); $idleCpuMs = @(); $failures = 0
    for ($i = 1; $i -le $Runs; $i++) {
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $v.Exe -ArgumentList (@('--lang=en') + $v.ExtraArgs) -PassThru
        $visible = $false
        while ($sw.Elapsed.TotalSeconds -lt 20) {
            $p.Refresh()
            if ($p.HasExited) { break }
            if ($p.MainWindowHandle -ne [IntPtr]::Zero) { $visible = $true; break }
            Start-Sleep -Milliseconds 5
        }
        if (-not $visible) {
            $failures++
            if (-not $p.HasExited) { $p.Kill() }
            Write-Host "    run $i : window never appeared" -ForegroundColor Yellow
            continue
        }
        $startMs += $sw.Elapsed.TotalMilliseconds
        Start-Sleep -Seconds $SettleSeconds   # let start-up work (fonts, GL init) finish first
        $p.Refresh(); $cpuBefore = $p.TotalProcessorTime.TotalMilliseconds
        Start-Sleep -Seconds $IdleSeconds
        $p.Refresh()
        $idleCpuMs += ($p.TotalProcessorTime.TotalMilliseconds - $cpuBefore)
        $wsMb += $p.WorkingSet64 / 1MB
        $privMb += $p.PrivateMemorySize64 / 1MB
        [void]$p.CloseMainWindow()
        if (-not $p.WaitForExit(5000)) { $p.Kill() }
        Write-Host ("    run {0}: {1:n0} ms, WS {2:n1} MB" -f $i, $startMs[-1], $wsMb[-1])
    }
    $ok = $startMs.Count -gt 0
    [pscustomobject]@{
        Variant      = $v.Name
        'Exe (MB)'   = '{0:n2}' -f ((Get-Item $v.Exe).Length / 1MB)
        'Start (ms)' = if ($ok) { '{0:n0}' -f (Get-Median $startMs) } else { 'n/a' }
        'WS (MB)'    = if ($ok) { '{0:n1}' -f (Get-Median $wsMb) } else { 'n/a' }
        'Private (MB)' = if ($ok) { '{0:n1}' -f (Get-Median $privMb) } else { 'n/a' }
        "Idle CPU ($IdleSeconds s, ms)" = if ($ok) { '{0:n0}' -f (Get-Median $idleCpuMs) } else { 'n/a' }
        Failures     = $failures
    }
}

# --- Report ------------------------------------------------------------------
$cols = $rows[0].PSObject.Properties.Name
$md = @()
$md += "Baseline $(Get-Date -Format 'yyyy-MM-dd HH:mm') - $Runs runs per variant, medians. $([Environment]::OSVersion.VersionString)"
$md += ''
$md += '| ' + ($cols -join ' | ') + ' |'
$md += '|' + (($cols | ForEach-Object { '---' }) -join '|') + '|'
foreach ($r in $rows) { $md += '| ' + (($cols | ForEach-Object { $r.$_ }) -join ' | ') + ' |' }
$md | Set-Content -Encoding utf8 (Join-Path $outDir 'baseline.md')
$md | ForEach-Object { Write-Host $_ }

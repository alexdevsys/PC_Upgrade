#Requires -Version 5.1
<#
.SYNOPSIS
    Full local verification, run once before every commit/push (WORKFLOW.md).
    The CI runs exactly this script.

.DESCRIPTION
    fmt -> clippy (-D warnings) -> tests, for both feature variants (plus a clippy
    pass of the glow+wgpu renderer build):
      * read-only (default, what development builds use)
      * apply     (compiled only, never run against the real system: the tests
                   use the simulated backend and read-only queries)
    Stops at the first failing step. Read-only: modifies nothing outside target\.
#>
[CmdletBinding()]
param(
    # Skip the `apply` variant (faster inner loop; never before a push).
    [switch]$Quick
)

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

$steps = [System.Collections.Generic.List[object]]::new()
function Add-Step([string]$Name, [string[]]$CargoArgs) {
    $steps.Add([pscustomobject]@{ Name = $Name; Args = $CargoArgs })
}

Add-Step 'fmt'                 @('fmt', '--all', '--', '--check')
Add-Step 'clippy (read-only)'  @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
Add-Step 'test (read-only)'    @('test', '--workspace', '--locked')
if (-not $Quick) {
    Add-Step 'clippy (apply)'  @('clippy', '--workspace', '--all-targets', '--locked', '--features', 'pc_upgrade/apply', '--', '-D', 'warnings')
    Add-Step 'test (apply)'    @('test', '--workspace', '--locked', '--features', 'pc_upgrade/apply')
    # glow + wgpu fallback build (ADR-011): not shipped, but its code path must keep compiling.
    Add-Step 'clippy (glow+wgpu)' @('clippy', '-p', 'pc_upgrade', '--all-targets', '--locked', '--features', 'renderer-wgpu', '--', '-D', 'warnings')
}

$total = [System.Diagnostics.Stopwatch]::StartNew()
foreach ($step in $steps) {
    Write-Host "==> $($step.Name)" -ForegroundColor Cyan
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    & cargo @($step.Args)
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $($step.Name) (exit $LASTEXITCODE)" -ForegroundColor Red
        exit $LASTEXITCODE
    }
    Write-Host ("    ok in {0:n1} s" -f $sw.Elapsed.TotalSeconds)
}
Write-Host ("All checks passed in {0:n0} s." -f $total.Elapsed.TotalSeconds) -ForegroundColor Green

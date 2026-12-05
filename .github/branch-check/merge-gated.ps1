<#
.SYNOPSIS
  Run the shared branch-check module, then merge with --match-head-commit.
.DESCRIPTION
  Calls branch-check.sh (pr mode) through bash. Required checks come
  from required-checks.txt next to this script, else ci-gate. Runs it
  (Git for Windows bash preferred) and merges only if it passes. Never
  uses --admin. The web Merge button, admin merges and direct pushes are
  not covered.
.EXAMPLE
  .\merge-gated.ps1 -Repo tech-specs/desk -Pr 22 -Sha <40-hex> -DryRun
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Repo,
    [Parameter(Mandatory = $true)][int]$Pr,
    [Parameter(Mandatory = $true)][string]$Sha,
    [string]$Base = "main",
    [switch]$DryRun
)
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ($Repo -notmatch '^[^/]+/[^/]+$') { Write-Error "Repo must be OWNER/REPO"; exit 2 }
if ($Sha -notmatch '^[0-9a-fA-F]{40}$') { Write-Error "Sha must be a full 40-hex SHA"; exit 2 }
$Sha = $Sha.ToLowerInvariant()

$gh = if ($env:BRANCH_CHECK_GH) { $env:BRANCH_CHECK_GH } else { "gh" }
$module = if ($env:BRANCH_CHECK_SCRIPT) { $env:BRANCH_CHECK_SCRIPT } else { Join-Path $PSScriptRoot "branch-check.sh" }
if (-not (Test-Path -LiteralPath $module)) { Write-Error "module not found at $module"; exit 2 }

$bash = $null
if ($env:BRANCH_CHECK_BASH) { $bash = $env:BRANCH_CHECK_BASH }
elseif ($IsWindows -or $env:OS -eq "Windows_NT") {
    foreach ($c in @("$env:ProgramFiles\Git\bin\bash.exe", "${env:ProgramFiles(x86)}\Git\bin\bash.exe")) {
        if ($c -and (Test-Path -LiteralPath $c)) { $bash = $c; break }
    }
}
if (-not $bash) {
    $cmd = Get-Command bash -ErrorAction SilentlyContinue
    if ($cmd) { $bash = $cmd.Source }
}
if (-not $bash) { Write-Error "bash not found (install Git for Windows); fail closed"; exit 2 }

$reqFile = if ($env:BRANCH_CHECK_REQUIRED) { $env:BRANCH_CHECK_REQUIRED } else { Join-Path $PSScriptRoot "required-checks.txt" }
$req = if (Test-Path -LiteralPath $reqFile) { @("--require-file", $reqFile) } else { @("--require", "ci-gate") }

& $bash $module pr --repo $Repo --pr "$Pr" --sha $Sha --base $Base @req --bypass warn
$rc = $LASTEXITCODE
if ($rc -ne 0) {
    Write-Host "merge-gated: REFUSED (branch-check exit $rc); nothing merged"
    exit $rc
}

$mergeArgs = @("pr", "merge", "$Pr", "--repo", $Repo, "--match-head-commit", $Sha, "--merge")
if ($DryRun) {
    Write-Host ("merge-gated: dry-run, checks passed; would run: $gh " + ($mergeArgs -join " "))
    Write-Host "merge-gated: dry-run, no merge performed"
    exit 0
}
Write-Host "merge-gated: merging $Repo#$Pr at $Sha (no --admin)"
& $gh @mergeArgs
exit $LASTEXITCODE

<#
.SYNOPSIS
  Run the shared branch-check module, then merge with --match-head-commit.
.DESCRIPTION
  Calls branch-check.sh (pr mode) through bash. Required checks come
  from required-checks.txt next to this script, else ci-gate. Runs it
  (Git for Windows bash preferred) and merges only if it passes. Never
  uses --admin. The web Merge button, admin merges and direct pushes are
  not covered.
  Works on Windows PowerShell 5.1 and PowerShell 7+ (D-322): no
  the IsWindows variable (undefined on 5.1), usage errors exit 2, Git for Windows is
  also found in the per-user install under LOCALAPPDATA, and paths are
  handed to Git Bash as forward-slash paths.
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

# Exit 2 is the usage / fail-closed code. Write-Error under
# $ErrorActionPreference = "Stop" would end the script with exit 1 on
# Windows PowerShell 5.1, so usage errors write to stderr directly.
function Deny([string]$Message) {
    [Console]::Error.WriteLine($Message)
    exit 2
}

if ($Repo -notmatch '^[^/]+/[^/]+$') { Deny "Repo must be OWNER/REPO" }
if ($Sha -notmatch '^[0-9a-fA-F]{40}$') { Deny "Sha must be a full 40-hex SHA" }
$Sha = $Sha.ToLowerInvariant()

# The IsWindows automatic variable exists only in PowerShell 6+. Under Set-StrictMode -Version
# Latest, reading it on Windows PowerShell 5.1 throws. $env:OS is
# "Windows_NT" on every Windows PowerShell; the variable check covers
# PowerShell 6+ on other platforms.
$onWindows = ($env:OS -eq "Windows_NT")
if (-not $onWindows) {
    $isWinVar = Get-Variable -Name IsWindows -ErrorAction SilentlyContinue
    if ($null -ne $isWinVar -and $isWinVar.Value -eq $true) { $onWindows = $true }
}

# ConvertTo-BashPath PATH BASH: Git for Windows bash treats backslashes as
# escapes, so a Windows path such as C:\repo\branch-check.sh can arrive
# mangled. Hand it forward slashes (C:/repo/branch-check.sh), which Git
# Bash accepts. Only on Windows, and not for WSL bash (System32 or the
# WindowsApps execution alias), which does not read drive paths.
function ConvertTo-BashPath([string]$Path, [string]$Bash) {
    if (-not $onWindows) { return $Path }
    if ($Bash -match '(?i)[\\/](System32|SysWOW64|WindowsApps)[\\/]bash\.exe$') { return $Path }
    return ($Path -replace '\\', '/')
}

$gh = if ($env:BRANCH_CHECK_GH) { $env:BRANCH_CHECK_GH } else { "gh" }
$module = if ($env:BRANCH_CHECK_SCRIPT) { $env:BRANCH_CHECK_SCRIPT } else { Join-Path $PSScriptRoot "branch-check.sh" }
if (-not (Test-Path -LiteralPath $module)) { Deny "module not found at $module" }

$bash = $null
if ($env:BRANCH_CHECK_BASH) {
    $bash = $env:BRANCH_CHECK_BASH
    if (-not (Get-Command $bash -ErrorAction SilentlyContinue)) { Deny "BRANCH_CHECK_BASH not found: $bash; fail closed" }
}
elseif ($onWindows) {
    # System installs first, then the per-user Git for Windows install.
    $candidates = @(
        "$env:ProgramFiles\Git\bin\bash.exe",
        "$env:ProgramFiles\Git\usr\bin\bash.exe",
        "${env:ProgramFiles(x86)}\Git\bin\bash.exe",
        "$env:LOCALAPPDATA\Programs\Git\bin\bash.exe",
        "$env:LOCALAPPDATA\Programs\Git\usr\bin\bash.exe"
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) { $bash = $c; break }
    }
}
if (-not $bash) {
    # On Windows, skip the WSL launcher stubs in System32 and WindowsApps.
    foreach ($cmd in @(Get-Command bash -All -ErrorAction SilentlyContinue)) {
        if ($onWindows -and $cmd.Source -match '(?i)[\\/](System32|SysWOW64|WindowsApps)[\\/]bash\.exe$') { continue }
        if ($cmd.Source) { $bash = $cmd.Source; break }
    }
}
if (-not $bash) { Deny "bash not found (install Git for Windows); fail closed" }

$reqFile = if ($env:BRANCH_CHECK_REQUIRED) { $env:BRANCH_CHECK_REQUIRED } else { Join-Path $PSScriptRoot "required-checks.txt" }
$moduleArg = ConvertTo-BashPath $module $bash
if (Test-Path -LiteralPath $reqFile) {
    $req = @("--require-file", (ConvertTo-BashPath $reqFile $bash))
} else {
    $req = @("--require", "ci-gate")
}

& $bash $moduleArg pr --repo $Repo --pr "$Pr" --sha $Sha --base $Base @req --bypass warn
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

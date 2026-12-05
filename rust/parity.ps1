<#
.SYNOPSIS
Compares the Rust host with the .NET NativeAOT host through the COM ABI.

.DESCRIPTION
Builds rustolonia-parity, probes the .NET host (the reference), probes the Rust
host replaying the same input values, and writes a report of every difference.
See rust/PARITY.md.

.PARAMETER DotnetHost
The .NET host library to compare against. Defaults to RUSTOLONIA_HOST_LIB, a
host published by rust/build.ps1, or the downloaded release host, in that
order. It must be built from the current ABI header.

.PARAMETER Type
Limit the probe to these interfaces (for example IAvnTextBox, IAvnGridStatics).

.PARAMETER NoEffects
Skip side-effect tracking (faster, but no "effects" findings).

.PARAMETER FailOn
Exit with an error when the report has findings in these categories, for
example not-implemented,fails,create-failed.

.EXAMPLE
pwsh ./rust/parity.ps1
pwsh ./rust/parity.ps1 -Type IAvnTextBox
pwsh ./rust/parity.ps1 -FailOn not-implemented,create-failed
#>
param(
    [string]$DotnetHost,
    [string[]]$Type = @(),
    [switch]$NoEffects,
    [string[]]$FailOn = @(),
    [int]$Limit = 40,
    [string]$OutDir = (Join-Path $PSScriptRoot 'target' 'parity')
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

cargo build --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml') -p rustolonia-parity --release --locked
if ($LASTEXITCODE -ne 0) { throw 'building rustolonia-parity failed' }

$exe = Join-Path $PSScriptRoot 'target' 'release' 'rustolonia-parity'
if ($IsWindows -or $env:OS -eq 'Windows_NT') { $exe += '.exe' }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$common = @()
foreach ($t in $Type) { $common += @('--type', $t) }
if ($NoEffects) { $common += '--no-effects' }

$dotnet = Join-Path $OutDir 'dotnet.json'
$rust = Join-Path $OutDir 'rust.json'

$hostArgs = @()
if ($DotnetHost) { $hostArgs = @('--host-lib', $DotnetHost) }
& $exe probe --backend dotnet @hostArgs --out $dotnet @common
if ($LASTEXITCODE -ne 0) { throw 'probing the .NET host failed' }

& $exe probe --backend rust --like $dotnet --out $rust @common
if ($LASTEXITCODE -ne 0) { throw 'probing the Rust host failed' }

$diffArgs = @('--md', (Join-Path $OutDir 'report.md'), '--json', (Join-Path $OutDir 'report.json'), '--limit', $Limit)
if ($FailOn.Count -gt 0) { $diffArgs += @('--fail-on', ($FailOn -join ',')) }
& $exe diff $dotnet $rust @diffArgs
exit $LASTEXITCODE

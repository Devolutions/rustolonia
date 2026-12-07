<#
.SYNOPSIS
Renders the same AXAML scenes on the .NET core and the Rust core and compares
their visual trees, layout and pixels.

.DESCRIPTION
Builds rust/parity-scenes, runs it once per core (RUSTOLONIA_CORE=dotnet with
the NativeAOT host, then RUSTOLONIA_CORE=rust), and compares the dumps with
tools/ParityScenes. The .NET core is the reference. Writes report.md,
report.json and diff images to -OutDir. See rust/PARITY.md.

.PARAMETER DotnetHost
The .NET host library. Defaults to RUSTOLONIA_HOST_LIB, then a host published
under rust/target/dotnet-*. On Windows a host is published when none is found.
It must be built from this revision: the scene runner calls
IAvnApplication.DescribeVisualTree and CaptureWindow.

.PARAMETER PublishHost
Publish the .NET host first even when one is found (Windows).

.PARAMETER Scene
Only these scenes (file names under rust/parity-scenes/scenes, without .axaml).

.PARAMETER Baseline
The known-differences file. Default: rust/parity-scenes/baseline.json.

.PARAMETER UpdateBaseline
Record the current findings as the baseline.

.PARAMETER FailOnNew
Exit with an error when a finding is not in the baseline.

.PARAMETER SkipRun
Compare the dumps already in -OutDir without building or running the scenes.

.EXAMPLE
pwsh ./rust/parity-scenes.ps1
pwsh ./rust/parity-scenes.ps1 -Scene Buttons,Toggles
pwsh ./rust/parity-scenes.ps1 -FailOnNew
#>
param(
    [string]$DotnetHost,
    [switch]$PublishHost,
    [string[]]$Scene = @(),
    [string]$Baseline = (Join-Path $PSScriptRoot 'parity-scenes' 'baseline.json'),
    [switch]$UpdateBaseline,
    [switch]$FailOnNew,
    [switch]$SkipRun,
    [int]$SettleMs = 400,
    [string]$OutDir = (Join-Path $PSScriptRoot 'target' 'parity-scenes')
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repositoryRoot = Split-Path -Parent $PSScriptRoot
$onWindows = $IsWindows -or $env:OS -eq 'Windows_NT'
$hostFileName = if ($onWindows) { 'rustolonia_host.dll' } elseif ($IsMacOS) { 'librustolonia_host.dylib' } else { 'librustolonia_host.so' }

function Find-DotnetHost {
    if ($DotnetHost) { return (Resolve-Path -LiteralPath $DotnetHost).Path }
    if (-not $PublishHost -and $env:RUSTOLONIA_HOST_LIB -and (Test-Path -LiteralPath $env:RUSTOLONIA_HOST_LIB)) {
        return $env:RUSTOLONIA_HOST_LIB
    }
    if (-not $PublishHost) {
        $found = Get-ChildItem -Path (Join-Path $PSScriptRoot 'target') -Filter $hostFileName -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '[\\/]dotnet-[^\\/]+[\\/]publish[\\/]' } |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    if (-not $onWindows) {
        throw "No published .NET host: run rust/build.ps1 first, or pass -DotnetHost."
    }
    $arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq 'Arm64') { 'arm64' } else { 'x64' }
    $rid = "win-$arch"
    $artifacts = Join-Path $PSScriptRoot 'target' "dotnet-$rid"
    Write-Host "Publishing the .NET host for $rid..."
    dotnet publish (Join-Path $repositoryRoot 'host' 'Avalonia.Host.csproj') `
        -c Release -r $rid '-p:AvaloniaRustHostPlatform=Win32' --artifacts-path $artifacts | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'publishing the .NET host failed' }
    return Join-Path $artifacts 'publish' 'Avalonia.Host' "release_$rid" $hostFileName
}

function Invoke-Scenes([string]$Core, [string]$Dir) {
    if (Test-Path -LiteralPath $Dir) { Remove-Item -LiteralPath $Dir -Recurse -Force }
    $runArgs = @('--out', $Dir, '--settle-ms', $SettleMs)
    if ($Scene.Count -gt 0) { $runArgs += @('--scene', ($Scene -join ',')) }
    $previous = $env:RUSTOLONIA_CORE
    try {
        $env:RUSTOLONIA_CORE = $Core
        & $runner @runArgs
        if ($LASTEXITCODE -ne 0) { throw "the scene runner failed on the $Core core (exit $LASTEXITCODE)" }
    }
    finally {
        $env:RUSTOLONIA_CORE = $previous
    }
}

$dotnetDir = Join-Path $OutDir 'dotnet'
$rustDir = Join-Path $OutDir 'rust'

if (-not $SkipRun) {
    $hostLib = Find-DotnetHost
    $newestSource = Get-ChildItem -Path (Join-Path $repositoryRoot 'host') -Include '*.cs' -Recurse |
        Where-Object { $_.FullName -notmatch '[\\/](obj|bin)[\\/]' } |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($newestSource -and (Get-Item -LiteralPath $hostLib).LastWriteTime -lt $newestSource.LastWriteTime) {
        Write-Warning "The .NET host ($hostLib) is older than $($newestSource.FullName); pass -PublishHost if it lacks a change."
    }
    Write-Host ".NET host: $hostLib"

    # The runner has its own workspace (it enables rust-core) but shares the target directory.
    $previousTarget = $env:CARGO_TARGET_DIR
    $previousDownload = $env:RUSTOLONIA_NO_DOWNLOAD
    try {
        $env:CARGO_TARGET_DIR = Join-Path $PSScriptRoot 'target'
        $env:RUSTOLONIA_NO_DOWNLOAD = '1'
        cargo build --manifest-path (Join-Path $PSScriptRoot 'parity-scenes' 'Cargo.toml') --release
        if ($LASTEXITCODE -ne 0) { throw 'building rust/parity-scenes failed' }
    }
    finally {
        $env:CARGO_TARGET_DIR = $previousTarget
        $env:RUSTOLONIA_NO_DOWNLOAD = $previousDownload
    }
    $runner = Join-Path $PSScriptRoot 'target' 'release' 'parity-scenes'
    if ($onWindows) { $runner += '.exe' }

    $previousHost = $env:RUSTOLONIA_HOST_LIB
    try {
        $env:RUSTOLONIA_HOST_LIB = $hostLib
        Invoke-Scenes 'dotnet' $dotnetDir
    }
    finally {
        $env:RUSTOLONIA_HOST_LIB = $previousHost
    }
    Invoke-Scenes 'rust' $rustDir
}

$compareArgs = @('--reference', $dotnetDir, '--candidate', $rustDir, '--out', $OutDir, '--baseline', $Baseline)
if ($Scene.Count -gt 0) { $compareArgs += @('--scene', ($Scene -join ',')) }
if ($UpdateBaseline) { $compareArgs += '--update-baseline' }
if ($FailOnNew) { $compareArgs += '--fail-on-new' }
dotnet run --project (Join-Path $repositoryRoot 'tools' 'ParityScenes' 'ParityScenes.csproj') -c Release -- @compareArgs
exit $LASTEXITCODE

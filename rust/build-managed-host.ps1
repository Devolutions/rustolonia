#!/usr/bin/env pwsh
#Requires -Version 7.0
<#
.SYNOPSIS
Build the .NET host as a managed (JIT) assembly for the inner dev loop.

.DESCRIPTION
Builds host/Avalonia.Host.csproj with AvaloniaRustHostRuntime=Managed: the
host stays a JIT-compiled assembly, and DNNE adds a native library with the
NativeAOT host's file name and exports (rustolonia_host.dll,
librustolonia_host.so, librustolonia_host.dylib). A Rust application loads it
like the NativeAOT host, and the library starts the installed .NET runtime on
its first call. Rebuilding after a C# change is a plain incremental build with
no NativeAOT compilation; see rust/MANAGED_HOST.md.

With -Manifest, the host is composed with the application's compiled
presentation and view registry, the way build-app.ps1 composes the packaged
host, and reloads the presentation's AXAML views while the application runs.
Without it, the host is the code-first host.

The script ends by printing the RUSTOLONIA_HOST_LIB value that points an
application at the managed host.

.EXAMPLE
pwsh ./rust/build-managed-host.ps1
$env:RUSTOLONIA_HOST_LIB = '<printed path>'
cargo run --manifest-path rust/Cargo.toml -p rustolonia --example imperative_counter

.EXAMPLE
pwsh ./rust/build-managed-host.ps1 -Manifest ../my-app/avalonia-app.json
#>
param(
    # A consumer manifest (avalonia-app.json): compose its presentation project
    # and view registry into the host. Its other fields are not used.
    [string]$Manifest,
    # Compose a presentation project and view registry without a manifest.
    [string]$PresentationProject,
    [string]$ViewRegistryFile,
    [ValidateSet('Debug', 'Release')]
    [string]$Configuration = 'Debug',
    # Defaults to <manifest dir>/.avalonia/managed-host with -Manifest,
    # otherwise rust/target/managed-host (or managed-host-app with
    # -PresentationProject).
    [string]$ArtifactsPath,
    [string]$ProducerRoot,
    [ValidateSet('X11', 'Drm')]
    [string]$LinuxBackend = 'X11',
    # Include Avalonia's developer tools (F12), as build-app.ps1 -DeveloperTools.
    [switch]$DeveloperTools,
    # Build only Avalonia.Host, not the Avalonia projects it references:
    # the fast rebuild after changing host C# only.
    [switch]$HostOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'package-shared.ps1')

$rustoloniaRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($ProducerRoot)) { $ProducerRoot = Join-Path $rustoloniaRoot 'avalonia-src' }
Initialize-LocalProducerSubmodule -RustoloniaRoot $rustoloniaRoot -ProducerRoot $ProducerRoot
$producer = (Resolve-Path -LiteralPath $ProducerRoot).Path

if ($Manifest) {
    if ($PresentationProject -or $ViewRegistryFile) {
        throw 'Pass either -Manifest or -PresentationProject and -ViewRegistryFile, not both.'
    }
    $manifestPath = (Resolve-Path -LiteralPath $Manifest).Path
    $manifestDirectory = Split-Path -Parent $manifestPath
    $document = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json -AsHashtable
    foreach ($field in @('presentationProject', 'generatedRegistryFile')) {
        if ($document[$field] -isnot [string] -or [string]::IsNullOrWhiteSpace($document[$field])) {
            throw "Invalid consumer manifest: $field must be a non-empty string"
        }
    }
    $PresentationProject = [IO.Path]::GetFullPath($document.presentationProject, $manifestDirectory)
    $ViewRegistryFile = [IO.Path]::GetFullPath($document.generatedRegistryFile, $manifestDirectory)
    if (-not $ArtifactsPath) { $ArtifactsPath = Join-Path $manifestDirectory '.avalonia' 'managed-host' }
}
elseif ([bool]$PresentationProject -ne [bool]$ViewRegistryFile) {
    throw '-PresentationProject and -ViewRegistryFile go together.'
}
foreach ($path in @($PresentationProject, $ViewRegistryFile) | Where-Object { $_ }) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Not found: $path" }
}
if (-not $ArtifactsPath) {
    $name = if ($PresentationProject) { 'managed-host-app' } else { 'managed-host' }
    $ArtifactsPath = Join-Path $PSScriptRoot 'target' $name
}
$ArtifactsPath = [IO.Path]::GetFullPath($ArtifactsPath)

$rid = Get-DefaultConsumerRid
$target = Get-RidTargetInfo -Rid $rid -LinuxBackend $LinuxBackend
if ($target.Platform -eq 'OSX') {
    # Avalonia.Native's native library, as build.ps1 builds it.
    Ensure-RidPrerequisites -Rid $rid -ProducerRoot $producer -Configuration $Configuration
}

# Avalonia's resource and XAML build tasks load from the producer's build output.
$buildTasks = Join-Path $producer 'src' 'Avalonia.Build.Tasks'
if (-not (Test-Path -LiteralPath (Join-Path $buildTasks 'bin' $Configuration 'netstandard2.0' 'Avalonia.Build.Tasks.dll'))) {
    Invoke-Logged -WorkingDirectory $rustoloniaRoot -Command @(
        'dotnet', 'build', (Join-Path $buildTasks 'Avalonia.Build.Tasks.csproj'), '-c', $Configuration
    )
}

$properties = @(New-HostPublishProperties -ProducerRoot $producer -RustoloniaRoot $rustoloniaRoot -Rid $rid `
        -HostPlatform $target.Platform -DeveloperTools:$DeveloperTools) + '-p:AvaloniaRustHostRuntime=Managed'
if ($PresentationProject) {
    $properties += @(
        "-p:AvaloniaRustPresentationProjects=$PresentationProject",
        "-p:AvaloniaRustViewRegistryFile=$ViewRegistryFile"
    )
}
$command = @(
    'dotnet', 'build', (Join-Path $rustoloniaRoot 'host' 'Avalonia.Host.csproj'),
    '-c', $Configuration, '-r', $rid, '--artifacts-path', $ArtifactsPath
) + $properties
if ($HostOnly) { $command += @('--no-dependencies', '--no-restore') }
Invoke-Logged -WorkingDirectory $rustoloniaRoot -Command $command

$hostFile = Join-Path $ArtifactsPath 'bin' 'Avalonia.Host' "$($Configuration.ToLowerInvariant())_$rid" $target.HostFileName
if (-not (Test-Path -LiteralPath $hostFile -PathType Leaf)) {
    throw "The managed host library was not produced: $hostFile"
}
Write-Host ''
Write-Host "Managed host ready. Point an application at it with:"
if ($IsWindows) { Write-Host "  `$env:RUSTOLONIA_HOST_LIB = '$hostFile'" }
else { Write-Host "  export RUSTOLONIA_HOST_LIB='$hostFile'" }

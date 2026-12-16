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

With -Watch, the script hands the build to `dotnet watch` instead, which
builds the host, starts -Program with RUSTOLONIA_HOST_LIB pointing at it, and
applies each change to the host's C# to the running application with .NET Hot
Reload. A change Hot Reload cannot apply rebuilds the host and restarts the
application. Stop it with Ctrl+C.

.EXAMPLE
pwsh ./rust/build-managed-host.ps1
$env:RUSTOLONIA_HOST_LIB = '<printed path>'
cargo run --manifest-path rust/Cargo.toml -p rustolonia --example imperative_counter

.EXAMPLE
pwsh ./rust/build-managed-host.ps1 -Manifest ../my-app/avalonia-app.json

.EXAMPLE
pwsh ./rust/build-managed-host.ps1 -Watch -Program rust/target/debug/examples/imperative_counter.exe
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
    [switch]$HostOnly,
    # Run -Program under `dotnet watch` with .NET Hot Reload of the host's C#.
    [switch]$Watch,
    # The application to run with -Watch, built beforehand (cargo build).
    [string]$Program,
    [string[]]$ProgramArguments = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'package-shared.ps1')

$rustoloniaRoot = Split-Path -Parent $PSScriptRoot

# The directory of the dotnet on PATH, when hostfxr would not find that .NET
# without DOTNET_ROOT; $null on Windows, when DOTNET_ROOT is set, or when
# it is the registered or default install location.
function Get-UnregisteredDotnetRoot {
    if ($IsWindows -or $env:DOTNET_ROOT) { return $null }
    $dotnet = Get-Command dotnet -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $dotnet) { return $null }
    $file = [IO.FileInfo]::new($dotnet.Source)
    $target = $file.ResolveLinkTarget($true)
    $root = Split-Path -Parent ($target ? $target.FullName : $file.FullName)
    $arch = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    $known = @(foreach ($registration in "/etc/dotnet/install_location_$arch", '/etc/dotnet/install_location') {
            if (Test-Path -LiteralPath $registration -PathType Leaf) { (Get-Content -LiteralPath $registration -TotalCount 1).Trim() }
        })
    $known += if ($IsMacOS) { '/usr/local/share/dotnet' } else { '/usr/share/dotnet' }
    foreach ($location in $known) {
        if ($location -and [IO.Path]::TrimEndingDirectorySeparator($location) -eq $root) { return $null }
    }
    return $root
}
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
# MSBuild would resolve a relative path from host/, not from here.
if ($PresentationProject) {
    $PresentationProject = (Resolve-Path -LiteralPath $PresentationProject).Path
    $ViewRegistryFile = (Resolve-Path -LiteralPath $ViewRegistryFile).Path
}
if (-not $ArtifactsPath) {
    $name = if ($PresentationProject) { 'managed-host-app' } else { 'managed-host' }
    $ArtifactsPath = Join-Path $PSScriptRoot 'target' $name
}
$ArtifactsPath = [IO.Path]::GetFullPath($ArtifactsPath)

if ($Watch) {
    if (-not $Program) { throw '-Watch needs -Program: the application executable to run.' }
    if ($Configuration -ne 'Debug') { throw '.NET Hot Reload needs a Debug build: drop -Configuration Release with -Watch.' }
    if ($HostOnly) { throw '-HostOnly does not apply to -Watch: dotnet watch builds what changed.' }
    $Program = (Resolve-Path -LiteralPath $Program).Path
}
elseif ($Program -or $ProgramArguments.Count -gt 0) {
    throw '-Program and -ProgramArguments go with -Watch.'
}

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
$hostProject = Join-Path $rustoloniaRoot 'host' 'Avalonia.Host.csproj'
# The managed host starts the .NET runtime that hostfxr finds: DOTNET_ROOT,
# the registered install location (/etc/dotnet/install_location) or the
# platform default. A .NET installed for one user (dotnet-install.sh into
# ~/.dotnet) is none of these, and the application then aborts on its first
# call into the host. Point DOTNET_ROOT at the .NET this script builds with.
$dotnetRoot = Get-UnregisteredDotnetRoot
$hostFile = Join-Path $ArtifactsPath 'bin' 'Avalonia.Host' "$($Configuration.ToLowerInvariant())_$rid" $target.HostFileName

if ($Watch) {
    # dotnet watch takes no MSBuild properties on its command line, but MSBuild
    # reads environment variables as properties. StartAction=Program is how a
    # library project names the program `dotnet run` (and so dotnet watch)
    # starts; dotnet watch adds its Hot Reload agent as a startup hook, which
    # the managed host runs (host/Managed/StartupHooks.cs).
    $environment = [ordered]@{}
    foreach ($property in $properties) {
        $name, $value = $property.Substring(3).Split('=', 2)
        $environment[$name] = $value
    }
    $quoted = $ProgramArguments | ForEach-Object { if ($_ -match '[\s"]') { '"' + $_.Replace('"', '\"') + '"' } else { $_ } }
    $environment.RuntimeIdentifier = $rid
    $environment.ArtifactsPath = $ArtifactsPath
    $environment.StartAction = 'Program'
    $environment.StartProgram = $Program
    $environment.StartArguments = $quoted -join ' '
    $environment.StartWorkingDirectory = (Get-Location).Path
    $environment.RUSTOLONIA_HOST_LIB = $hostFile
    if ($dotnetRoot) { $environment.DOTNET_ROOT = $dotnetRoot }
    # dotnet watch takes an inotify instance for each directory it watches,
    # several hundred across the Avalonia projects, and Linux allows 128 per
    # user by default. Past the limit it stops, so poll instead.
    $instances = '/proc/sys/fs/inotify/max_user_instances'
    if ($IsLinux -and -not $env:DOTNET_USE_POLLING_FILE_WATCHER -and (Test-Path -LiteralPath $instances) -and
        [int](Get-Content -LiteralPath $instances -TotalCount 1) -lt 1024) {
        Write-Host "fs.inotify.max_user_instances is $(Get-Content -LiteralPath $instances -TotalCount 1): dotnet watch polls for changes."
        Write-Host 'Raise it (sudo sysctl fs.inotify.max_user_instances=1024) to have it notified instead.'
        $environment.DOTNET_USE_POLLING_FILE_WATCHER = '1'
    }
    $previous = @{}
    foreach ($name in $environment.Keys) {
        $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
        [Environment]::SetEnvironmentVariable($name, [string]$environment[$name], 'Process')
    }
    try {
        Invoke-Logged -WorkingDirectory $rustoloniaRoot -Command @(
            'dotnet', 'watch', '--project', $hostProject, '-c', $Configuration
        )
    }
    finally {
        foreach ($name in $previous.Keys) {
            [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process')
        }
    }
    return
}

$command = @(
    'dotnet', 'build', $hostProject,
    '-c', $Configuration, '-r', $rid, '--artifacts-path', $ArtifactsPath
) + $properties
if ($HostOnly) { $command += @('--no-dependencies', '--no-restore') }
Invoke-Logged -WorkingDirectory $rustoloniaRoot -Command $command

if (-not (Test-Path -LiteralPath $hostFile -PathType Leaf)) {
    throw "The managed host library was not produced: $hostFile"
}
Write-Host ''
Write-Host "Managed host ready. Point an application at it with:"
if ($IsWindows) { Write-Host "  `$env:RUSTOLONIA_HOST_LIB = '$hostFile'" }
else { Write-Host "  export RUSTOLONIA_HOST_LIB='$hostFile'" }
if ($dotnetRoot) {
    Write-Host "and, because the .NET runtime is not where the host looks by default:"
    Write-Host "  export DOTNET_ROOT='$dotnetRoot'"
}

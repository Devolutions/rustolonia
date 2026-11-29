#!/usr/bin/env pwsh
#Requires -Version 7.0
<#
.SYNOPSIS
Build a Rustolonia app for the browser with NetWasm.

.DESCRIPTION
Compiles a Rust crate (crate-type = ["staticlib"], exporting
`rustolonia_main`) for wasm32-unknown-emscripten, then publishes the NetWasm
browser host (host/NetWasm) with the static library linked in. NetWasm
(https://www.netwasm.com/) compiles the host, Avalonia and the BCL ahead of
time into one WebAssembly module; the site needs no dotnet.js or Mono runtime.
The static site is written to <OutputDirectory>.

Requirements: the Rust target wasm32-unknown-emscripten
(`rustup target add wasm32-unknown-emscripten`) and a .NET SDK 10.0.303 or
newer. NetWasm's SDK and toolchain restore from NuGet; no Emscripten SDK or
.NET workload is needed. See rust/PLATFORMS.md#browser-netwasm-experimental.
#>
param(
    # Cargo package to build. Defaults to the in-repo browser sample.
    [string]$Package = 'browser-sample',
    # Cargo manifest of the workspace or crate containing -Package.
    [string]$Manifest = (Join-Path $PSScriptRoot 'Cargo.toml'),
    [ValidateSet('Debug', 'Release')][string]$Configuration = 'Release',
    [string]$OutputDirectory = (Join-Path $PSScriptRoot 'target/browser-netwasm/publish'),
    # Serve the published site on http://localhost:<Port> after building.
    [switch]$Serve,
    [int]$Port = 8080,
    # Extra arguments for `dotnet publish` (for example --configfile).
    [string[]]$DotnetArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$repoRoot = Split-Path -Parent $PSScriptRoot
$target = 'wasm32-unknown-emscripten'
$profileDir = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }

# 1. Rust: static library for Emscripten's ABI, which NetWasm links as it
#    links the Emscripten archives SkiaSharp and HarfBuzzSharp ship. A panic
#    that unwound into managed code would abort anyway, so abort on panic.
$env:CARGO_PROFILE_RELEASE_PANIC = 'abort'
$env:CARGO_PROFILE_DEV_PANIC = 'abort'
$cargoArgs = @('build', '--manifest-path', $Manifest, '-p', $Package, '--target', $target)
if ($Configuration -eq 'Release') { $cargoArgs += '--release' }
& cargo @cargoArgs

$metadata = & cargo metadata --manifest-path $Manifest --format-version 1 --no-deps | ConvertFrom-Json
$libName = ($metadata.packages | Where-Object name -eq $Package | Select-Object -First 1).targets |
    Where-Object { $_.crate_types -contains 'staticlib' } | Select-Object -First 1 -ExpandProperty name
if (-not $libName) { throw "Package '$Package' has no staticlib target." }
$staticLib = Join-Path $metadata.target_directory "$target/$profileDir/lib$($libName.Replace('-', '_')).a"
if (-not (Test-Path $staticLib)) { throw "Expected static library was not produced: $staticLib" }

# NetWasm links it under the library name rustolonia_app, which the host's
# [LibraryImport("rustolonia_app")] names.
$appDir = Join-Path $metadata.target_directory 'browser-netwasm'
New-Item -ItemType Directory -Force -Path $appDir | Out-Null
$appLib = Join-Path $appDir 'rustolonia_app.a'
Copy-Item -LiteralPath $staticLib -Destination $appLib -Force

# 2. Avalonia.Browser's JavaScript modules (avalonia.js, ...), which the page
#    hands to the NetWasm module. As in rust/build-browser.ps1: restore the
#    input layout generator BunRunBuild builds, and skip the next .NET's
#    browser target framework, which the repository's SDK cannot restore.
$producerArgs = @('-p:AvsSkipBuildingNextTargetFrameworks=True') + $DotnetArgs
$avaloniaBrowser = Join-Path $repoRoot 'avalonia-src/src/Browser/Avalonia.Browser/Avalonia.Browser.csproj'
$browserBuildTasks = Join-Path $repoRoot 'avalonia-src/src/tools/Avalonia.Browser.BuildTasks/Avalonia.Browser.BuildTasks.csproj'
& dotnet restore $browserBuildTasks -nologo -v:minimal @producerArgs
& dotnet msbuild $avaloniaBrowser -t:BunRunBuild -nologo -v:minimal @producerArgs

# 3. NetWasm: publish the host with the Rust app linked in.
& dotnet publish (Join-Path $repoRoot 'host/NetWasm/Avalonia.Host.NetWasm.csproj') `
    -c $Configuration -o $OutputDirectory "-p:RustoloniaBrowserApp=$appLib" @producerArgs

Write-Host "NetWasm browser app published to $OutputDirectory"

if ($Serve) {
    $python = Get-Command python3, python -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $python) { throw 'Serving requires python3 on PATH; serve the output directory with any static web server instead.' }
    # The page loads ES modules (.mjs), which browsers only accept with a
    # JavaScript MIME type; Python's default map depends on the platform.
    $server = @'
import functools, http.server, sys
handler = http.server.SimpleHTTPRequestHandler
handler.extensions_map.update({".mjs": "text/javascript", ".js": "text/javascript", ".wasm": "application/wasm", ".json": "application/json"})
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), functools.partial(handler, directory=sys.argv[2])).serve_forever()
'@
    Write-Host "Serving http://localhost:$Port (Ctrl+C to stop)"
    & $python.Source -I -c $server $Port $OutputDirectory
}

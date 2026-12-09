#!/usr/bin/env pwsh
#Requires -Version 7.0
<#
.SYNOPSIS
Builds the static libnskia of one RID from the avalonia-nskia submodule and
nskia-patches, for the `nskia` static-deps component (build-nskia.yml).

.DESCRIPTION
Applies the patches listed in rust/release-manifest.json, runs NSkia's
`Native --static` build (Linux in NSkia's Ubuntu 20.04 Docker image, Windows
with clang-cl, macOS with Xcode), and copies the library, nskia-link.txt and
the licences to -Output.

The bindings must be generated first (`./build.sh GenerateBindings` in the
submodule, on Linux): CI passes them from its generate job. -Generate runs it
here instead.
#>
param(
    [Parameter(Mandatory)]
    [ValidateSet('win-x64', 'win-arm64', 'linux-x64', 'linux-arm64', 'osx-x64', 'osx-arm64')]
    [string]$Rid,

    [string]$NSkiaRoot,
    [string]$Output,
    [switch]$Generate
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot '..' 'common.ps1')

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..' '..' '..')).Path
if (-not $NSkiaRoot) { $NSkiaRoot = Join-Path $repoRoot 'avalonia-nskia' }
if (-not $Output) { $Output = Join-Path $repoRoot 'rust' 'target' 'nskia' $Rid }
if (-not (Test-Path -LiteralPath (Join-Path $NSkiaRoot 'build.sh'))) {
    throw "$NSkiaRoot is not an Avalonia.NSkia checkout: run git submodule update --init --recursive avalonia-nskia"
}
$NSkiaRoot = (Resolve-Path -LiteralPath $NSkiaRoot).Path

& (Join-Path $repoRoot 'nskia-patches' 'apply-nskia-patches.ps1') -NSkiaRoot $NSkiaRoot

$nukeArgs = @('Native', '--rid', $Rid, '--static')
if (-not $Generate) {
    if (-not (Test-Path -LiteralPath (Join-Path $NSkiaRoot 'native' 'generated'))) {
        throw "$NSkiaRoot/native/generated is missing: generate the bindings first (-Generate, on Linux)"
    }
    $nukeArgs += @('--skip', 'GenerateBindings')
}
Push-Location $NSkiaRoot
try {
    if ($IsWindows) {
        & pwsh -NoProfile -File ./build.ps1 @nukeArgs
    }
    else {
        & chmod +x ./build.sh ./native/build-native.sh
        # The Linux build first makes NSkia's Docker image, whose apt and
        # key-server downloads fail now and then: retry, reusing its layers.
        for ($attempt = 1; ; $attempt++) {
            try {
                & ./build.sh @nukeArgs
                break
            }
            catch {
                if ($attempt -ge 3) { throw }
                Write-Warning "NSkia's native build failed (attempt $attempt of 3), retrying: $_"
                Start-Sleep -Seconds (30 * $attempt)
            }
        }
    }
}
finally {
    Pop-Location
}

$built = Join-Path $NSkiaRoot 'native' 'out' "$Rid-static"
$library = if ($Rid.StartsWith('win-')) { 'nskia.lib' } else { 'libnskia.a' }
foreach ($name in @($library, 'nskia-link.txt')) {
    if (-not (Test-Path -LiteralPath (Join-Path $built $name) -PathType Leaf)) {
        throw "The build did not produce $built/$name"
    }
}

# The archive must hold one architecture, the RID's.
$libraryPath = Join-Path $built $library
if ($Rid.StartsWith('win-')) {
    $expected = if ($Rid -eq 'win-arm64') { 0xAA64 } else { 0x8664 }
    $machine = Get-CoffArchiveMachine -Path $libraryPath
    if ($machine -ne $expected) { throw ('{0} is for machine 0x{1:X4}, not 0x{2:X4}' -f $library, $machine, $expected) }
}
elseif ($Rid.StartsWith('osx-')) {
    $expected = if ($Rid -eq 'osx-arm64') { 0x0100000C } else { 0x01000007 }
    $cpu = Get-MachOArchiveCpuType -Path $libraryPath
    if ($cpu -ne $expected) { throw ('{0} is for CPU type 0x{1:X8}, not 0x{2:X8}' -f $library, $cpu, $expected) }
}

if (Test-Path -LiteralPath $Output) { Remove-Item -LiteralPath $Output -Recurse -Force }
New-Item -ItemType Directory -Force -Path $Output | Out-Null
Copy-Item -Path (Join-Path $built '*') -Destination $Output -Recurse -Force
New-Item -ItemType Directory -Force -Path (Join-Path $Output 'licenses') | Out-Null
Copy-Item -LiteralPath (Join-Path $NSkiaRoot 'LICENSE') -Destination (Join-Path $Output 'licenses' 'NSkia-LICENSE.txt') -Force

$size = (Get-Item -LiteralPath (Join-Path $Output $library)).Length
Write-Host ("libnskia {0}: {1} ({2:N0} bytes) in {3}" -f $Rid, $library, $size, $Output)

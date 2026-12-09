#!/usr/bin/env pwsh
#Requires -Version 7.0
<#
.SYNOPSIS
Applies Rustolonia's patches to an Avalonia.NSkia checkout.

.DESCRIPTION
Rustolonia builds NSkia's native library and vendors its Rust bindings from the
`avalonia-nskia` submodule, pinned to an upstream AvaloniaUI/Avalonia.NSkia
commit. The patches, applied in the order `rust/release-manifest.json` lists
them under `nskia.patches`, add what upstream does not have yet: the Rust
binding generator and the static library build.

.PARAMETER NSkiaRoot
Path to the NSkia checkout to patch.

.PARAMETER Check
Instead of applying, verify every patch applies cleanly or is already applied
(for CI and after bumping the submodule).

.EXAMPLE
pwsh ./nskia-patches/apply-nskia-patches.ps1 -NSkiaRoot ./avalonia-nskia

.EXAMPLE
pwsh ./nskia-patches/apply-nskia-patches.ps1 -NSkiaRoot ./avalonia-nskia -Check
#>
param(
    [Parameter(Mandatory)][string]$NSkiaRoot,
    [switch]$Check
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$nskiaRoot = (Resolve-Path -LiteralPath $NSkiaRoot).Path
$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if (-not (Test-Path (Join-Path $nskiaRoot '.git'))) {
    throw "NSkiaRoot is not a git checkout: '$nskiaRoot'. The patches apply with git apply."
}

$manifest = Get-Content -LiteralPath (Join-Path $repoRoot 'rust' 'release-manifest.json') -Raw | ConvertFrom-Json
$patches = foreach ($entry in $manifest.nskia.patches) {
    # Absolute paths: git -C reinterprets relative patch paths against the target tree.
    $path = Join-Path $repoRoot $entry.path
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Patch not found: $path"
    }
    $actual = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $entry.sha256) {
        throw "$($entry.path) has sha256 $actual, but rust/release-manifest.json records $($entry.sha256)."
    }
    $path
}

if ($Check) {
    # Each patch applies on top of the ones before it: check them in order
    # against the pinned commit, in a scratch index, leaving the checkout as is.
    $index = Join-Path ([IO.Path]::GetTempPath()) "nskia-check-$([guid]::NewGuid()).index"
    $previous = $env:GIT_INDEX_FILE
    $env:GIT_INDEX_FILE = $index
    try {
        & git -C $nskiaRoot read-tree HEAD
        foreach ($path in $patches) {
            $PSNativeCommandUseErrorActionPreference = $false
            & git -C $nskiaRoot apply --cached $path 2>$null
            $applied = $LASTEXITCODE -eq 0
            $PSNativeCommandUseErrorActionPreference = $true
            if (-not $applied) {
                throw "$(Split-Path -Leaf $path) does not apply to $(git -C $nskiaRoot rev-parse HEAD) after the patches before it. Rebase it (see nskia-patches/README.md)."
            }
            Write-Host "OK: $(Split-Path -Leaf $path) applies"
        }
    }
    finally {
        $env:GIT_INDEX_FILE = $previous
        Remove-Item -LiteralPath $index -Force -ErrorAction SilentlyContinue
    }
    return
}

foreach ($path in $patches) {
    $name = Split-Path -Leaf $path
    # Probes are allowed to fail: a non-zero exit from --check just means
    # the patch is not applicable in that direction.
    $PSNativeCommandUseErrorActionPreference = $false
    & git -C $nskiaRoot apply --check $path 2>$null
    $appliesCleanly = $LASTEXITCODE -eq 0
    & git -C $nskiaRoot apply --reverse --check $path 2>$null
    $alreadyApplied = $LASTEXITCODE -eq 0
    $PSNativeCommandUseErrorActionPreference = $true
    if ($appliesCleanly) {
        & git -C $nskiaRoot apply $path
        Write-Host "Applied $name"
    }
    elseif ($alreadyApplied) {
        Write-Host "Skipping $name (already applied)"
    }
    else {
        throw "$name does not apply. Rebase it onto this NSkia revision (see nskia-patches/README.md)."
    }
}
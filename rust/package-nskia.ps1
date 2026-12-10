#!/usr/bin/env pwsh
#Requires -Version 7.0
<#
.SYNOPSIS
Packages the extracted `nskia` static-deps component as the release assets
rustolonia-nskia-<version>-<rid>.tar.gz that rustolonia-nskia-sys's build.rs
downloads (verified against nskia-checksums.txt).

.DESCRIPTION
Each archive holds one RID's directory of the component at its root: the
static library, nskia-link.txt, the licences and the provenance. The archives
are deterministic: the same component gives the same bytes.
#>
param(
    [Parameter(Mandatory)][string]$ComponentDir,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$')][string]$Version,
    [Parameter(Mandatory)][string]$OutputDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'static-deps' 'common.ps1')
. (Join-Path $PSScriptRoot 'package-shared.ps1')

$component = Read-StaticDepsJson -Path (Join-Path $ComponentDir 'nskia.json')
Assert-StaticDepsManifest -Manifest $component
if ([string]$component['component'] -ne 'nskia') { throw "$ComponentDir is not the nskia component." }

New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
foreach ($rid in $script:StaticDepsRids['nskia']) {
    $ridDir = Join-Path $ComponentDir $rid
    $files = @(Get-ChildItem -LiteralPath $ridDir -File -Recurse |
        ForEach-Object { [IO.Path]::GetRelativePath($ridDir, $_.FullName) })
    foreach ($required in @(Get-StaticDepsRequiredFiles -Component 'nskia' | Where-Object { $_.StartsWith("$rid/") })) {
        if ($files.Replace('\', '/') -notcontains $required.Substring($rid.Length + 1)) {
            throw "The nskia component has no $required."
        }
    }
    $asset = Join-Path $OutputDir "rustolonia-nskia-$Version-$rid.tar.gz"
    New-DeterministicTarGz -SourceDirectory $ridDir -RelativePaths $files -Destination $asset
    Write-Host ("{0} ({1:N0} bytes)" -f [IO.Path]::GetFileName($asset), (Get-Item -LiteralPath $asset).Length)
}

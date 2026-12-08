<#
.SYNOPSIS
Copies Avalonia's Simple theme XAML into rustolonia-theme-simple, the Rust
core's Simple theme (rust/rustolonia-theme-simple/src/lib.rs).

.DESCRIPTION
The files are vendored (the crate is published on its own) from the
avalonia-src submodule, which the .NET host is built from too. Run this after
updating avalonia-src; it refreshes the palette, the strings and every
control theme the core already uses.

.PARAMETER Add
Control theme files to start using, for example Expander,TabControl (file
names under Avalonia.Themes.Simple/Controls, without .xaml). Then list the
control in CONTROLS in rust/rustolonia-theme-simple/src/lib.rs.

.EXAMPLE
pwsh ./rust/sync-simple-theme.ps1
pwsh ./rust/sync-simple-theme.ps1 -Add Expander
#>
param([string[]]$Add = @())

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$avalonia = Join-Path $PSScriptRoot '..' 'avalonia-src'
$source = Join-Path $avalonia 'src' 'Avalonia.Themes.Simple'
$target = Join-Path $PSScriptRoot 'rustolonia-theme-simple' 'simple'
if (-not (Test-Path -LiteralPath (Join-Path $source 'SimpleTheme.xaml'))) {
    throw "Avalonia sources not found at ${source}: run git submodule update --init avalonia-src"
}

$controls = @()
$controlsDir = Join-Path $target 'Controls'
if (Test-Path -LiteralPath $controlsDir) {
    $controls += Get-ChildItem -LiteralPath $controlsDir -Filter '*.xaml' | ForEach-Object { $_.BaseName }
}
$controls = @($controls + ($Add | ForEach-Object { $_ -split ',' }) | Where-Object { $_ } | Sort-Object -Unique)

New-Item -ItemType Directory -Force -Path (Join-Path $target 'Accents'), (Join-Path $target 'Strings'), $controlsDir | Out-Null
Copy-Item -LiteralPath (Join-Path $source 'Accents' 'Base.xaml') -Destination (Join-Path $target 'Accents' 'Base.xaml')
# Avalonia.Themes.Simple links the Fluent theme's strings.
Copy-Item -LiteralPath (Join-Path $avalonia 'src' 'Avalonia.Themes.Fluent' 'Strings' 'InvariantResources.xaml') -Destination (Join-Path $target 'Strings' 'InvariantResources.xaml')
foreach ($name in $controls) {
    $file = Join-Path $source 'Controls' "$name.xaml"
    if (-not (Test-Path -LiteralPath $file)) { throw "No Simple control theme $file" }
    Copy-Item -LiteralPath $file -Destination (Join-Path $controlsDir "$name.xaml")
}
Copy-Item -LiteralPath (Join-Path $avalonia 'licence.md') -Destination (Join-Path $target 'LICENSE.md')

$revision = git -C $avalonia describe --tags --always 2>$null
Set-Content -LiteralPath (Join-Path $target 'SOURCE.txt') -Value @(
    "Avalonia.Themes.Simple from avalonia-src $revision (MIT, see LICENSE.md)."
    'Vendored by rust/sync-simple-theme.ps1; edit there, not here.'
)
Write-Host "Synced the palette, the strings and $($controls.Count) control themes into $target"

<#
.SYNOPSIS
Copies Avalonia's Fluent theme XAML into rustolonia-theme-fluent, the Rust
core's Fluent theme (rust/rustolonia-theme-fluent/src/lib.rs).

.DESCRIPTION
The Rust core renders with Avalonia's own Fluent resources and control
themes, so it looks and lays out like the .NET core. The files are vendored
(the crate is published on its own) from the avalonia-src submodule, which
the .NET host is built from too. Run this after updating avalonia-src; it
refreshes the resource files and every control theme the core already uses.

.PARAMETER Add
Control theme files to start using, for example Expander,TabControl (file
names under Avalonia.Themes.Fluent/Controls, without .xaml). Then list the
control in CONTROLS in rust/rustolonia-theme-fluent/src/lib.rs.

.EXAMPLE
pwsh ./rust/sync-fluent-theme.ps1
pwsh ./rust/sync-fluent-theme.ps1 -Add Expander
#>
param([string[]]$Add = @())

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$source = Join-Path $PSScriptRoot '..' 'avalonia-src' 'src' 'Avalonia.Themes.Fluent'
$target = Join-Path $PSScriptRoot 'rustolonia-theme-fluent' 'fluent'
if (-not (Test-Path -LiteralPath (Join-Path $source 'FluentTheme.xaml'))) {
    throw "Avalonia sources not found at ${source}: run git submodule update --init avalonia-src"
}

$accents = @('BaseColorsPalette', 'BaseResources', 'FluentControlResources')
$controls = @()
$controlsDir = Join-Path $target 'Controls'
if (Test-Path -LiteralPath $controlsDir) {
    $controls += Get-ChildItem -LiteralPath $controlsDir -Filter '*.xaml' | ForEach-Object { $_.BaseName }
}
$controls = @($controls + ($Add | ForEach-Object { $_ -split ',' }) | Where-Object { $_ } | Sort-Object -Unique)

New-Item -ItemType Directory -Force -Path (Join-Path $target 'Accents'), $controlsDir | Out-Null
foreach ($name in $accents) {
    Copy-Item -LiteralPath (Join-Path $source 'Accents' "$name.xaml") -Destination (Join-Path $target 'Accents' "$name.xaml")
}
# The control themes' strings (menu headers, picker labels).
New-Item -ItemType Directory -Force -Path (Join-Path $target 'Strings') | Out-Null
Copy-Item -LiteralPath (Join-Path $source 'Strings' 'InvariantResources.xaml') -Destination (Join-Path $target 'Strings' 'InvariantResources.xaml')
foreach ($name in $controls) {
    $file = Join-Path $source 'Controls' "$name.xaml"
    if (-not (Test-Path -LiteralPath $file)) { throw "No Fluent control theme $file" }
    Copy-Item -LiteralPath $file -Destination (Join-Path $controlsDir "$name.xaml")
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..' 'avalonia-src' 'licence.md') -Destination (Join-Path $target 'LICENSE.md')

$revision = git -C (Join-Path $PSScriptRoot '..' 'avalonia-src') describe --tags --always 2>$null
Set-Content -LiteralPath (Join-Path $target 'SOURCE.txt') -Value @(
    "Avalonia.Themes.Fluent from avalonia-src $revision (MIT, see LICENSE.md)."
    'Vendored by rust/sync-fluent-theme.ps1; edit there, not here.'
)
Write-Host "Synced $($accents.Count) resource files and $($controls.Count) control themes into $target"

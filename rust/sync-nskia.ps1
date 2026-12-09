<#
.SYNOPSIS
Copies NSkia's nskia-sys crate (Rust bindings of libnskia) into
rust/rustolonia-nskia-sys, the bindings the Rust core's Skia renderer uses.

.DESCRIPTION
NSkia's generator writes rust/nskia-sys/src/generated in an NSkia checkout
(./build.sh GenerateBindings). The crate is vendored here with the modules the
core uses (core and ganesh), so building Rustolonia needs no NSkia checkout.
It is published with the other Rustolonia crates, under their version, as
rustolonia-nskia-sys. The binding hash in generated/mod.rs must match the
libnskia the application loads at run time: run this whenever libnskia is
updated.

.PARAMETER NSkia
The NSkia checkout to copy from.

.PARAMETER Modules
The generator modules to vendor (bindings/modules.jsonc in NSkia).

.EXAMPLE
pwsh ./rust/sync-nskia.ps1 -NSkia ../Avalonia.NSkia
#>
param(
    [Parameter(Mandatory)][string]$NSkia,
    [string[]]$Modules = @('core', 'ganesh')
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$source = Join-Path $NSkia 'rust' 'nskia-sys'
$target = Join-Path $PSScriptRoot 'rustolonia-nskia-sys'
$generated = Join-Path $source 'src' 'generated'
if (-not (Test-Path -LiteralPath (Join-Path $generated 'mod.rs'))) {
    throw "No generated bindings in ${generated}: run ./build.sh GenerateBindings in the NSkia checkout"
}

if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $target 'src' 'generated') | Out-Null
foreach ($file in 'Cargo.toml', 'build.rs') {
    Copy-Item -LiteralPath (Join-Path $source $file) -Destination $target
}
# NSkia's license (MIT) travels with the bindings.
Copy-Item -LiteralPath (Join-Path $NSkia 'LICENSE') -Destination $target
foreach ($file in 'lib.rs', 'mirror.rs', 'dynamic.rs') {
    Copy-Item -LiteralPath (Join-Path $source 'src' $file) -Destination (Join-Path $target 'src')
}
foreach ($file in @('mod.rs', 'types.rs', 'enums.rs') + ($Modules | ForEach-Object { "$_.rs" })) {
    Copy-Item -LiteralPath (Join-Path $generated $file) -Destination (Join-Path $target 'src' 'generated')
}

# The vendored crate offers only the vendored modules.
$mod = Join-Path $target 'src' 'generated' 'mod.rs'
$text = (Get-Content -LiteralPath $mod -Raw) -replace "`r", ''
$text = [regex]::Replace($text, '\n#\[cfg\(feature = "(\w+)"\)\]\nmod \w+;\n#\[cfg\(feature = "\w+"\)\]\npub use \w+::\*;\n', {
    param($m)
    if ($Modules -contains $m.Groups[1].Value) { $m.Value } else { '' }
})
[IO.File]::WriteAllText($mod, $text)
$manifest = Join-Path $target 'Cargo.toml'
$lines = Get-Content -LiteralPath $manifest
$all = 'core', 'ganesh', 'graphite', 'vulkan', 'resources', 'shaper', 'skottie', 'svg', 'windows', 'apple'
$lines = $lines | Where-Object {
    $m = [regex]::Match($_, '^(\w+) = \[')
    -not ($m.Success -and $all -contains $m.Groups[1].Value -and $Modules -notcontains $m.Groups[1].Value)
}
$commit = git -C $NSkia rev-parse --short HEAD
# Uncommitted changes to the bindings' sources make the copy unreproducible
# from the commit alone: say so.
if (git -C $NSkia status --porcelain -- rust src/NSkia.Generator bindings native/manual) {
    $commit = "$commit (with uncommitted changes)"
}
# Published as rustolonia-nskia-sys, under the version of the Rustolonia crates
# (prepare-release.ps1 bumps it with them).
$version = (Get-Content -LiteralPath (Join-Path $PSScriptRoot 'release-manifest.json') -Raw | ConvertFrom-Json).rustoloniaVersion
$description = "NSkia's raw Rust bindings of Skia (libnskia, linked or loaded at run time), vendored for the Rustolonia core's Skia renderer"
$lines = $lines | ForEach-Object {
    $_ -replace '^name = "nskia-sys"$', 'name = "rustolonia-nskia-sys"' `
        -replace '^version = "[^"]+"$', "version = `"$version`"" `
        -replace '^description = .*$', "description = `"$description`"" `
        -replace '^license = "MIT"$', "license = `"MIT`"`nrepository = `"https://github.com/Devolutions/rustolonia`""
}
$lines = @("# Vendored from NSkia $commit by rust/sync-nskia.ps1. Do not edit.") + $lines
Set-Content -LiteralPath $manifest -Value $lines

$hash = (Select-String -LiteralPath (Join-Path $target 'src' 'generated' 'mod.rs') -Pattern 'BINDING_HASH: &str = "(\w+)"').Matches[0].Groups[1].Value
Write-Host "Vendored rustolonia-nskia-sys ($($Modules -join ', ')) from NSkia $commit, binding hash $hash"

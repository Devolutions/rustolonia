<#
.SYNOPSIS
Vendors NSkia's nskia-sys crate (Rust bindings of libnskia) into
rust/rustolonia-nskia-sys, the bindings the Rust core's Skia renderer uses.

.DESCRIPTION
The bindings come from the avalonia-nskia submodule: AvaloniaUI/Avalonia.NSkia
at the pin in rust/release-manifest.json, with nskia-patches/ applied (the
patches add the Rust generator). NSkia's generator writes
rust/nskia-sys/src/generated (./build.sh GenerateBindings, on Linux with
Docker); this script copies the crate with the modules the core uses (core and
ganesh), so building Rustolonia needs no NSkia checkout. It is published with
the other Rustolonia crates, under their version, as rustolonia-nskia-sys.

build.rs, build_support/, tests/ and nskia-checksums.txt are Rustolonia's: they
link the static libnskia the release ships, and are left as they are.

.PARAMETER NSkia
The NSkia checkout with generated bindings (default: the avalonia-nskia
submodule, which must be at its pin with exactly nskia-patches/ applied).

.PARAMETER Modules
The generator modules to vendor (bindings/modules.jsonc in NSkia).

.PARAMETER Check
Vendor into a temporary directory and fail if the result differs from
rust/rustolonia-nskia-sys (CI).

.EXAMPLE
pwsh ./rust/sync-nskia.ps1

.EXAMPLE
pwsh ./rust/sync-nskia.ps1 -Check
#>
param(
    [string]$NSkia = (Join-Path $PSScriptRoot '..' 'avalonia-nskia'),
    [string[]]$Modules = @('core', 'ganesh'),
    [switch]$Check
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$NSkia = (Resolve-Path -LiteralPath $NSkia).Path
$release = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'release-manifest.json') -Raw | ConvertFrom-Json
$submodule = [IO.Path]::GetFullPath((Join-Path $root 'avalonia-nskia'))
if ([string]::Equals($NSkia.TrimEnd('\', '/'), $submodule, [StringComparison]::OrdinalIgnoreCase)) {
    # The vendored crate must be reproducible from the pin and the patches.
    . (Join-Path $PSScriptRoot 'package-shared.ps1')
    Assert-ConsumerSource -ProducerRoot $NSkia -RustoloniaRoot $root -Source nskia
    $origin = "AvaloniaUI/Avalonia.NSkia $($release.nskia.pin.Substring(0, 10)) with nskia-patches"
}
else {
    $origin = "NSkia $(git -C $NSkia rev-parse --short HEAD)"
    if (git -C $NSkia status --porcelain -- rust src/NSkia.Generator bindings native/manual) {
        $origin = "$origin (with uncommitted changes)"
    }
}

$source = Join-Path $NSkia 'rust' 'nskia-sys'
$generated = Join-Path $source 'src' 'generated'
if (-not (Test-Path -LiteralPath (Join-Path $generated 'mod.rs'))) {
    throw "No generated bindings in ${generated}: run ./build.sh GenerateBindings in $NSkia"
}

$crate = Join-Path $PSScriptRoot 'rustolonia-nskia-sys'
$target = if ($Check) { Join-Path ([IO.Path]::GetTempPath()) "rustolonia-nskia-sys-$([guid]::NewGuid())" } else { $crate }
if ($Check) {
    # Start from the crate's own files so only the vendored part can differ.
    Copy-Item -LiteralPath $crate -Destination $target -Recurse
}
$src = Join-Path $target 'src'
if (Test-Path -LiteralPath $src) { Remove-Item -LiteralPath $src -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $src 'generated') | Out-Null
Copy-Item -LiteralPath (Join-Path $source 'Cargo.toml') -Destination $target
# NSkia's license (MIT) travels with the bindings.
Copy-Item -LiteralPath (Join-Path $NSkia 'LICENSE') -Destination $target
foreach ($file in 'lib.rs', 'mirror.rs', 'dynamic.rs') {
    Copy-Item -LiteralPath (Join-Path $source 'src' $file) -Destination $src
}
foreach ($file in @('mod.rs', 'types.rs', 'enums.rs') + ($Modules | ForEach-Object { "$_.rs" })) {
    Copy-Item -LiteralPath (Join-Path $generated $file) -Destination (Join-Path $src 'generated')
}

# The vendored crate offers only the vendored modules.
$mod = Join-Path $src 'generated' 'mod.rs'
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
# Published as rustolonia-nskia-sys, under the version of the Rustolonia crates
# (prepare-release.ps1 bumps it with them).
$version = $release.rustoloniaVersion
$description = "NSkia's raw Rust bindings of Skia, with the static libnskia of the Rustolonia release, vendored for the Rustolonia core's Skia renderer"
$lines = $lines | ForEach-Object {
    $_ -replace '^name = "nskia-sys"$', 'name = "rustolonia-nskia-sys"' `
        -replace '^version = "[^"]+"$', "version = `"$version`"" `
        -replace '^description = .*$', "description = `"$description`"" `
        -replace '^license = "MIT"$', "license = `"MIT`"`nrepository = `"https://github.com/Devolutions/rustolonia`"" `
        -replace '^build = "build.rs"$', ('build = "build.rs"' + "`n" + 'include = ["/build.rs", "/build_support/**", "/nskia-checksums.txt", "/src/**", "/LICENSE"]')
}
$lines = @("# Vendored from $origin by rust/sync-nskia.ps1. Do not edit; build.rs, build_support/ and tests/ are Rustolonia's.") + $lines + @(
    ''
    '# Rustolonia''s build script (build.rs, build_support/native.rs) downloads'
    '# the static libnskia of the release, verified against nskia-checksums.txt.'
    '[build-dependencies]'
    'dirs = "6"'
    'flate2 = "1"'
    'sha2 = "0.10"'
    'tar = { version = "0.4", default-features = false }'
    'ureq = { version = "3.6", default-features = false, features = ["rustls"] }'
    ''
    '# tests/build_support.rs compiles build_support/native.rs.'
    '[dev-dependencies]'
    'flate2 = "1"'
    'sha2 = "0.10"'
    'tar = { version = "0.4", default-features = false }'
    'ureq = { version = "3.6", default-features = false, features = ["rustls"] }'
)
[IO.File]::WriteAllText($manifest, (($lines -join "`n") + "`n"))

$hash = (Select-String -LiteralPath (Join-Path $src 'generated' 'mod.rs') -Pattern 'BINDING_HASH: &str = "(\w+)"').Matches[0].Groups[1].Value
if ($Check) {
    try {
        # Compared as text without CRs: a Windows checkout has CRLF files.
        $files = @($crate, $target) | ForEach-Object {
            $base = $_
            Get-ChildItem -LiteralPath $base -Recurse -File |
                Where-Object { $_.FullName -notmatch '[\\/]target[\\/]' } |
                ForEach-Object { [IO.Path]::GetRelativePath($base, $_.FullName) }
        } | Sort-Object -Unique
        $differences = @($files | Where-Object {
            $a = Join-Path $crate $_
            $b = Join-Path $target $_
            -not ((Test-Path -LiteralPath $a) -and (Test-Path -LiteralPath $b)) -or
                (([IO.File]::ReadAllText($a) -replace "`r", '') -ne ([IO.File]::ReadAllText($b) -replace "`r", ''))
        })
        if ($differences.Count -gt 0) {
            $differences | ForEach-Object { Write-Host "differs: $_" }
            throw "rust/rustolonia-nskia-sys differs from the bindings of $origin. Run rust/sync-nskia.ps1 and commit the result."
        }
    }
    finally {
        Remove-Item -LiteralPath $target -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host "rust/rustolonia-nskia-sys matches $origin, binding hash $hash"
    return
}
Write-Host "Vendored rustolonia-nskia-sys ($($Modules -join ', ')) from $origin, binding hash $hash"

#!/usr/bin/env pwsh
#Requires -Version 7.0
<#
.SYNOPSIS
Prepares a rustolonia release.

.DESCRIPTION
Two steps, each followed by a commit:

  1. -Version <x.y.z>
     Sets the version of the Rustolonia crates (including the opt-in Rust core
     crates), the exact pins between them, `rustoloniaVersion` in
     rust/release-manifest.json and <Version> in build/SharedVersion.props,
     clears rust/rustolonia-sys/host-checksums.txt and
     rust/rustolonia-nskia-sys/nskia-checksums.txt and refreshes Cargo.lock
     (and the crates' entries in the parity scenes, apps and samples lock files).
     Commit to master, then dispatch .github/workflows/release.yml. With
     phase=all (the default) that one run does everything below; with
     phase=build it only stages host tarballs and SHA256SUMS as artifacts.

  2. -Checksums (-SumsFile <SHA256SUMS> | -FromRelease)
     Writes host-checksums.txt from SHA256SUMS (symbol tarballs are left out):
     the desktop, DRM, iOS and browser host tarballs and the Android host APK;
     and nskia-checksums.txt: the static libnskia of each RID of the Rust
     core's Skia renderer (rustolonia-nskia-<x.y.z>-<rid>.tar.gz).
     For initial publication use -SumsFile from the staged build artifact.
     -FromRelease reads an existing v<x.y.z> release and accepts legacy
     releases without any iOS hosts, browser host or Android host, with a
     warning.
     Commit, then push `v<x.y.z>` on this commit. Dispatch phase=publish
     with build_run_id to create the GitHub release (non-draft by default).
     crates.io publishing and draft releases are opt-in.

     -CommitAndTag also makes that commit (only the checksum files) and the
     annotated tag v<x.y.z>, without pushing. It refuses a dirty tree, an
     existing tag, or a HEAD other than -SourceRevision (the build source).
     phase=all runs it, then pushes master and the tag atomically.
#>
[CmdletBinding(DefaultParameterSetName = 'Version')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Version')]
    [ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$')]
    [string]$Version,
    [Parameter(ParameterSetName = 'Version')]
    [switch]$SkipCargoUpdate,

    [Parameter(Mandatory, ParameterSetName = 'Checksums')]
    [switch]$Checksums,
    [Parameter(ParameterSetName = 'Checksums')]
    [string]$SumsFile,
    [Parameter(ParameterSetName = 'Checksums')]
    [switch]$FromRelease,
    [Parameter(ParameterSetName = 'Checksums')]
    [switch]$CommitAndTag,
    [Parameter(ParameterSetName = 'Checksums')]
    [string]$SourceRevision,

    [string]$RustoloniaRoot = (Split-Path -Parent $PSScriptRoot)
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'package-shared.ps1')

$root = (Resolve-Path -LiteralPath $RustoloniaRoot).Path
$checksumFile = Join-Path $root 'rust' 'rustolonia-sys' 'host-checksums.txt'
$checksumHeader = @'
# SHA-256 of the prebuilt rustolonia hosts (tarballs and the Android APK) for
# this rustolonia-sys version, in `sha256sum` format. build.rs and
# cargo-rustolonia-apk refuse to use a downloaded host whose hash is not
# listed here. rust/prepare-release.ps1 fills this in from the release build
# before the consumer tag or crates are published.
'@ -replace "`r`n", "`n"
$nskiaChecksumFile = Join-Path $root 'rust' 'rustolonia-nskia-sys' 'nskia-checksums.txt'
$nskiaChecksumHeader = @'
# SHA-256 of the static libnskia archives of this version's GitHub release
# (rustolonia-nskia-<version>-<rid>.tar.gz), written by
# `prepare-release.ps1 -Checksums` when the release is pinned. build.rs
# downloads and verifies the archive of the target from this list.

'@ -replace "`r`n", "`n"
# The RIDs with a static libnskia (the nskia static-deps component).
$nskiaRids = @('win-x64', 'win-arm64', 'linux-x64', 'linux-arm64', 'osx-x64', 'osx-arm64')

function Write-Utf8Lf([string]$Path, [string]$Text) {
    [IO.File]::WriteAllText($Path, ($Text -replace "`r`n", "`n"), [Text.UTF8Encoding]::new($false))
}

function Set-Content-Replace([string]$Path, [string]$Pattern, [string]$Replacement) {
    $text = [IO.File]::ReadAllText($Path)
    $regex = [regex]::new($Pattern, [Text.RegularExpressions.RegexOptions]::Multiline)
    if (-not $regex.IsMatch($text)) { throw "Pattern '$Pattern' not found in $Path" }
    [IO.File]::WriteAllText($Path, $regex.Replace($text, $Replacement, 1), [Text.UTF8Encoding]::new($false))
}

if ($PSCmdlet.ParameterSetName -eq 'Version') {
    foreach ($crate in @('rustolonia-sys', 'rustolonia-macros', 'rustolonia', 'rustolonia-bindgen', 'rustolonia-apk', 'rustolonia-nskia-sys', 'rustolonia-core', 'rustolonia-theme', 'rustolonia-theme-fluent', 'rustolonia-theme-simple', 'rustolonia-host', 'rustolonia-parity')) {
        Set-Content-Replace (Join-Path $root 'rust' $crate 'Cargo.toml') '^version\s*=\s*"[^"]+"' "version = `"$Version`""
    }
    # The exact pins between the crates, which are released together.
    $pins = [ordered]@{
        'rustolonia'        = @('rustolonia-macros', 'rustolonia-sys', 'rustolonia-host')
        'rustolonia-core'         = @('rustolonia-nskia-sys')
        'rustolonia-theme'        = @('rustolonia-core')
        'rustolonia-theme-fluent' = @('rustolonia-core', 'rustolonia-theme')
        'rustolonia-theme-simple' = @('rustolonia-core', 'rustolonia-theme')
        'rustolonia-host'   = @('rustolonia-core', 'rustolonia-theme', 'rustolonia-theme-fluent', 'rustolonia-theme-simple', 'rustolonia-sys')
        'rustolonia-parity' = @('rustolonia-host', 'rustolonia-sys')
    }
    foreach ($crate in $pins.Keys) {
        foreach ($dependency in $pins[$crate]) {
            Set-Content-Replace (Join-Path $root 'rust' $crate 'Cargo.toml') "^($dependency\s*=\s*\{\s*version\s*=\s*)`"=[^`"]+`"" "`${1}`"=$Version`""
        }
    }
    Set-Content-Replace (Join-Path $root 'rust' 'release-manifest.json') '("rustoloniaVersion"\s*:\s*)"[^"]+"' "`${1}`"$Version`""
    Set-Content-Replace (Join-Path $root 'build' 'SharedVersion.props') '<Version>[^<]+</Version>' "<Version>$Version</Version>"
    Write-Utf8Lf $checksumFile "$checksumHeader`n"
    Write-Utf8Lf $nskiaChecksumFile $nskiaChecksumHeader

    if (-not $SkipCargoUpdate) {
        & cargo update --workspace --manifest-path (Join-Path $root 'rust' 'Cargo.toml')
        & cargo update --workspace --manifest-path (Join-Path $root 'rust' 'parity-scenes' 'Cargo.toml')
        # The in-repository apps and samples use the crates by path with their own lock
        # files; only the crates' own entries move (CI builds them --locked).
        # Lock files without rustolonia (other workspaces) stay.
        foreach ($lock in @(& git -C $root ls-files 'apps/*Cargo.lock' 'apps/**/Cargo.lock' 'samples/**/Cargo.lock' | Sort-Object -Unique)) {
            $manifest = Join-Path $root (Split-Path -Parent $lock) 'Cargo.toml'
            $usesRustolonia = Select-String -LiteralPath (Join-Path $root $lock) -Pattern '^name = "rustolonia"$' -Quiet
            if ($usesRustolonia -and (Test-Path -LiteralPath $manifest)) {
                # rustolonia-core, the theme crates and rustolonia-host are present when the app has
                # an opt-in `rust-core` feature.
                $packages = @('rustolonia', 'rustolonia-sys', 'rustolonia-macros', 'rustolonia-nskia-sys', 'rustolonia-core', 'rustolonia-theme', 'rustolonia-theme-fluent', 'rustolonia-theme-simple', 'rustolonia-host') |
                    Where-Object { Select-String -LiteralPath (Join-Path $root $lock) -Pattern "^name = `"$_`"$" -Quiet }
                & cargo update @($packages | ForEach-Object { '-p'; $_ }) --manifest-path $manifest
            }
        }
    }
    $null = Get-RustoloniaReleaseVersion -RustoloniaRoot $root
    Write-Host "Version set to $Version. Merge to master, then dispatch release.yml with phase=all (no tag needed)."
    return
}

$version = Get-RustoloniaReleaseVersion -RustoloniaRoot $root
$checksumPath = 'rust/rustolonia-sys/host-checksums.txt'
$nskiaChecksumPath = 'rust/rustolonia-nskia-sys/nskia-checksums.txt'
$checksumPaths = @($checksumPath, $nskiaChecksumPath)
if ($SourceRevision -and -not $CommitAndTag) { throw '-SourceRevision is only used with -CommitAndTag.' }
if ($CommitAndTag) {
    $head = (& git -C $root rev-parse HEAD).Trim()
    if ($SourceRevision) {
        $source = (& git -C $root rev-parse --verify "$SourceRevision^{commit}").Trim()
        if ($head -ne $source) { throw "HEAD $head is not the build source revision $source; rebuild from the current master." }
    }
    if (@(& git -C $root status --porcelain --untracked-files=no).Count -gt 0) { throw 'The working tree has changes; -CommitAndTag commits only the checksum files.' }
    if (@(& git -C $root tag --list "v$version").Count -gt 0) { throw "Tag v$version already exists." }
}
if ($FromRelease) {
    if ($SumsFile) { throw 'Pass either -SumsFile or -FromRelease, not both.' }
    $download = Join-Path ([IO.Path]::GetTempPath()) ('rustolonia-sums-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $download | Out-Null
    try {
        & gh release download "v$version" --repo Devolutions/rustolonia --pattern SHA256SUMS --dir $download
        $sumsLines = @(Get-Content -LiteralPath (Join-Path $download 'SHA256SUMS'))
    }
    finally { Remove-Item -LiteralPath $download -Recurse -Force }
}
elseif (-not $SumsFile) {
    throw 'Pass -SumsFile <SHA256SUMS> or -FromRelease.'
}
else {
    $sumsLines = @(Get-Content -LiteralPath $SumsFile)
}

$androidAsset = Get-AndroidHostAssetName -Version $version
$entries = [ordered]@{}
$nskiaEntries = [ordered]@{}
foreach ($line in $sumsLines) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    $hash, $name = $line.Trim() -split '\s+\*?', 2
    if ($hash -notmatch '^[0-9a-f]{64}$') { throw "Invalid SHA256SUMS line: $line" }
    if ($name -like "rustolonia-nskia-$version-*.tar.gz") {
        $nskiaEntries[$name] = $hash
        continue
    }
    $isTarball = $name -like "rustolonia-host-$version-*.tar.gz" -and $name -notlike '*-symbols.tar.gz'
    if (-not $isTarball -and $name -cne $androidAsset) { continue }
    $entries[$name] = $hash
}
$requiredRids = @($script:SharedHostRids)
$hasIosAssets = @($script:IosHostRids | Where-Object {
    $entries.Contains((Get-HostAssetName -Version $version -Rid $_))
}).Count -gt 0
if ($FromRelease -and -not $hasIosAssets) {
    Write-Warning "Release v$version has no iOS host checksums; treating it as a legacy desktop-only release."
}
else {
    $requiredRids += $script:IosHostRids
}
$browserAsset = Get-HostAssetName -Version $version -Rid $script:BrowserHostRid
if ($FromRelease -and -not $entries.Contains($browserAsset)) {
    Write-Warning "Release v$version has no browser host checksum; treating it as a release without a browser host."
}
else {
    $requiredRids += $script:BrowserHostRid
}
$netWasmAsset = Get-HostAssetName -Version $version -Rid $script:NetWasmHostRid
if ($FromRelease -and -not $entries.Contains($netWasmAsset)) {
    Write-Warning "Release v$version has no NetWasm host checksum; treating it as a release without a NetWasm host."
}
else {
    $requiredRids += $script:NetWasmHostRid
}
$requiredAssets = @($requiredRids | ForEach-Object { Get-HostAssetName -Version $version -Rid $_ })
$drmAssets = @('linux-x64', 'linux-arm64' | ForEach-Object {
    Get-HostAssetName -Version $version -Rid $_ -LinuxBackend Drm
})
if ($FromRelease -and @($drmAssets | Where-Object { $entries.Contains($_) }).Count -eq 0) {
    Write-Warning "Release v$version has no DRM host checksums; treating it as a release without embedded Linux hosts."
}
else {
    $requiredAssets += $drmAssets
}
$staticAssets = @($script:SharedHostRids | ForEach-Object {
    Get-HostAssetName -Version $version -Rid $_ -Linkage Static
}) + @('linux-x64', 'linux-arm64' | ForEach-Object {
    Get-HostAssetName -Version $version -Rid $_ -LinuxBackend Drm -Linkage Static
})
if ($FromRelease -and @($staticAssets | Where-Object { $entries.Contains($_) }).Count -eq 0) {
    Write-Warning "Release v$version has no static host checksums; treating it as a release without static hosts."
}
else {
    $requiredAssets += $staticAssets
}
$muslAssets = @($script:MuslStaticHostRids | ForEach-Object {
    Get-HostAssetName -Version $version -Rid $_ -Linkage Static
})
if ($FromRelease -and @($muslAssets | Where-Object { $entries.Contains($_) }).Count -eq 0) {
    Write-Warning "Release v$version has no fully static Linux musl hosts."
}
else {
    $requiredAssets += $muslAssets
}
if ($FromRelease -and -not $entries.Contains($androidAsset)) {
    Write-Warning "Release v$version has no Android host checksum; treating it as a release without an Android host."
}
else {
    $requiredAssets += $androidAsset
}
foreach ($asset in $requiredAssets) {
    if (-not $entries.Contains($asset)) { throw "SHA256SUMS has no entry for $asset." }
}
$nskiaAssets = @($nskiaRids | ForEach-Object { "rustolonia-nskia-$version-$_.tar.gz" })
if ($FromRelease -and $nskiaEntries.Count -eq 0) {
    Write-Warning "Release v$version has no static libnskia checksums; treating it as a release without the Skia renderer's library."
}
else {
    foreach ($asset in $nskiaAssets) {
        if (-not $nskiaEntries.Contains($asset)) { throw "SHA256SUMS has no entry for $asset." }
    }
}
$lines = @($entries.Keys | Sort-Object -CaseSensitive | ForEach-Object { "$($entries[$_])  $_" })
Write-Utf8Lf $checksumFile ("$checksumHeader`n" + ($lines -join "`n") + "`n")
Write-Host "Wrote $($lines.Count) checksums for v$version to $checksumFile."
$nskiaLines = @($nskiaEntries.Keys | Sort-Object -CaseSensitive | ForEach-Object { "$($nskiaEntries[$_])  $_`n" })
Write-Utf8Lf $nskiaChecksumFile ($nskiaChecksumHeader + ($nskiaLines -join ''))
Write-Host "Wrote $($nskiaLines.Count) libnskia checksums for v$version to $nskiaChecksumFile."
if (-not $CommitAndTag) { return }

$changed = @(& git -C $root status --porcelain --untracked-files=no | ForEach-Object { $_.Substring(3) })
if ($changed.Count -eq 0) { throw "The checksum files already list these hashes; the build source must not carry v$version checksums." }
$unexpected = @($changed | Where-Object { $_ -notin $checksumPaths })
if ($unexpected.Count -gt 0) { throw "Unexpected changes: $($unexpected -join ', ')" }
& git -C $root add -- @changed
& git -C $root commit --quiet -m "Pin rustolonia $version release host checksums"
& git -C $root tag -a "v$version" -m "rustolonia $version"
$parent = (& git -C $root rev-parse 'HEAD^').Trim()
$committed = @(& git -C $root diff --name-only $head HEAD)
if ($parent -ne $head -or $committed.Count -eq 0 -or @($committed | Where-Object { $_ -notin $checksumPaths }).Count -gt 0) { throw 'The checksum commit must change only the checksum files on top of the build source.' }
Write-Host "Committed $((& git -C $root rev-parse HEAD).Trim()) and tagged v$version. Push with: git push --atomic origin HEAD:refs/heads/master v$version"

#!/usr/bin/env pwsh
#Requires -Version 7.0
<#
.SYNOPSIS
Builds the prebuilt Rustolonia NetWasm browser host for a release.

.DESCRIPTION
NetWasm compiles the host, Avalonia, the BCL and the Rust app into one
WebAssembly module in a single step, with no separate link a consumer could
rerun, so this host ships as a build kit: everything a NetWasm compile needs
except the Rust app, compiled to .NET assemblies but not yet to WebAssembly.

    rustolonia-host-<version>-browser-netwasm.tar.gz (+ .sha256)
      Avalonia.Host.NetWasm.csproj  the NetWasm project (rust/browser-netwasm)
      Directory.Build.*             keep the consumer's MSBuild settings out
      NetWasmHost.targets           what it shares with host/NetWasm
      packages.props                the NuGet packages the host restored
      host/                         Avalonia.Host.dll and its PDB
      lib/                          the Avalonia, interop and BrowserCom
                                    assemblies it was compiled against
      avalonia/                     Avalonia.Browser's JavaScript modules
      wwwroot/                      the page (index.html, main.mjs, app.css)
      build-site.py                 compiles an app's staticlib into a site
      host-manifest.json            version, ABI fingerprint, NetWasm SDK, files

This script compiles C# only (about a minute). Consumers need Rust and the
.NET SDK, not Avalonia's source; their NetWasm compile restores the NetWasm
SDK from NuGet. See rust/PLATFORMS.md#prebuilt-netwasm-host.

This is a producer-side command: it needs the patched Avalonia source and
the .NET SDK (rust/build-netwasm.ps1 requirements).
#>
param(
    [string]$OutputRoot,
    [string]$RustoloniaRoot = (Split-Path -Parent $PSScriptRoot),
    # Extra arguments for the dotnet invocations (for example -p:RestoreConfigFile=...).
    [string[]]$DotnetArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'package-shared.ps1')

$root = (Resolve-Path -LiteralPath (Resolve-CallerRelativePath -PathValue $RustoloniaRoot)).Path
$producer = Join-Path $root 'avalonia-src'
Assert-ConsumerSource -ProducerRoot $producer -RustoloniaRoot $root
$version = Get-RustoloniaReleaseVersion -RustoloniaRoot $root
$abi = Get-AbiFingerprint -RustoloniaRoot $root
$release = Get-Content -LiteralPath (Join-Path $root 'rust' 'release-manifest.json') -Raw | ConvertFrom-Json
$revision = (& git -C $root rev-parse HEAD).Trim()
$timestamp = if ($env:SOURCE_DATE_EPOCH) { [long]$env:SOURCE_DATE_EPOCH }
    else { [long](& git -C $root log -1 --format=%ct HEAD) }
$rid = $script:NetWasmHostRid

$hostProject = Join-Path $root 'host' 'NetWasm' 'Avalonia.Host.NetWasm.csproj'
$kitSource = Join-Path $root 'rust' 'browser-netwasm'
$kitProject = Join-Path $kitSource 'Avalonia.Host.NetWasm.csproj'
$sdkPattern = '<Project\s+Sdk="NetWasm\.Sdk/([^"]+)"'
$hostSdk = [regex]::Match((Get-Content -LiteralPath $hostProject -Raw), $sdkPattern)
$kitSdk = [regex]::Match((Get-Content -LiteralPath $kitProject -Raw), $sdkPattern)
if (-not $hostSdk.Success -or -not $kitSdk.Success -or $hostSdk.Groups[1].Value -cne $kitSdk.Groups[1].Value) {
    throw "The kit project must use the host project's NetWasm.Sdk version: $hostProject, $kitProject"
}
$netWasmSdkVersion = $hostSdk.Groups[1].Value

if (-not $OutputRoot) { $OutputRoot = Join-Path $root 'rust' 'artifacts' 'host' }
$OutputRoot = Resolve-CallerRelativePath -PathValue $OutputRoot
New-Item -ItemType Directory -Force -Path $OutputRoot | Out-Null
$assetName = Get-HostAssetName -Version $version -Rid $rid
$assetPath = Join-Path $OutputRoot $assetName
if ((Test-Path -LiteralPath $assetPath) -or (Test-Path -LiteralPath "$assetPath.sha256")) {
    throw "Refusing to overwrite an existing host archive or checksum: $assetPath"
}
$staging = Join-Path $OutputRoot (".netwasm-staging-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $staging | Out-Null

function Copy-RequiredFile([string]$Source, [string]$Destination) {
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { throw "Required host input is missing: $Source" }
    Copy-Item -LiteralPath $Source -Destination $Destination
}

try {
    $bundle = Join-Path $staging 'host'
    foreach ($directory in @('avalonia', 'wwwroot', 'licenses')) {
        New-Item -ItemType Directory -Path (Join-Path $bundle $directory) -Force | Out-Null
    }

    # 1. Avalonia.Browser's JavaScript modules, as rust/build-netwasm.ps1
    #    builds them: restore the input layout generator BunRunBuild builds,
    #    and skip the next .NET's browser target framework.
    $producerArgs = @('-p:AvsSkipBuildingNextTargetFrameworks=True') + $DotnetArgs
    $avaloniaBrowser = Join-Path $producer 'src' 'Browser' 'Avalonia.Browser' 'Avalonia.Browser.csproj'
    $browserBuildTasks = Join-Path $producer 'src' 'tools' 'Avalonia.Browser.BuildTasks' 'Avalonia.Browser.BuildTasks.csproj'
    & dotnet restore $browserBuildTasks -nologo -v:minimal @producerArgs
    & dotnet msbuild $avaloniaBrowser -t:BunRunBuild -nologo -v:minimal @producerArgs

    # 2. The host and the assemblies it links, compiled to IL only:
    #    _NetWasmBuildsModule=false turns off NetWasm's compile and site.
    & dotnet msbuild $hostProject -restore -t:RustoloniaNetWasmKitAssemblies -nologo -v:minimal `
        -p:Configuration=Release -p:RustoloniaBrowserAppOptional=true -p:_NetWasmBuildsModule=false `
        "-p:RustoloniaNetWasmKitDirectory=$bundle" @producerArgs
    if (-not (Test-Path -LiteralPath (Join-Path $bundle 'host' 'Avalonia.Host.dll') -PathType Leaf)) {
        throw 'The host build did not produce host/Avalonia.Host.dll.'
    }
    $libraries = @(Get-ChildItem -LiteralPath (Join-Path $bundle 'lib') -Filter '*.dll' -File)
    if (-not ($libraries.Name -contains 'Avalonia.Base.dll') -or -not ($libraries.Name -contains 'Avalonia.Rust.BrowserCom.dll')) {
        throw 'The host build did not copy the Avalonia and BrowserCom assemblies to lib/.'
    }

    # 3. The NuGet packages the host restored that bring assemblies or native
    #    archives (SkiaSharp, HarfBuzzSharp, their WebAssembly archives, ...).
    #    NetWasm's own packages come with its SDK.
    $assetsPath = Join-Path $root 'host' 'NetWasm' 'obj' 'project.assets.json'
    $assets = Get-Content -LiteralPath $assetsPath -Raw | ConvertFrom-Json -AsHashtable
    $targets = @($assets['targets'].Keys)
    if ($targets.Count -ne 1) { throw "Expected one target in $assetsPath; found: $($targets -join ', ')" }
    $packageLines = @()
    foreach ($entry in @($assets['targets'][$targets[0]].GetEnumerator() | Sort-Object Key -CaseSensitive)) {
        if ($entry.Value['type'] -cne 'package') { continue }
        $name, $packageVersion = $entry.Key -split '/', 2
        if ($name -like 'NetWasm.*') { continue }
        $runtime = @(if ($entry.Value.ContainsKey('runtime')) { $entry.Value['runtime'].Keys })
        $hasAssembly = @($runtime | Where-Object { $_ -like '*.dll' }).Count -gt 0
        $hasArchive = @($assets['libraries'][$entry.Key]['files'] | Where-Object { $_ -like 'buildTransitive/*.a' }).Count -gt 0
        if (-not $hasAssembly -and -not $hasArchive) { continue }
        if ($name -notmatch '^[A-Za-z0-9_.-]+$' -or $packageVersion -notmatch '^[0-9A-Za-z.+-]+$') {
            throw "Unexpected package identity in ${assetsPath}: $($entry.Key)"
        }
        $packageLines += "    <PackageReference Include=`"$name`" Version=`"[$packageVersion]`" />"
    }
    if (-not ($packageLines -match '"SkiaSharp\.NativeAssets\.WebAssembly"')) {
        throw "The host's restore graph has no SkiaSharp.NativeAssets.WebAssembly: $assetsPath"
    }
    $packagesProps = @(
        '<Project>'
        '  <!-- The packages host/NetWasm restored, written by rust/package-netwasm-host.ps1. -->'
        '  <ItemGroup>'
        $packageLines
        '  </ItemGroup>'
        '</Project>'
    ) -join "`n"
    [IO.File]::WriteAllText((Join-Path $bundle 'packages.props'), "$packagesProps`n", [Text.UTF8Encoding]::new($false))

    # 4. The project, the page, Avalonia's JavaScript and the build script.
    Copy-RequiredFile $kitProject (Join-Path $bundle 'Avalonia.Host.NetWasm.csproj')
    foreach ($name in @('Directory.Build.props', 'Directory.Build.targets')) {
        Copy-RequiredFile (Join-Path $kitSource $name) (Join-Path $bundle $name)
    }
    Copy-RequiredFile (Join-Path $root 'host' 'NetWasm' 'NetWasmHost.targets') (Join-Path $bundle 'NetWasmHost.targets')
    Copy-RequiredFile (Join-Path $kitSource 'build-site.py') (Join-Path $bundle 'build-site.py')
    foreach ($file in @(Get-ChildItem -LiteralPath (Join-Path $root 'host' 'NetWasm' 'wwwroot') -File)) {
        Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $bundle 'wwwroot' $file.Name)
    }
    $avaloniaJs = Join-Path $producer 'src' 'Browser' 'Avalonia.Browser' 'wwwroot'
    foreach ($name in @('avalonia.js', 'avalonia.js.map', 'storage.js', 'storage.js.map', 'avalonia-sw.js', 'avalonia-sw.js.map')) {
        Copy-RequiredFile (Join-Path $avaloniaJs $name) (Join-Path $bundle 'avalonia' $name)
    }

    # 5. Licenses of what the kit ships: Rustolonia, Avalonia, and the
    #    SkiaSharp and HarfBuzzSharp assemblies the host references (their
    #    packages are restored by the consumer, as NetWasm itself is).
    Copy-BundleNotices -ProducerRoot $producer -RustoloniaRoot $root -DestinationDirectory $bundle
    foreach ($packageName in @('SkiaSharp', 'HarfBuzzSharp')) {
        $package = @($assets['libraries'].Keys | Where-Object { $_ -like "$packageName/*" })
        if ($package.Count -ne 1) { throw "Cannot find the restored $packageName package." }
        $packagePath = $null
        foreach ($folder in $assets['packageFolders'].Keys) {
            $candidate = Join-Path $folder $assets['libraries'][$package[0]]['path']
            if (Test-Path -LiteralPath $candidate -PathType Container) { $packagePath = $candidate; break }
        }
        if (-not $packagePath) { throw "Cannot locate the restored $packageName package on disk." }
        Copy-RequiredFile (Join-Path $packagePath 'LICENSE.txt') (Join-Path $bundle 'licenses' "$packageName-LICENSE.txt")
        $notice = Join-Path $packagePath 'THIRD-PARTY-NOTICES.txt'
        if (Test-Path -LiteralPath $notice -PathType Leaf) {
            Copy-Item -LiteralPath $notice -Destination (Join-Path $bundle 'licenses' "$packageName-THIRD-PARTY-NOTICES.txt")
        }
    }
    & (Join-Path $root 'rust' 'generate-sbom.ps1') -Rid $rid -Bundle $bundle `
        -ProjectAssetsJsonPath $assetsPath -ProducerPin $release.producerPin

    # 6. The manifest and the archive.
    $files = @(Get-ChildItem -LiteralPath $bundle -File -Force -Recurse |
        ForEach-Object {
            $name = [IO.Path]::GetRelativePath($bundle, $_.FullName).Replace('\', '/')
            [ordered]@{ name = $name; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
        } | Sort-Object { $_.name } -CaseSensitive)
    $manifest = [ordered]@{
        schemaVersion = 1
        kind = 'rustolonia-netwasm-host'
        version = $version
        rid = $rid
        abiFingerprint = $abi
        rustTarget = 'wasm32-unknown-emscripten'
        netWasmSdkVersion = $netWasmSdkVersion
        sourceRevision = $revision
        producerPin = [string]$release.producerPin
        project = 'Avalonia.Host.NetWasm.csproj'
        files = $files
    }
    $json = ($manifest | ConvertTo-Json -Depth 6) -replace "`r`n", "`n"
    [IO.File]::WriteAllText((Join-Path $bundle 'host-manifest.json'), "$json`n", [Text.UTF8Encoding]::new($false))

    $paths = @(Get-ChildItem -LiteralPath $bundle -File -Force -Recurse |
        ForEach-Object { [IO.Path]::GetRelativePath($bundle, $_.FullName) })
    $stagedAsset = Join-Path $staging $assetName
    New-DeterministicTarGz -SourceDirectory $bundle -RelativePaths $paths -Destination $stagedAsset `
        -Timestamp $timestamp -ExecutablePaths @('build-site.py')
    $hash = Write-AssetChecksum -Asset $stagedAsset
    [IO.File]::Move($stagedAsset, $assetPath)
    [IO.File]::Move("$stagedAsset.sha256", "$assetPath.sha256")
    Write-Host "==> $assetName ($hash)"
}
finally {
    Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue
}

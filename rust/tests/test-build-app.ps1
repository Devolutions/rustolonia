#!/usr/bin/env pwsh
#Requires -Version 7.0
[CmdletBinding()]
param(
    [switch]$RunNativeSmoke,
    [switch]$RunStaticNativeSmoke
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) { throw $Message }
}

function Assert-Throws {
    param([scriptblock]$Action, [string]$MessagePattern)
    $failure = $null
    try { & $Action | Out-Null }
    catch { $failure = $_ }
    Assert-True ($null -ne $failure) "Expected an error matching '$MessagePattern'."
    Assert-True ($failure.Exception.Message -match $MessagePattern) "Unexpected error: $($failure.Exception.Message)"
}

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $root 'rust' 'package-shared.ps1')

function Test-NativeConsumer {
    param([string]$Scratch, [switch]$Static)

    if ($IsLinux -and [string]::IsNullOrWhiteSpace($env:DISPLAY)) {
        throw 'Native Linux smoke execution requires a display. Run this script with xvfb-run -a pwsh -NoProfile -File ... -RunNativeSmoke.'
    }

    $architecture = Get-CurrentRuntimeArchitecture
    $platform = if ($IsWindows) { 'win' } elseif ($IsLinux) { 'linux' } elseif ($IsMacOS) { 'osx' } else { throw 'Unsupported native smoke platform.' }
    $rid = "$platform-$architecture"
    $target = Get-RidTargetInfo -Rid $rid
    $producer = Join-Path $root 'avalonia-src'
    $consumer = Join-Path $Scratch $(if ($Static) { 'native static consumer' } else { 'native consumer' })
    & (Join-Path $root 'rust' 'new-app.ps1') -Name smoke_app -Destination $consumer -ProducerRoot $producer -RustoloniaRoot $root
    if ($Static) {
        $cargoManifest = Join-Path $consumer 'Cargo.toml'
        $cargoText = Get-Content -LiteralPath $cargoManifest -Raw
        $renamedCargoText = $cargoText.Replace('rustolonia = { path =', 'ui = { package = "rustolonia", path =')
        Assert-True ($renamedCargoText -cne $cargoText) 'Cannot rename the static consumer dependency.'
        Set-Content -LiteralPath $cargoManifest -Value $renamedCargoText -NoNewline
        $mainPath = Join-Path $consumer 'src/main.rs'
        $mainText = Get-Content -LiteralPath $mainPath -Raw
        $renamedMainText = $mainText.Replace('use rustolonia::{', "extern crate ui as rustolonia;`n`nuse rustolonia::{")
        Assert-True ($renamedMainText -cne $mainText) 'Cannot alias the static consumer crate.'
        Set-Content -LiteralPath $mainPath -Value $renamedMainText -NoNewline
    }
    $manifestPath = Join-Path $consumer 'avalonia-app.json'
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json -AsHashtable
    $manifest.rid = $rid
    $manifest.configuration = 'Release'
    $manifest.outputDirectory = "artifacts/$rid"
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding utf8

    $previousSigner = $env:AVALONIA_RUST_SIGN_COMMAND
    try {
        Remove-Item Env:AVALONIA_RUST_SIGN_COMMAND -ErrorAction SilentlyContinue
        $linkage = if ($Static) { 'Static' } else { 'Shared' }
        & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $producer -Manifest $manifestPath -UpdateLockFile -Linkage $linkage
    }
    finally {
        if ($null -ne $previousSigner) { $env:AVALONIA_RUST_SIGN_COMMAND = $previousSigner }
        else { Remove-Item Env:AVALONIA_RUST_SIGN_COMMAND -ErrorAction SilentlyContinue }
    }

    $bundle = Join-Path $consumer 'artifacts' $(if ($Static) { "$rid-static" } else { $rid })
    $executable = Join-Path $bundle "smoke_app$($target.ExeExtension)"
    Assert-True (Test-Path -LiteralPath $executable -PathType Leaf) "Packaged executable is missing: $executable"
    if ($Static) {
        $sharedFiles = @(Get-ChildItem -LiteralPath $bundle -File | Where-Object {
            $_.Extension -in @('.dll', '.so', '.dylib') -or $_.Name -like '*.so.*'
        })
        Assert-True ($sharedFiles.Count -eq 0) 'Static consumer bundles must not contain project shared libraries.'
        Assert-True (Test-Path -LiteralPath (Join-Path $bundle 'STATIC-NATIVE-NOTICES.txt') -PathType Leaf) 'Static consumer notices are missing.'
    } else {
        Assert-True (Test-Path -LiteralPath (Join-Path $bundle $target.HostFileName) -PathType Leaf) 'Packaged host is missing.'
    }
    $inventory = Get-Content -LiteralPath (Join-Path $bundle 'sbom.cdx.json') -Raw | ConvertFrom-Json
    Assert-True (@($inventory.components | Where-Object { $_.type -eq 'library' -and $_.purl -like 'pkg:nuget/*' }).Count -gt 0) 'Packaged inventory must contain the published host dependencies.'
    foreach ($line in Get-Content -LiteralPath (Join-Path $bundle 'checksums.sha256')) {
        $expected, $file = $line -split '\s+\*', 2
        $actual = (Get-FileHash -LiteralPath (Join-Path $bundle $file) -Algorithm SHA256).Hash.ToLowerInvariant()
        Assert-True ($actual -eq $expected) "Checksum mismatch for $file"
    }

    $previousHost = $env:RUSTOLONIA_HOST_LIB
    $traceVariable = if ($Static -and $IsMacOS) { 'DYLD_PRINT_LIBRARIES' }
        elseif ($Static -and $IsLinux) { 'LD_DEBUG' }
        else { $null }
    $previousTrace = if ($traceVariable) { [Environment]::GetEnvironmentVariable($traceVariable) } else { $null }
    $tracePath = Join-Path $Scratch 'native-static-consumer.stderr.log'
    $process = $null
    try {
        Remove-Item Env:RUSTOLONIA_HOST_LIB -ErrorAction SilentlyContinue
        $processArguments = @{ FilePath = $executable; WorkingDirectory = $bundle; PassThru = $true }
        if ($traceVariable) {
            [Environment]::SetEnvironmentVariable($traceVariable, $(if ($IsMacOS) { '1' } else { 'libs' }))
            $processArguments.RedirectStandardError = $tracePath
        }
        try { $process = Start-Process @processArguments }
        finally {
            if ($traceVariable) {
                if ($null -eq $previousTrace) { Remove-Item -LiteralPath "env:$traceVariable" -ErrorAction SilentlyContinue }
                else { [Environment]::SetEnvironmentVariable($traceVariable, $previousTrace) }
            }
        }
        if ($process.WaitForExit(5000)) {
            if ($traceVariable -and (Test-Path -LiteralPath $tracePath -PathType Leaf)) {
                Get-Content -LiteralPath $tracePath | Write-Host
            }
            throw "Packaged consumer exited during startup with code $($process.ExitCode)."
        }
        if ($Static) {
            $forbidden = '(?i)(AvaloniaNative|SkiaSharp|HarfBuzzSharp|av_libGLESv2)(\.dll|\.dylib|\.so(\.\d+)*)'
            $loaded = @(
                if ($IsWindows) {
                    $process.Modules | Where-Object { $_.ModuleName -match $forbidden } | ForEach-Object ModuleName
                } elseif ($traceVariable) {
                    Select-String -LiteralPath $tracePath -Pattern $forbidden
                }
            )
            Assert-True ($loaded.Count -eq 0) "Static consumer loaded a project library dynamically: $($loaded -join ', ')"
        }
    }
    finally {
        if ($null -ne $previousHost) { $env:RUSTOLONIA_HOST_LIB = $previousHost }
        else { Remove-Item Env:RUSTOLONIA_HOST_LIB -ErrorAction SilentlyContinue }
        if ($null -ne $process) {
            try {
                if (-not $process.HasExited) {
                    Stop-Process -Id $process.Id
                    Assert-True ($process.WaitForExit(10000)) 'Packaged consumer did not stop.'
                }
            }
            finally { $process.Dispose() }
        }
    }
    Write-Host "Native $linkage consumer smoke passed for $rid."
}

$scratch = Join-Path $root 'rust' 'target' ('test-build-app-' + [guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Path $scratch | Out-Null
    $productionScripts = @(Get-ChildItem -LiteralPath (Join-Path $root 'rust'), (Join-Path $root 'avalonia-patches'), (Join-Path $root 'nskia-patches') -Filter '*.ps1' -File) +
        @(Get-ChildItem -LiteralPath (Join-Path $root 'rust' 'static-deps' 'nskia') -Filter '*.ps1' -File)
    foreach ($scriptFile in $productionScripts) {
        $tokens = $null
        $parseErrors = $null
        [System.Management.Automation.Language.Parser]::ParseFile($scriptFile.FullName, [ref]$tokens, [ref]$parseErrors) | Out-Null
        $messages = @($parseErrors | ForEach-Object { $_.Message }) -join '; '
        Assert-True ($parseErrors.Count -eq 0) "Invalid script $($scriptFile.FullName): $messages"
    }

    & {
        $projectRoot = Join-Path $scratch 'producer-pinning'
        $producerRoot = Join-Path $projectRoot 'avalonia-src'
        New-Item -ItemType Directory -Path $producerRoot -Force | Out-Null
        $state = @{ IndexRevision = 'new-revision'; ActualRevision = 'new-revision'; Updates = 0; FailUpdate = $false }
        function git {
            $global:LASTEXITCODE = 0
            if ($args -contains 'rev-parse' -and $args -contains ':avalonia-src') {
                return $state.IndexRevision
            }
            if ($args -contains 'rev-parse' -and $args -contains 'HEAD') {
                return $state.ActualRevision
            }
            if ($args -contains 'submodule') {
                $state.Updates++
                if ($state.FailUpdate) {
                    $global:LASTEXITCODE = 1
                }
                else {
                    $state.ActualRevision = $state.IndexRevision
                }
                return
            }
            throw "Unexpected git invocation: $args"
        }

        Initialize-LocalProducerSubmodule -RustoloniaRoot $projectRoot -ProducerRoot $producerRoot
        Assert-True ($state.Updates -eq 0) 'A producer at the staged gitlink must not be reset to HEAD.'

        $state.ActualRevision = 'old-revision'
        Initialize-LocalProducerSubmodule -RustoloniaRoot $projectRoot -ProducerRoot $producerRoot
        Assert-True ($state.Updates -eq 1 -and $state.ActualRevision -eq $state.IndexRevision) 'A stale producer must be initialized at the staged gitlink.'

        $state.ActualRevision = 'old-revision'
        $state.FailUpdate = $true
        Assert-Throws { Initialize-LocalProducerSubmodule -RustoloniaRoot $projectRoot -ProducerRoot $producerRoot } 'Cannot initialize avalonia-src'

        $state.IndexRevision = ''
        Assert-Throws { Initialize-LocalProducerSubmodule -RustoloniaRoot $projectRoot -ProducerRoot $producerRoot } 'Cannot determine the pinned avalonia-src revision'
    }

    & {
        # The NSkia checkout is initialized from its own gitlink, and only there.
        $projectRoot = Join-Path $scratch 'nskia-pinning'
        $nskiaRoot = Join-Path $projectRoot 'avalonia-nskia'
        New-Item -ItemType Directory -Path $nskiaRoot -Force | Out-Null
        $state = @{ ActualRevision = 'old-revision'; Updated = @() }
        function git {
            $global:LASTEXITCODE = 0
            if ($args -contains 'rev-parse' -and $args -contains ':avalonia-nskia') { return 'nskia-revision' }
            if ($args -contains 'rev-parse' -and $args -contains ':avalonia-src') { throw 'The NSkia pin must come from the avalonia-nskia gitlink.' }
            if ($args -contains 'rev-parse' -and $args -contains 'HEAD') { return $state.ActualRevision }
            if ($args -contains 'submodule') {
                $state.Updated += $args[-1]
                $state.ActualRevision = 'nskia-revision'
                return
            }
            throw "Unexpected git invocation: $args"
        }
        Initialize-LocalProducerSubmodule -RustoloniaRoot $projectRoot -ProducerRoot $nskiaRoot -Submodule avalonia-nskia
        Assert-True (($state.Updated -join ',') -eq 'avalonia-nskia') 'A stale avalonia-nskia must be initialized at its own gitlink.'
        $state.ActualRevision = 'old-revision'
        Initialize-LocalProducerSubmodule -RustoloniaRoot $projectRoot -ProducerRoot (Join-Path $scratch 'elsewhere') -Submodule avalonia-nskia
        Assert-True ($state.Updated.Count -eq 1) 'An NSkia checkout outside the submodule must be left alone.'
    }

    if ($IsLinux) {
        $wrongStaticRid = if ((Get-CurrentRuntimeArchitecture) -eq 'arm64') { 'linux-x64' } else { 'linux-arm64' }
        & {
            $PSNativeCommandUseErrorActionPreference = $false
            $output = & sh (Join-Path $root 'rust' 'stage-linux-static-libs.sh') $scratch $wrongStaticRid 2>&1
            Assert-True ($LASTEXITCODE -ne 0 -and ($output -join "`n") -match 'matching architecture') 'Static Linux staging must reject a different build architecture.'
        }
        Assert-True (-not (Test-Path -LiteralPath (Join-Path $scratch 'STATIC-LINUX-NOTICES.txt'))) 'Rejected cross-architecture staging must not write metadata.'
    }

    & {
        $elfFixture = 'static'
        function Get-Command {
            [CmdletBinding()]
            param([string]$Name)
            if ($Name -eq 'readelf' -and $elfFixture -ne 'missing') { [pscustomobject]@{ Name = 'readelf' } }
        }
        function readelf {
            $global:LASTEXITCODE = 0
            Assert-True ($args[1] -eq 'fixture') 'The executable path must be passed to readelf.'
            if ($args[0] -eq '-l') {
                if ($elfFixture -eq 'header-error') { $global:LASTEXITCODE = 1; return 'invalid ELF' }
                if ($elfFixture -eq 'interpreter') { return '  INTERP   0x0000' }
                return '  LOAD   0x0000'
            }
            if ($elfFixture -eq 'dynamic-error') { $global:LASTEXITCODE = 1; return 'invalid dynamic section' }
            if ($elfFixture -eq 'needed') { return '  (NEEDED) Shared library: [libc.so]' }
            return 'There is no dynamic section in this file.'
        }
        Assert-StaticMuslExecutable -Path fixture
        $elfFixture = 'interpreter'
        Assert-Throws { Assert-StaticMuslExecutable -Path fixture } 'dynamic ELF interpreter.*relocation-model=static'
        $elfFixture = 'needed'
        Assert-Throws { Assert-StaticMuslExecutable -Path fixture } 'dynamic ELF dependencies'
        $elfFixture = 'header-error'
        Assert-Throws { Assert-StaticMuslExecutable -Path fixture } 'readelf failed to inspect program headers'
        $elfFixture = 'dynamic-error'
        Assert-Throws { Assert-StaticMuslExecutable -Path fixture } 'readelf failed to inspect dynamic dependencies'
        $elfFixture = 'missing'
        Assert-Throws { Assert-StaticMuslExecutable -Path fixture } 'requires readelf'
        $global:LASTEXITCODE = 0
    }

    $publishProperties = @('-p:AvaloniaProducerRoot=producer path', '-p:RustoloniaRoot=rustolonia path')
    $publishCommand = New-DotnetPublishCommand -Project 'host project.csproj' -Configuration Release -Rid win-x64 -ArtifactsPath 'artifacts path' -AdditionalProperties $publishProperties
    Assert-True ($publishCommand[0] -eq 'dotnet' -and $publishCommand[2] -eq 'host project.csproj') 'Publish argv must preserve command and spaced paths.'
    Assert-True ($publishCommand[-1] -eq $publishProperties[-1]) 'Publish argv must include the final override.'
    & {
        $assetsDirectory = Join-Path $scratch 'custom artifacts' 'obj' 'Avalonia.Host'
        New-Item -ItemType Directory -Force -Path $assetsDirectory | Out-Null
        $assetsFile = Join-Path $assetsDirectory 'project.assets.json'
        Set-Content -LiteralPath $assetsFile -Value '{"libraries":{}}'
        function dotnet {
            Assert-True ($args[0] -eq 'msbuild' -and $args -contains '-getProperty:ProjectAssetsFile') 'Restore metadata must be queried from MSBuild.'
            Assert-True ($args -contains '-p:Configuration=Release' -and $args -contains '-p:RuntimeIdentifier=win-x64') 'Metadata evaluation must match publish configuration and RID.'
            Assert-True ($args -contains '-p:AvaloniaProducerRoot=producer path' -and $args -contains '-p:RustoloniaRoot=rustolonia path') 'Metadata evaluation must preserve publish overrides.'
            Assert-True (($args -contains "-p:ArtifactsPath=$(Resolve-CallerRelativePath -PathValue 'artifacts path')") -eq $expectArtifacts) 'Metadata evaluation must preserve the optional artifacts path.'
            $global:LASTEXITCODE = 0
            $assetsFile
        }
        $expectArtifacts = $true
        $resolvedAssets = Get-PublishedProjectAssetsFile -Project 'host project.csproj' -Configuration Release -Rid win-x64 -ArtifactsPath 'artifacts path' -AdditionalProperties $publishProperties
        Assert-True ($resolvedAssets -eq $assetsFile) 'Metadata must come from the evaluated path, not host/obj.'
        $expectArtifacts = $false
        $resolvedAssets = Get-PublishedProjectAssetsFile -Project 'host project.csproj' -Configuration Release -Rid win-x64 -AdditionalProperties $publishProperties
        Assert-True ($resolvedAssets -eq $assetsFile) 'Consumer publication must also query its restore metadata.'
        $assetsFile = Join-Path $scratch 'missing.assets.json'
        Assert-Throws { Get-PublishedProjectAssetsFile -Project 'host project.csproj' -Configuration Release -Rid win-x64 -AdditionalProperties $publishProperties } 'metadata does not exist'
        $assetsFile = ''
        Assert-Throws { Get-PublishedProjectAssetsFile -Project 'host project.csproj' -Configuration Release -Rid win-x64 -AdditionalProperties $publishProperties } 'ProjectAssetsFile was empty'
    }
    $cargoCommand = New-CargoBuildCommand -ManifestPath 'app path/Cargo.toml' -PackageName example_app -TargetTriple x86_64-pc-windows-msvc -Example hello_world
    Assert-True ($cargoCommand.Count -eq 11 -and $cargoCommand[0] -eq 'cargo' -and $cargoCommand[3] -eq 'app path/Cargo.toml') 'Cargo argv must be flat and preserve spaced paths.'
    $featureMetadata = @{
        workspace_members = @('app-id')
        packages = @(@{
            id = 'app-id'; name = 'example_app'
            dependencies = @(@{ name = 'rustolonia'; kind = $null; rename = 'ui' })
        })
    }
    Assert-True ((@(Get-StaticHostCargoFeatures -Metadata $featureMetadata -PackageName example_app) -join ',') -eq 'ui/static-host') 'Static consumer features must use the Cargo dependency alias.'
    $featureMetadata.packages[0].dependencies[0].rename = $null
    Assert-True ((@(Get-StaticHostCargoFeatures -Metadata $featureMetadata -PackageName example_app) -join ',') -eq 'rustolonia/static-host') 'Static consumer features must use the unaliased dependency name.'
    $featureMetadata.packages[0].dependencies[0].kind = 'dev'
    Assert-Throws { Get-StaticHostCargoFeatures -Metadata $featureMetadata -PackageName example_app } 'depend directly on rustolonia'

    $hostProperties = New-HostPublishProperties -ProducerRoot producer -RustoloniaRoot rustolonia -Rid win-x64 -HostPlatform Win32
    foreach ($rid in @('linux-x64', 'linux-arm64')) {
        $drmTarget = Get-RidTargetInfo -Rid $rid -LinuxBackend Drm
        Assert-True ($drmTarget.Platform -eq 'LinuxDrm') 'Direct-display Linux must select the DRM host.'
        Assert-True ($drmTarget.Triple -eq (Get-RidTargetInfo -Rid $rid).Triple) 'DRM must retain the Linux Rust target.'
        Assert-True ((Get-RidTargetInfo -Rid $rid).Platform -eq 'X11') 'DRM selection must not mutate the default X11 target.'
        $drmProperties = New-HostPublishProperties -ProducerRoot producer -RustoloniaRoot rustolonia -Rid $rid -HostPlatform $drmTarget.Platform -ObjCopyName objcopy
        Assert-True ($drmProperties -contains '-p:AvaloniaRustHostPlatform=LinuxDrm') 'Publication must preserve the DRM selection.'
    }
    Assert-Throws { Get-RidTargetInfo -Rid osx-arm64 -LinuxBackend Drm } 'requires a Linux RID'
    Assert-True ($hostProperties -contains '-p:AvaloniaProducerRoot=producer') 'Host publish must use the declared producer.'
    Assert-True ($hostProperties -contains '-p:AvaloniaRustDeveloperTools=false') 'Normal publication must explicitly disable developer tools.'
    $diagnosticProperties = New-HostPublishProperties -ProducerRoot producer -RustoloniaRoot rustolonia -Rid win-x64 -HostPlatform Win32 -DeveloperTools
    Assert-True ($diagnosticProperties -contains '-p:AvaloniaRustDeveloperTools=true') 'Opt-in publication must enable developer tools even in Release.'
    Assert-True (@($hostProperties | Where-Object { $_ -like '-p:ObjCopyName=*' }).Count -eq 0) 'Windows publish must not set objcopy.'
    $linuxProperties = New-HostPublishProperties -ProducerRoot producer -RustoloniaRoot rustolonia -Rid linux-arm64 -HostPlatform X11 -CurrentArchitecture x64 -ObjCopyName aarch64-linux-gnu-objcopy
    Assert-True ($linuxProperties -contains '-p:ObjCopyName=aarch64-linux-gnu-objcopy') 'Linux publish must pass its cross objcopy.'
    & {
        $availableTools = @('aarch64-linux-gnu-objcopy', 'x86_64-linux-gnu-objcopy')
        function Get-Command {
            [CmdletBinding()]
            param([string]$Name)
            if ($Name -in $availableTools) { [pscustomobject]@{ Name = $Name } }
        }
        Assert-True ((Resolve-LinuxCrossObjCopyName -Rid linux-arm64 -CurrentArchitecture x64) -eq $availableTools[0]) 'ARM64 cross tool selection is incorrect.'
        Assert-True ((Resolve-LinuxCrossObjCopyName -Rid linux-x64 -CurrentArchitecture arm64) -eq $availableTools[1]) 'x64 cross tool selection is incorrect.'
        Assert-True ($null -eq (Resolve-LinuxCrossObjCopyName -Rid linux-x64 -CurrentArchitecture x64)) 'Native Linux builds must not need a cross tool.'
        $availableTools = @()
        Assert-Throws { Resolve-LinuxCrossObjCopyName -Rid linux-x64 -CurrentArchitecture arm64 } 'binutils-x86-64-linux-gnu'
    }

    $fakeProducer = Join-Path $scratch 'fake producer'
    $headerDirectory = Join-Path $fakeProducer 'native' 'Avalonia.Native'
    New-Item -ItemType Directory -Force -Path $headerDirectory | Out-Null
    Set-Content -LiteralPath (Join-Path $headerDirectory 'Avalonia.Native.macOS.proj') -Value '<Project />'
    $headerCommand = New-ProducerHeaderGenerationCommand -ProducerRoot $fakeProducer
    Assert-True ($headerCommand[1] -eq 'build' -and $headerCommand[3] -eq '-t:GenerateMicroComItems' -and $headerCommand[4] -eq '-p:BuildAvaloniaNativeXcodeProject=false') 'Native preparation must generate COM headers without building Xcode.'
    $xcodeProject = Join-Path $fakeProducer 'native' 'Avalonia.Native' 'src' 'OSX' 'Avalonia.Native.OSX.xcodeproj'
    New-Item -ItemType Directory -Force -Path $xcodeProject | Out-Null
    foreach ($configuration in @('Debug', 'Release')) {
        $xcodeCommand = New-XcodeBuildCommand -ProducerRoot $fakeProducer -Rid osx-arm64 -Configuration $configuration
        Assert-True ($xcodeCommand[4] -eq $configuration -and $xcodeCommand -contains 'ARCHS=arm64') 'Xcode must use the requested configuration and architecture.'
        Assert-True ($xcodeCommand -contains "CONFIGURATION_BUILD_DIR=$(Join-Path $fakeProducer 'Build' 'Products' 'Release')") 'Xcode output must match the pinned producer layout.'
    }

    Push-Location $scratch
    try {
        Assert-True ((Resolve-CallerRelativePath -PathValue 'relative-output') -eq (Join-Path $scratch 'relative-output')) 'Output paths must follow the caller location.'
        Assert-True ((Resolve-CallerRelativePath -PathValue (Join-Path 'nested' 'output')) -eq (Join-Path $scratch 'nested' 'output')) 'Nested output paths must follow the caller location.'
    }
    finally { Pop-Location }

    $firstStaging = New-IsolatedPackageStagingRoot -OutputRoot $scratch -Rid win-x64
    $secondStaging = New-IsolatedPackageStagingRoot -OutputRoot $scratch -Rid win-x64
    Assert-True ($firstStaging -ne $secondStaging -and (Test-Path -LiteralPath $firstStaging) -and (Test-Path -LiteralPath $secondStaging)) 'Staging must not remove another active invocation.'
    $sourceBundle = Join-Path $scratch 'source-bundle'
    New-Item -ItemType Directory -Path $sourceBundle | Out-Null
    $sourceHost = Join-Path $sourceBundle 'rustolonia_host.dll'
    Set-Content -LiteralPath $sourceHost -Value 'stub host'
    Set-Content -LiteralPath (Join-Path $sourceBundle 'libexample.so.1') -Value 'versioned native library'
    $copyBundle = Join-Path $scratch 'source-bundle-copy'
    Prepare-ArtifactBundle -BundlePath $copyBundle | Out-Null
    $metadata = Join-Path $copyBundle 'metadata.txt'
    Set-Content -LiteralPath $metadata -Value 'preserve me'
    Copy-BundleFiles -SourceDirectory $sourceBundle -DestinationDirectory $copyBundle -HostFile $sourceHost -Rid win-x64
    Assert-True ((Get-Content -LiteralPath $metadata -Raw).Trim() -eq 'preserve me') 'Copying must preserve existing metadata.'
    Assert-True (Test-Path -LiteralPath (Join-Path $copyBundle 'libexample.so.1')) 'Versioned native libraries must be copied.'
    $staticSourceHost = Join-Path $sourceBundle 'rustolonia_host.lib'
    Set-Content -LiteralPath $staticSourceHost -Value 'static host'
    Set-Content -LiteralPath (Join-Path $sourceBundle 'SkiaSharp.lib') -Value 'static graphics library'
    Set-Content -LiteralPath (Join-Path $sourceBundle 'rustolonia-host-link.txt') -Value 'static SkiaSharp.lib'
    $staticBundle = Join-Path $scratch 'static-bundle-copy'
    Prepare-ArtifactBundle -BundlePath $staticBundle | Out-Null
    Copy-BundleFiles -SourceDirectory $sourceBundle -DestinationDirectory $staticBundle -HostFile $staticSourceHost -Rid win-x64 -Static
    Assert-True (Test-Path -LiteralPath (Join-Path $staticBundle 'SkiaSharp.lib')) 'Static packages must include static native libraries.'
    Assert-True (Test-Path -LiteralPath (Join-Path $staticBundle 'rustolonia-host-link.txt')) 'Static packages must include link directives.'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $staticBundle 'rustolonia_host.dll'))) 'Static packages must not include the shared host.'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $staticBundle 'libexample.so.1'))) 'Static packages must not include shared native libraries.'

    $staticPackages = Join-Path $scratch 'static-packages'
    $staticLibraries = @{}
    foreach ($name in @('SkiaSharp.NativeAssets.Win32', 'HarfBuzzSharp.NativeAssets.Win32', 'runtime.win-x64.Microsoft.DotNet.ILCompiler')) {
        $relative = "$($name.ToLowerInvariant())/1.0"
        $directory = Join-Path $staticPackages $relative
        New-Item -ItemType Directory -Force -Path $directory | Out-Null
        $staticLibraries["$name/1.0"] = @{ type = 'package'; path = $relative }
        if ($name -like '*.NativeAssets.*') {
            Set-Content -LiteralPath (Join-Path $directory 'LICENSE.txt') -Value "$name license"
            Set-Content -LiteralPath (Join-Path $directory 'THIRD-PARTY-NOTICES.txt') -Value "$name notices"
        }
    }
    $runtimePackage = Join-Path $staticPackages 'runtime.win-x64.microsoft.dotnet.ilcompiler' '1.0'
    Set-Content -LiteralPath (Join-Path $runtimePackage 'THIRD-PARTY-NOTICES.TXT') -Value '.NET runtime notices'
    $runtimePack = Join-Path $staticPackages 'microsoft.netcore.app.runtime.win-x64' '1.0'
    New-Item -ItemType Directory -Force -Path $runtimePack | Out-Null
    Set-Content -LiteralPath (Join-Path $runtimePack 'LICENSE.TXT') -Value '.NET runtime license'
    $winPublish = Join-Path $scratch 'win-static-publish'
    New-Item -ItemType Directory -Force -Path $winPublish | Out-Null
    $winGraphicsFiles = @{}
    foreach ($archive in @('skia.lib', 'SkiaSharp.lib', 'libHarfBuzzSharp.lib')) {
        $archivePath = Join-Path $winPublish $archive
        Set-Content -LiteralPath $archivePath -Value "fake $archive"
        $winGraphicsFiles["win-x64/$archive"] = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    $winAngleFiles = @{}
    foreach ($archive in @('libANGLE_static.lib', 'libGLESv2_static.lib')) {
        $archivePath = Join-Path $winPublish $archive
        Set-Content -LiteralPath $archivePath -Value "fake $archive"
        $winAngleFiles["win-x64/$archive"] = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    @{ component = 'skiasharp'; version = '1.0'; files = $winGraphicsFiles } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $winPublish 'STATIC-SKIASHARP-PROVENANCE.json')
    @{ component = 'angle'; version = 'chromium-7151'; files = $winAngleFiles } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $winPublish 'STATIC-ANGLE-PROVENANCE.json')
    Set-Content -LiteralPath (Join-Path $winPublish 'STATIC-ANGLE-NOTICES.txt') -Value 'ANGLE license'
    $packageFolders = @{}
    $packageFolders[$staticPackages] = @{}
    $staticAssets = Join-Path $scratch 'static.assets.json'
    @{ libraries = $staticLibraries; packageFolders = $packageFolders } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $staticAssets
    Copy-StaticNativeNotices -ProjectAssetsJsonPath $staticAssets -DestinationDirectory $staticBundle -Rid win-x64 -StaticPublishDirectory $winPublish
    $staticNoticeText = Get-Content -LiteralPath (Join-Path $staticBundle 'STATIC-NATIVE-NOTICES.txt') -Raw
    Assert-True ($staticNoticeText -match 'SkiaSharp.NativeAssets.Win32 license' -and $staticNoticeText -match 'HarfBuzzSharp.NativeAssets.Win32 notices' -and $staticNoticeText -match 'ANGLE license' -and $staticNoticeText -match '.NET runtime license' -and $staticNoticeText -match 'Copyright 2017 The Wuffs Authors') 'Static bundles must preserve graphics, ANGLE, Wuffs, and runtime notices.'
    Assert-True (Test-Path -LiteralPath (Join-Path $staticBundle 'STATIC-SKIASHARP-PROVENANCE.json')) 'Static bundles must record SkiaSharp provenance.'
    Assert-True (Test-Path -LiteralPath (Join-Path $staticBundle 'STATIC-ANGLE-PROVENANCE.json')) 'Windows static bundles must record ANGLE provenance.'
    Set-Content -LiteralPath (Join-Path $winPublish 'libANGLE_static.lib') -Value 'tampered'
    Assert-Throws { Copy-StaticNativeNotices -ProjectAssetsJsonPath $staticAssets -DestinationDirectory $staticBundle -Rid win-x64 -StaticPublishDirectory $winPublish } 'provenance does not match libANGLE_static.lib'
    Set-Content -LiteralPath (Join-Path $winPublish 'libANGLE_static.lib') -Value 'fake libANGLE_static.lib'
    Remove-Item -LiteralPath (Join-Path $staticPackages 'harfbuzzsharp.nativeassets.win32' '1.0' 'LICENSE.txt')
    Assert-Throws { Copy-StaticNativeNotices -ProjectAssetsJsonPath $staticAssets -DestinationDirectory $staticBundle -Rid win-x64 -StaticPublishDirectory $winPublish } 'Missing .* notice'
    foreach ($name in @('SkiaSharp.NativeAssets.Linux', 'HarfBuzzSharp.NativeAssets.Linux', 'runtime.linux-x64.Microsoft.DotNet.ILCompiler')) {
        $relative = "$($name.ToLowerInvariant())/1.0"
        $directory = Join-Path $staticPackages $relative
        New-Item -ItemType Directory -Force -Path $directory | Out-Null
        $staticLibraries["$name/1.0"] = @{ type = 'package'; path = $relative }
        if ($name -like '*.NativeAssets.*') {
            Set-Content -LiteralPath (Join-Path $directory 'LICENSE.txt') -Value "$name license"
            Set-Content -LiteralPath (Join-Path $directory 'THIRD-PARTY-NOTICES.txt') -Value "$name notices"
        } else {
            Set-Content -LiteralPath (Join-Path $directory 'THIRD-PARTY-NOTICES.TXT') -Value '.NET runtime notices'
        }
    }
    $runtimePack = Join-Path $staticPackages 'microsoft.netcore.app.runtime.linux-x64' '1.0'
    New-Item -ItemType Directory -Force -Path $runtimePack | Out-Null
    Set-Content -LiteralPath (Join-Path $runtimePack 'LICENSE.TXT') -Value '.NET runtime license'
    @{ libraries = $staticLibraries; packageFolders = $packageFolders } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $staticAssets
    $linuxPublish = Join-Path $scratch 'linux-static-publish'
    New-Item -ItemType Directory -Path $linuxPublish | Out-Null
    $linuxArchives = @{}
    foreach ($archive in @('libSkiaSharp.a', 'libskia.a', 'libHarfBuzzSharp.a')) {
        $path = Join-Path $linuxPublish $archive
        Set-Content -LiteralPath $path -Value "$archive fixture"
        $linuxArchives[$archive] = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    $linuxSourceNotices = Join-Path $linuxPublish 'STATIC-SKIASHARP-SOURCE-NOTICES.txt'
    Set-Content -LiteralPath $linuxSourceNotices -Value 'Source notices fixture'
    $linuxProvenance = @{
        version = '1.0'; rid = 'linux-x64'; glibcBuild = '2.35'; archives = $linuxArchives
        skiasharpCommit = 'a' * 40; skiaCommit = 'b' * 40
        noticesSha256 = (Get-FileHash -LiteralPath $linuxSourceNotices -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    $linuxProvenancePath = Join-Path $linuxPublish 'STATIC-SKIASHARP-PROVENANCE.json'
    $linuxProvenance | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $linuxProvenancePath
    Set-Content -LiteralPath (Join-Path $linuxPublish 'STATIC-LINUX-NOTICES.txt') -Value 'Linux fixture'
    Set-Content -LiteralPath (Join-Path $linuxPublish 'STATIC-LINUX-PROVENANCE.tsv') -Value "# archive`tpackage`tversion`tsha256`tdistribution", "libfontconfig.a`tlibfontconfig-dev:amd64`t2.13.1`t$('c' * 64)`tubuntu"
    Copy-StaticNativeNotices -ProjectAssetsJsonPath $staticAssets -DestinationDirectory $staticBundle -Rid linux-x64 -StaticPublishDirectory $linuxPublish
    $copiedProvenance = Get-Content -LiteralPath (Join-Path $staticBundle 'STATIC-SKIASHARP-PROVENANCE.json') -Raw | ConvertFrom-Json
    Assert-True ($copiedProvenance.rid -eq 'linux-x64' -and $copiedProvenance.archives.'libskia.a' -eq $linuxArchives['libskia.a']) 'Linux bundles must record provenance of the source-built archives.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $staticBundle 'STATIC-SKIASHARP-SOURCE-NOTICES.txt') -Raw).Trim() -eq 'Source notices fixture') 'Linux bundles must preserve source-built graphics notices.'
    & (Join-Path $root 'rust' 'generate-sbom.ps1') -Rid linux-x64 -Bundle $staticBundle
    $linuxSbom = Get-Content -LiteralPath (Join-Path $staticBundle 'sbom.cdx.json') -Raw | ConvertFrom-Json
    Assert-True (@($linuxSbom.components | Where-Object { $_.type -eq 'library' -and $_.name -eq 'libskia.a' -and $_.purl -eq "pkg:github/mono/skia@$($linuxProvenance.skiaCommit)" -and $_.hashes.content -eq $linuxArchives['libskia.a'] }).Count -eq 1) 'Linux SBOM must identify the source-built Skia archive and its hash.'
    Set-Content -LiteralPath $linuxSourceNotices -Value 'changed notices'
    Assert-Throws { Copy-StaticNativeNotices -ProjectAssetsJsonPath $staticAssets -DestinationDirectory $staticBundle -Rid linux-x64 -StaticPublishDirectory $linuxPublish } 'provenance does not match the source notices'
    Set-Content -LiteralPath $linuxSourceNotices -Value 'Source notices fixture'
    Set-Content -LiteralPath (Join-Path $linuxPublish 'libskia.a') -Value 'changed archive'
    Assert-Throws { Copy-StaticNativeNotices -ProjectAssetsJsonPath $staticAssets -DestinationDirectory $staticBundle -Rid linux-x64 -StaticPublishDirectory $linuxPublish } 'provenance does not match libskia.a'
    $linuxProvenance.rid = 'linux-arm64'
    $linuxProvenance | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $linuxProvenancePath
    Assert-Throws { Copy-StaticNativeNotices -ProjectAssetsJsonPath $staticAssets -DestinationDirectory $staticBundle -Rid linux-x64 -StaticPublishDirectory $linuxPublish } 'does not match linux-x64'
    Assert-Throws { Copy-BundleFiles -SourceDirectory $sourceBundle -DestinationDirectory $sourceBundle -HostFile $sourceHost -Rid win-x64 } 'differ|overlap|nested'
    $protectedBundle = Join-Path $scratch 'protected-bundle'
    New-Item -ItemType Directory -Path $protectedBundle | Out-Null
    Set-Content -LiteralPath (Join-Path $protectedBundle 'user.data') -Value 'preserve me'
    Assert-Throws { Prepare-ArtifactBundle -BundlePath $protectedBundle } 'Refusing'
    Assert-True (Test-Path -LiteralPath (Join-Path $protectedBundle 'user.data')) 'Refused output must preserve user data.'

    $signingRoot = Join-Path $scratch 'signing'
    New-Item -ItemType Directory -Path $signingRoot | Out-Null
    $extensionlessApp = Join-Path $signingRoot 'app'
    Set-Content -LiteralPath $extensionlessApp -Value 'app'
    Set-Content -LiteralPath (Join-Path $signingRoot 'LICENSE') -Value 'license'
    Set-Content -LiteralPath (Join-Path $signingRoot '.rustolonia-bundle-owner') -Value 'marker'
    $signerScript = Join-Path $scratch 'fake-sign.ps1'
    $signLog = Join-Path $scratch 'signatures.log'
    @'
param([Parameter(Mandatory, Position = 0)][string]$ArtifactPath)
Add-Content -LiteralPath (Join-Path $PSScriptRoot 'signatures.log') -Value $ArtifactPath
'@ | Set-Content -LiteralPath $signerScript
    Invoke-ArtifactSigning -ArtifactDirectory $signingRoot -SignCommand $signerScript -ExplicitFiles @($extensionlessApp)
    $signed = @(Get-Content -LiteralPath $signLog)
    Assert-True ($signed.Count -eq 1 -and $signed[0] -eq $extensionlessApp) 'An explicit extensionless app must be signable without any native-library matches.'
    $nativeLibrary = Join-Path $signingRoot 'libexample.so.1'
    Set-Content -LiteralPath $nativeLibrary -Value 'library'
    Invoke-ArtifactSigning -ArtifactDirectory $signingRoot -SignCommand $signerScript -ExplicitFiles @($extensionlessApp)
    $signed = @(Get-Content -LiteralPath $signLog)
    Assert-True ($signed -contains $nativeLibrary -and $signed.Count -eq 3) 'Signing must include native libraries, not LICENSE or owner markers.'
    Assert-Throws { Invoke-ArtifactSigning -ArtifactDirectory $signingRoot -SignCommand $signerScript -ExplicitFiles @('missing-app') } 'missing'
    Assert-True (@(Get-Content -LiteralPath $signLog).Count -eq 3) 'Missing signing inputs must fail before signing anything.'

    $transactionBundle = Join-Path $scratch 'transaction bundle'
    Prepare-ArtifactBundle -BundlePath $transactionBundle | Out-Null
    Set-Content -LiteralPath (Join-Path $transactionBundle 'old.bin') -Value 'last good package'
    Write-Checksums -Bundle $transactionBundle
    $originalChecksums = Get-Content -LiteralPath (Join-Path $transactionBundle 'checksums.sha256') -Raw
    foreach ($stage in @('cargo', 'signing', 'sbom', 'checksums')) {
        Assert-Throws {
            Invoke-ArtifactBundleTransaction -BundlePath $transactionBundle -Rid win-x64 -Build {
                param($workingBundle)
                Set-Content -LiteralPath (Join-Path $workingBundle 'new.bin') -Value 'incomplete replacement'
                throw "$stage failed"
            }
        } "$stage failed"
        Assert-True ((Get-Content -LiteralPath (Join-Path $transactionBundle 'checksums.sha256') -Raw) -eq $originalChecksums) "$stage failure changed the old package."
        Assert-True ((Get-Content -LiteralPath (Join-Path $transactionBundle 'old.bin') -Raw).Trim() -eq 'last good package') "$stage failure lost the old binary."
        Assert-True (-not (Test-Path -LiteralPath (Join-Path $transactionBundle 'new.bin'))) 'Partial bundles must not be published.'
    }
    & {
        function Move-ArtifactBundleDirectory {
            param([string]$LiteralPath, [string]$Destination)
            if ((Split-Path -Leaf $LiteralPath) -eq 'bundle') { throw 'simulated replacement failure' }
            [IO.Directory]::Move($LiteralPath, $Destination)
        }
        Assert-Throws {
            Invoke-ArtifactBundleTransaction -BundlePath $transactionBundle -Rid win-x64 -Build {
                param($workingBundle)
                Set-Content -LiteralPath (Join-Path $workingBundle 'new.bin') -Value 'replacement'
            }
        } 'simulated replacement failure'
    }
    Assert-True (Test-Path -LiteralPath (Join-Path $transactionBundle 'old.bin')) 'Failed replacement must restore the previous bundle.'
    Assert-Throws {
        Invoke-ArtifactBundleTransaction -BundlePath $protectedBundle -Rid win-x64 -Build { throw 'must not build' }
    } 'Refusing'
    Invoke-ArtifactBundleTransaction -BundlePath $transactionBundle -Rid win-x64 -Build {
        param($workingBundle)
        Assert-True (Test-Path -LiteralPath (Join-Path $transactionBundle 'old.bin')) 'Previous bundle must remain available while building.'
        Set-Content -LiteralPath (Join-Path $workingBundle 'new.bin') -Value 'complete replacement'
        Write-Checksums -Bundle $workingBundle
    }
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $transactionBundle 'old.bin'))) 'Successful replacement must remove stale outputs.'
    Assert-True (Test-Path -LiteralPath (Join-Path $transactionBundle 'new.bin')) 'Successful replacement must publish the new bundle.'
    Assert-True (@(Get-ChildItem -LiteralPath $scratch -Force -Filter '.win-x64.avalonia-staging.*').Count -eq 2) 'Transactions must clean their own staging without removing other invocations.'
    $uncreatedBundle = Join-Path $scratch 'uncreated bundle'
    Assert-Throws {
        Invoke-ArtifactBundleTransaction -BundlePath $uncreatedBundle -Rid win-x64 -Build { throw 'first build failed' }
    } 'first build failed'
    Assert-True (-not (Test-Path -LiteralPath $uncreatedBundle)) 'A failed first build must not expose a partial bundle.'

    $racedBundle = Join-Path $scratch 'raced bundle'
    Prepare-ArtifactBundle -BundlePath $racedBundle | Out-Null
    Set-Content -LiteralPath (Join-Path $racedBundle 'old.bin') -Value 'preserve on rollback failure'
    & {
        function Move-ArtifactBundleDirectory {
            param([string]$LiteralPath, [string]$Destination)
            if ((Split-Path -Leaf $LiteralPath) -eq 'bundle') {
                New-Item -ItemType Directory -Path $Destination | Out-Null
                Set-Content -LiteralPath (Join-Path $Destination 'user.data') -Value 'concurrent directory'
            }
            [IO.Directory]::Move($LiteralPath, $Destination)
        }
        Assert-Throws {
            Invoke-ArtifactBundleTransaction -BundlePath $racedBundle -Rid win-x64 -Build {} 3>$null
        } 'already exists|already in use'
    }
    Assert-True (Test-Path -LiteralPath (Join-Path $racedBundle 'user.data')) 'A replacement race must not overwrite concurrent user data.'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $racedBundle 'bundle'))) 'A replacement race must not nest the staged bundle.'
    $retained = @(Get-ChildItem -LiteralPath $scratch -Directory -Force -Filter '.win-x64.avalonia-staging.*' |
        Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'previous' 'old.bin') })
    Assert-True ($retained.Count -eq 1) 'A rollback failure must retain the previous package for recovery.'
    Remove-Item -LiteralPath $retained[0].FullName -Recurse -Force

    $archive = Join-Path $scratch 'package.tar.gz'
    $downloadedBundle = Join-Path $scratch 'downloaded bundle'
    New-Item -ItemType Directory -Path $downloadedBundle | Out-Null
    if (-not $IsWindows) {
        [IO.File]::SetUnixFileMode((Join-Path $transactionBundle 'new.bin'), [IO.UnixFileMode]'UserRead,UserWrite,UserExecute,GroupRead,GroupExecute,OtherRead,OtherExecute')
    }
    tar -czf $archive -C $transactionBundle .
    tar -xzf $archive -C $downloadedBundle
    Assert-True (Test-Path -LiteralPath (Join-Path $downloadedBundle '.rustolonia-bundle-owner')) 'Archive roundtrip must preserve the hidden ownership marker.'
    foreach ($line in Get-Content -LiteralPath (Join-Path $downloadedBundle 'checksums.sha256')) {
        $expected, $file = $line -split '\s+\*', 2
        Assert-True ((Get-FileHash -LiteralPath (Join-Path $downloadedBundle $file) -Algorithm SHA256).Hash.ToLowerInvariant() -eq $expected) "Archive checksum mismatch for $file."
    }
    if (-not $IsWindows) {
        Assert-True ([IO.File]::GetUnixFileMode((Join-Path $downloadedBundle 'new.bin')) -eq [IO.File]::GetUnixFileMode((Join-Path $transactionBundle 'new.bin'))) 'Archive roundtrip must preserve executable permissions.'
    }

    $consumer = Join-Path $scratch 'external app directory' 'My App'
    $scriptOutput = & (Join-Path $root 'rust' 'new-app.ps1') -Name demo_app -Destination $consumer -ProducerRoot $fakeProducer -RustoloniaRoot $root 6>&1
    $scriptText = $scriptOutput | Out-String
    $rustoloniaPath = $root.Replace('\', '/')
    $producerPath = $fakeProducer.Replace('\', '/')
    $manifestPath = (Join-Path $consumer 'avalonia-app.json').Replace('\', '/')
    $expectedCommand = "pwsh `"$rustoloniaPath/rust/build-app.ps1`" -ProducerRoot `"$producerPath`" -Manifest `"$manifestPath`" -UpdateLockFile"
    Assert-True ($scriptText.Contains($expectedCommand)) 'Printed build arguments must preserve exact spaced paths.'
    $cargoText = Get-Content -LiteralPath (Join-Path $consumer 'Cargo.toml') -Raw
    $relativeRustolonia = [IO.Path]::GetRelativePath($consumer, $root).Replace('\', '/')
    Assert-True ($cargoText.Contains("path = `"$relativeRustolonia/rust/rustolonia`"")) 'Cargo must reference Rustolonia relatively rather than the producer.'
    $projectText = Get-Content -LiteralPath (Join-Path $consumer 'managed' 'Consumer.Presentation.csproj') -Raw
    $managedRoot = Join-Path $consumer 'managed'
    Assert-True ($projectText.Contains([IO.Path]::GetRelativePath($managedRoot, $fakeProducer).Replace('\', '/')) -and
        $projectText.Contains([IO.Path]::GetRelativePath($managedRoot, $root).Replace('\', '/')) -and
        $projectText.Contains('$(MSBuildThisFileDirectory)') -and -not $projectText.Contains('__MANAGED_')) 'Presentation roots must be project-relative.'
    Assert-True ((Get-Content (Join-Path $consumer 'global.json') -Raw) -eq (Get-Content (Join-Path $root 'global.json') -Raw)) 'Consumer must inherit the supported SDK policy.'
    $scaffoldManifest = Get-Content (Join-Path $consumer 'avalonia-app.json') -Raw | ConvertFrom-Json
    Assert-True ($scaffoldManifest.rid -eq (Get-DefaultConsumerRid) -and $scaffoldManifest.outputDirectory -eq "artifacts/$($scaffoldManifest.rid)") 'Scaffold must default to host OS/architecture.'
    Assert-True (-not (Test-Path (Join-Path $consumer 'Cargo.lock'))) 'Scaffold must leave initial dependency resolution explicit.'
    Assert-Throws { & (Join-Path $root 'rust' 'new-app.ps1') -Name demo_app -Destination $consumer -ProducerRoot $fakeProducer -RustoloniaRoot $root } 'already exists'
    $invalidDestination = Join-Path $scratch 'invalid-consumer'
    Assert-Throws { & (Join-Path $root 'rust' 'new-app.ps1') -Name demo_app -Destination $invalidDestination -ProducerRoot (Join-Path $scratch 'missing-producer') -RustoloniaRoot $root } 'does not exist'
    Assert-True (-not (Test-Path -LiteralPath $invalidDestination)) 'Invalid roots must not create an output directory.'
    Push-Location $scratch
    try {
        & (Join-Path $root 'rust' 'new-app.ps1') -Name relative_app -Destination 'relative app' -ProducerRoot $fakeProducer -RustoloniaRoot $root -Rid linux-arm64 | Out-Null
        Assert-True (Test-Path -LiteralPath (Join-Path $scratch 'relative app' 'Cargo.toml')) 'Relative scaffolds must use the caller location.'
        Assert-True ((Get-Content (Join-Path $scratch 'relative app' 'avalonia-app.json') -Raw | ConvertFrom-Json).rid -eq 'linux-arm64') 'Explicit RID must override host default.'
    }
    finally { Pop-Location }

    & {
        $release = Get-Content (Join-Path $root 'rust' 'release-manifest.json') -Raw | ConvertFrom-Json
        $sourceCase = 'valid'
        $treeWrites = @{ Value = 0 }
        function git {
            $global:LASTEXITCODE = 0
            if ($args -contains 'rev-parse') {
                if ($sourceCase -eq 'revision') { return 'wrong-revision' }
                return $release.producerPin
            }
            if ($args -contains 'apply' -and $sourceCase -eq 'patch') { $global:LASTEXITCODE = 1 }
            if ($args -contains 'write-tree') {
                $treeWrites.Value++
                if ($sourceCase -eq 'source' -and $treeWrites.Value % 2 -eq 0) { return 'unexpected-tree' }
                return 'expected-tree'
            }
            if ($args -contains 'submodule' -and $sourceCase -eq 'submodule') { return '-012345 external/missing' }
            if ($args -contains 'foreach' -and $sourceCase -eq 'dirty-submodule') { return 'external/dirty' }
        }
        Assert-ConsumerSource -ProducerRoot $fakeProducer -RustoloniaRoot $root
        foreach ($case in @(
                @{ Name = 'revision'; Error = 'Producer revision must be' },
                @{ Name = 'patch'; Error = 'Cannot construct the expected producer tree' },
                @{ Name = 'source'; Error = 'changes beyond the declared Rustolonia patches' },
                @{ Name = 'submodule'; Error = 'submodules are missing or at the wrong revision' },
                @{ Name = 'dirty-submodule'; Error = 'submodules contain local changes' }
            )) {
            $sourceCase = $case.Name
            $treeWrites.Value = 0
            Assert-Throws { Assert-ConsumerSource -ProducerRoot $fakeProducer -RustoloniaRoot $root } $case.Error
        }
        $sourceCase = 'valid'
        $badReleaseRoot = Join-Path $scratch 'bad release'
        New-Item -ItemType Directory (Join-Path $badReleaseRoot 'rust') -Force | Out-Null
        $release.patches[0].path = 'tampered.patch'
        Set-Content (Join-Path $badReleaseRoot 'tampered.patch') 'tampered'
        $release | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $badReleaseRoot 'rust' 'release-manifest.json')
        Assert-Throws { Assert-ConsumerSource -ProducerRoot $fakeProducer -RustoloniaRoot $badReleaseRoot } 'patch hash mismatch'

        # -Source nskia checks the NSkia pin and nskia-patches instead.
        $nskiaRelease = Get-Content (Join-Path $root 'rust' 'release-manifest.json') -Raw | ConvertFrom-Json
        $nskiaPin = $nskiaRelease.nskia.pin
        function git {
            $global:LASTEXITCODE = 0
            if ($args -contains 'rev-parse') { return $(if ($sourceCase -eq 'revision') { $nskiaRelease.producerPin } else { $nskiaPin }) }
            if ($args -contains 'write-tree') { return 'expected-tree' }
        }
        $sourceCase = 'valid'
        Assert-ConsumerSource -ProducerRoot $fakeProducer -RustoloniaRoot $root -Source nskia
        $sourceCase = 'revision'
        Assert-Throws { Assert-ConsumerSource -ProducerRoot $fakeProducer -RustoloniaRoot $root -Source nskia } "must be $nskiaPin"
        $sourceCase = 'valid'
        $nskiaRelease.nskia.patches[0].path = 'tampered.patch'
        $nskiaRelease | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $badReleaseRoot 'rust' 'release-manifest.json')
        Assert-Throws { Assert-ConsumerSource -ProducerRoot $fakeProducer -RustoloniaRoot $badReleaseRoot -Source nskia } 'patch hash mismatch'
        function dotnet { $global:LASTEXITCODE = 0; '9.0.100' }
        Assert-Throws { Assert-ConsumerTools -Rid (Get-DefaultConsumerRid) -RustoloniaRoot $root -ConsumerRoot $consumer } 'Unsupported .NET SDK'
    }

    # A tiny local dependency exercises real Cargo lock and relocation behavior without network access.
    $layout = Join-Path $scratch 'portable layout'
    $portableRoot = Join-Path $layout 'rustolonia'
    $portableCrate = Join-Path $portableRoot 'rust' 'rustolonia'
    New-Item -ItemType Directory (Join-Path $portableCrate 'src') -Force | Out-Null
    Copy-Item (Join-Path $root 'global.json') (Join-Path $portableRoot 'global.json')
    Set-Content (Join-Path $portableCrate 'Cargo.toml') "[package]`nname = `"rustolonia`"`nversion = `"0.1.0`"`nedition = `"2021`""
    Set-Content (Join-Path $portableCrate 'src' 'lib.rs') ''
    $portableConsumer = Join-Path $layout 'consumer'
    & (Join-Path $root 'rust' 'new-app.ps1') -Name portable_app -Destination $portableConsumer -ProducerRoot $portableRoot -RustoloniaRoot $portableRoot | Out-Null
    $portableManifest = Join-Path $portableConsumer 'Cargo.toml'
    Assert-Throws { Invoke-Logged -Command @('cargo', 'metadata', '--offline', '--locked', '--format-version', '1', '--manifest-path', $portableManifest) } 'exit code'
    Invoke-Logged -Command @('cargo', 'metadata', '--offline', '--format-version', '1', '--manifest-path', $portableManifest) | Out-Null
    $lockHash = (Get-FileHash (Join-Path $portableConsumer 'Cargo.lock')).Hash
    $movedLayout = Join-Path $scratch 'moved layout'
    Move-Item -LiteralPath $layout -Destination $movedLayout
    $portableConsumer = Join-Path $movedLayout 'consumer'
    $portableManifest = Join-Path $portableConsumer 'Cargo.toml'
    $relocatedMetadata = Invoke-Logged -Command @('cargo', 'metadata', '--offline', '--locked', '--format-version', '1', '--manifest-path', $portableManifest) | ConvertFrom-Json
    Assert-True ($relocatedMetadata.packages.Count -eq 2) 'Relative Cargo references must resolve after relocating the entire layout.'
    $relocatedProject = [xml](Get-Content (Join-Path $portableConsumer 'managed' 'Consumer.Presentation.csproj') -Raw)
    $relocatedManagedDirectory = (Join-Path $portableConsumer 'managed') + [IO.Path]::DirectorySeparatorChar
    $relocatedRoot = $relocatedProject.Project.PropertyGroup.RustoloniaRoot.InnerText.Replace('$(MSBuildThisFileDirectory)', $relocatedManagedDirectory)
    Assert-True ([IO.Path]::GetFullPath($relocatedRoot) -eq (Join-Path $movedLayout 'rustolonia')) 'Managed references must remain project-relative after relocation.'
    foreach ($property in @('AvaloniaProducerRoot', 'RustoloniaRoot')) {
        Assert-True ($relocatedProject.Project.PropertyGroup.$property.Condition -eq "'`$($property)' == ''") "Explicit $property overrides must not be overwritten."
    }
    Assert-True ((Get-FileHash (Join-Path $portableConsumer 'Cargo.lock')).Hash -eq $lockHash) 'Locked metadata must not change the dependency lock.'
    Set-Content (Join-Path $movedLayout 'rustolonia' 'rust' 'rustolonia' 'Cargo.toml') "[package]`nname = `"rustolonia`"`nversion = `"0.2.0`"`nedition = `"2021`""
    Assert-Throws { Invoke-Logged -Command @('cargo', 'metadata', '--offline', '--locked', '--format-version', '1', '--manifest-path', $portableManifest) } 'exit code'

    $badManifest = Get-Content -LiteralPath (Join-Path $consumer 'avalonia-app.json') -Raw | ConvertFrom-Json -AsHashtable
    $badManifest.unexpected = $true
    $badManifestPath = Join-Path $consumer 'bad.json'
    $badManifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $badManifestPath
    Assert-Throws { & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $badManifestPath } 'unknown field'

    $outsideNoticeDirectory = Join-Path $scratch 'outside notices'
    New-Item -ItemType Directory -Force -Path $outsideNoticeDirectory | Out-Null
    $outsideNotice = Join-Path $outsideNoticeDirectory 'OUTSIDE.txt'
    Set-Content -LiteralPath $outsideNotice -Value 'must not be packaged'
    Set-Content -LiteralPath (Join-Path $consumer 'sbom.cdx.json') -Value 'reserved'
    Set-Content -LiteralPath (Join-Path $consumer 'SBOM.CDX.JSON') -Value 'reserved case variant'
    $firstNoticeDirectory = Join-Path $consumer 'first notices'
    $secondNoticeDirectory = Join-Path $consumer 'second notices'
    New-Item -ItemType Directory -Force -Path $firstNoticeDirectory, $secondNoticeDirectory | Out-Null
    Set-Content -LiteralPath (Join-Path $firstNoticeDirectory 'NOTICE.txt') -Value 'first'
    Set-Content -LiteralPath (Join-Path $secondNoticeDirectory 'notice.txt') -Value 'second'
    $noticeValidationCases = @(
        @{ Value = @($outsideNotice); Error = 'must be relative' },
        @{ Value = @([IO.Path]::GetRelativePath($consumer, $outsideNotice)); Error = 'must remain within' },
        @{ Value = @("NOTICE`nINJECTED"); Error = 'must not contain line terminators' },
        @{ Value = @('SBOM.CDX.JSON'); Error = 'reserved bundle filename' },
        @{ Value = @('first notices/NOTICE.txt', 'second notices/notice.txt'); Error = 'unique filenames' }
    )
    foreach ($case in $noticeValidationCases) {
        $badManifest = Get-Content -LiteralPath (Join-Path $consumer 'avalonia-app.json') -Raw | ConvertFrom-Json -AsHashtable
        $badManifest.noticeFiles = $case.Value
        $badManifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $badManifestPath
        Assert-Throws { & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $badManifestPath } $case.Error
    }
    $linkedNoticeDirectory = Join-Path $consumer 'linked notices'
    try {
        $linkType = if ($IsWindows) { 'Junction' } else { 'SymbolicLink' }
        New-Item -ItemType $linkType -Path $linkedNoticeDirectory -Target $outsideNoticeDirectory -ErrorAction Stop | Out-Null
        $badManifest = Get-Content -LiteralPath (Join-Path $consumer 'avalonia-app.json') -Raw | ConvertFrom-Json -AsHashtable
        $badManifest.noticeFiles = @('linked notices/OUTSIDE.txt')
        $badManifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $badManifestPath
        Assert-Throws { & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $badManifestPath } 'must not traverse'
    }
    finally {
        if (Test-Path -LiteralPath $linkedNoticeDirectory) {
            Remove-Item -LiteralPath $linkedNoticeDirectory -Force
        }
    }

    $invalidFields = @(
        @{ Field = 'version'; Value = '1' },
        @{ Field = 'version'; Value = '2026-01-01T00:00:00Z' },
        @{ Field = 'version'; Value = $true },
        @{ Field = 'version'; Value = 1.4 },
        @{ Field = 'version'; Value = $null },
        @{ Field = 'version'; Value = @(1) },
        @{ Field = 'packageName'; Value = '' },
        @{ Field = 'packageName'; Value = $null },
        @{ Field = 'packageName'; Value = 123 },
        @{ Field = 'binary'; Value = '' },
        @{ Field = 'binary'; Value = $null },
        @{ Field = 'binary'; Value = @('demo_app') },
        @{ Field = 'noticeFiles'; Value = 'LICENSE.app' },
        @{ Field = 'noticeFiles'; Value = @('') },
        @{ Field = 'rid'; Value = 'WIN-X64' },
        @{ Field = 'rid'; Value = @('win-x64') },
        @{ Field = 'configuration'; Value = 'release' },
        @{ Field = 'configuration'; Value = @('Release') },
        @{ Field = 'generatedRegistryFile'; Value = 'generated/CustomRegistry.g.cs' },
        @{ Field = 'generatedRegistryFile'; Value = 'generated/rustviewregistry.g.cs' }
    )
    foreach ($field in @('presentationProject', 'viewModelIr', 'generatedAdaptersDirectory', 'generatedRegistryFile', 'generatedRustFile', 'generatedContractFile', 'cargoManifest', 'outputDirectory')) {
        foreach ($value in @($null, '', 123, @('path'), @{ path = 'value' })) {
            $invalidFields += @{ Field = $field; Value = $value }
        }
    }
    foreach ($case in $invalidFields) {
        $badManifest = Get-Content -LiteralPath (Join-Path $consumer 'avalonia-app.json') -Raw | ConvertFrom-Json -AsHashtable
        $badManifest[$case.Field] = $case.Value
        $badManifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $badManifestPath
        Assert-Throws { & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $badManifestPath } "Invalid consumer manifest: $($case.Field)"
    }
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $consumer '.avalonia'))) 'Invalid manifests must not create build outputs.'

    & {
        $nativeOs = if ($IsWindows) { 'win' } elseif ($IsLinux) { 'linux' } else { 'osx' }
        $nativeRid = "$nativeOs-$(Get-CurrentRuntimeArchitecture)"
        $nativeTarget = Get-RidTargetInfo -Rid $nativeRid
        $mockArtifacts = Join-Path $scratch 'mock dotnet artifacts'
        $mockAssets = Join-Path $scratch 'mock.assets.json'
        Set-Content -LiteralPath $mockAssets -Value '{"libraries":{}}'
        Set-Content -LiteralPath (Join-Path $fakeProducer 'licence.md') -Value 'producer license'
        $dbusDirectory = Join-Path $fakeProducer 'external' 'Avalonia.DBus' 'src' 'Avalonia.DBus'
        New-Item -ItemType Directory -Force -Path $dbusDirectory | Out-Null
        Set-Content -LiteralPath (Join-Path $dbusDirectory 'Avalonia.DBus.csproj') -Value '<Project />'
        $failingSigner = Join-Path $scratch 'failing-sign.ps1'
        Set-Content -LiteralPath $failingSigner -Value "throw 'injected signing failure'"
        function rustup { $global:LASTEXITCODE = 0; $nativeTarget.Triple }
        function xcodebuild {}
        function git {
            $global:LASTEXITCODE = 0
            if ($args -contains 'rev-parse') { (Get-Content (Join-Path $root 'rust' 'release-manifest.json') -Raw | ConvertFrom-Json).producerPin }
        }
        function dotnet {
            $global:LASTEXITCODE = 0
            if ($args[0] -eq '--version') { return '10.0.400' }
            if ($args -contains '-getProperty:ProjectAssetsFile') {
                Assert-True ($args -contains "-p:AvaloniaRustDeveloperTools=$expectedDeveloperTools") 'SBOM metadata evaluation must preserve diagnostics mode.'
                return $mockAssets
            }
            if ($args[0] -ne 'publish') { return }
            Assert-True ($args -contains "-p:AvaloniaRustDeveloperTools=$expectedDeveloperTools") 'Publish must preserve diagnostics mode.'
            $publishOverride = @($args | Where-Object { $_ -like '-p:PublishDir=*' })
            $publish = if ($publishOverride.Count) { $publishOverride[0].Substring('-p:PublishDir='.Length) }
                else { Join-Path $mockArtifacts 'publish' 'Avalonia.Host' "release_$nativeRid" }
            New-Item -ItemType Directory -Force -Path $publish | Out-Null
            Set-Content -LiteralPath (Join-Path $publish $nativeTarget.HostFileName) -Value 'new host'
            if ($IsMacOS) { Set-Content -LiteralPath (Join-Path $publish 'libAvaloniaNative.dylib') -Value 'native library' }
        }
        function cargo {
            $global:LASTEXITCODE = 0
            if ($args[0] -eq 'fmt') { throw 'Consumer builds must not format handwritten Rust.' }
            if ($args[0] -eq 'metadata') {
                Assert-True (($args -contains '--locked') -eq $expectLockedMetadata) 'Only explicit lockfile updates may resolve without --locked.'
                $workspaceJson = ConvertTo-Json -InputObject $consumer -Compress
                return '{"workspace_root":' + $workspaceJson + ',"packages":[{"features":{"USB":[],"usb":[]}}]}'
            }
            if ($args -contains '--bin') { Assert-True ($args -contains '--locked') 'Consumer Cargo builds must be locked.' }
            if ($failureStage -eq 'cargo') { throw 'injected cargo failure' }
            $output = Join-Path $env:CARGO_TARGET_DIR $nativeTarget.Triple 'release'
            $name = 'demo_app'
            if ($args -contains '--example') {
                $output = Join-Path $output 'examples'
                $name = 'hello_world'
            }
            New-Item -ItemType Directory -Force -Path $output | Out-Null
            Set-Content -LiteralPath (Join-Path $output "$name$($nativeTarget.ExeExtension)") -Value 'new executable'
        }
        $savedEnvironment = @{}
        foreach ($key in @('AVN_DOTNET_ARTIFACTS', 'CARGO_TARGET_DIR', 'AVALONIA_RUST_SIGN_COMMAND', 'AVN_PACKAGE_SKIP_CARGO_BUILD')) {
            $savedEnvironment[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
        }
        try {
            $env:AVN_DOTNET_ARTIFACTS = $mockArtifacts
            $env:CARGO_TARGET_DIR = Join-Path $scratch 'mock cargo artifacts'
            $env:AVALONIA_RUST_SIGN_COMMAND = $failingSigner
            Remove-Item Env:AVN_PACKAGE_SKIP_CARGO_BUILD -ErrorAction SilentlyContinue
            $sampleOutput = Join-Path $scratch 'sample package output'
            $sampleBundle = Join-Path $sampleOutput $nativeRid
            $consumerBundle = Join-Path $consumer 'package output'
            foreach ($output in @($sampleBundle, $consumerBundle)) {
                Prepare-ArtifactBundle -BundlePath $output | Out-Null
                Set-Content -LiteralPath (Join-Path $output 'previous.bin') -Value 'last good release'
            }
            $mockManifest = Get-Content -LiteralPath (Join-Path $consumer 'avalonia-app.json') -Raw | ConvertFrom-Json -AsHashtable
            $mockManifest.rid = $nativeRid
            $mockManifest.configuration = 'Release'
            $mockManifest.outputDirectory = $consumerBundle
            Set-Content -LiteralPath (Join-Path $consumer 'LICENSE.app') -Value 'application license'
            $mockManifest.noticeFiles = @('LICENSE.app')
            $mockManifestPath = Join-Path $consumer 'mock-build.json'
            $mockManifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $mockManifestPath
            $expectLockedMetadata = $true
            $expectedDeveloperTools = 'false'
            foreach ($failureStage in @('cargo', 'signing')) {
                Assert-Throws {
                    & (Join-Path $root 'rust' 'package.ps1') -Rid $nativeRid -ProducerRoot $fakeProducer -OutputRoot $sampleOutput
                } "injected $failureStage failure"
                Assert-Throws {
                    & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $mockManifestPath -SkipGenerate
                    $expectLockedMetadata = $false
                    & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $mockManifestPath -SkipGenerate -UpdateLockFile
                } "injected $failureStage failure"
                foreach ($output in @($sampleBundle, $consumerBundle)) {
                    Assert-True ((Get-Content -LiteralPath (Join-Path $output 'previous.bin') -Raw).Trim() -eq 'last good release') "$failureStage failure in a packaging entry point lost the previous bundle."
                    Assert-True (@(Get-ChildItem -LiteralPath $output -Force).Count -eq 2) 'A failed packaging entry point exposed partial output.'
                }
            }
            $failureStage = 'none'
            Remove-Item Env:AVALONIA_RUST_SIGN_COMMAND
            & (Join-Path $root 'rust' 'package.ps1') -Rid $nativeRid -ProducerRoot $fakeProducer -OutputRoot $sampleOutput
            & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $mockManifestPath -SkipGenerate
            Assert-True ((Get-Content -LiteralPath (Join-Path $consumerBundle 'LICENSE.app') -Raw).Trim() -eq 'application license') 'Consumer bundles must include application-specific notice files.'
            $releaseChecksum = (Get-FileHash -LiteralPath (Join-Path $consumerBundle 'checksums.sha256')).Hash
            $expectedDeveloperTools = 'true'
            & (Join-Path $root 'rust' 'build-app.ps1') -ProducerRoot $fakeProducer -Manifest $mockManifestPath -SkipGenerate -DeveloperTools
            Assert-True (Test-Path -LiteralPath (Join-Path "$consumerBundle-devtools" 'checksums.sha256')) 'Diagnostics must publish to a separate bundle.'
            Assert-True ((Get-FileHash -LiteralPath (Join-Path $consumerBundle 'checksums.sha256')).Hash -eq $releaseChecksum) 'Diagnostics publication must preserve the normal release bundle.'
            foreach ($output in @($sampleBundle, $consumerBundle)) {
                Assert-True (-not (Test-Path -LiteralPath (Join-Path $output 'previous.bin'))) 'Successful entry points must replace stale bundles.'
                Assert-True (Test-Path -LiteralPath (Join-Path $output 'sbom.cdx.json')) 'Successful entry points must publish an SBOM.'
                foreach ($line in Get-Content -LiteralPath (Join-Path $output 'checksums.sha256')) {
                    $expected, $file = $line -split '\s+\*', 2
                    Assert-True ((Get-FileHash -LiteralPath (Join-Path $output $file) -Algorithm SHA256).Hash.ToLowerInvariant() -eq $expected) "Published checksum mismatch for $file."
                }
            }
        }
        finally {
            foreach ($key in $savedEnvironment.Keys) {
                if ($null -eq $savedEnvironment[$key]) { Remove-Item "Env:$key" -ErrorAction SilentlyContinue }
                else { [Environment]::SetEnvironmentVariable($key, $savedEnvironment[$key], 'Process') }
            }
        }
    }

    $inventory = Join-Path $scratch 'inventory'
    New-Item -ItemType Directory -Path $inventory | Out-Null
    [IO.File]::WriteAllBytes((Join-Path $inventory 'z.bin'), [byte[]](0x7A))
    [IO.File]::WriteAllBytes((Join-Path $inventory 'a.bin'), [byte[]](0x61))
    New-Item -ItemType Directory -Path (Join-Path $inventory 'nested') | Out-Null
    [IO.File]::WriteAllBytes((Join-Path $inventory 'nested' 'asset.bin'), [byte[]](0x62))
    Set-Content -LiteralPath (Join-Path $inventory '.hidden-metadata') -Value 'inventory metadata'
    & (Join-Path $root 'rust' 'generate-sbom.ps1') -Rid win-x64 -Bundle $inventory
    $first = [IO.File]::ReadAllBytes((Join-Path $inventory 'sbom.cdx.json'))
    & (Join-Path $root 'rust' 'generate-sbom.ps1') -Rid win-x64 -Bundle $inventory
    $second = [IO.File]::ReadAllBytes((Join-Path $inventory 'sbom.cdx.json'))
    Assert-True ([Linq.Enumerable]::SequenceEqual($first, $second)) 'Delivery inventory must be repeatable.'
    $sbom = Get-Content -LiteralPath (Join-Path $inventory 'sbom.cdx.json') -Raw | ConvertFrom-Json
    Assert-True ($sbom.components.name -contains '.hidden-metadata') 'Delivery inventory must include hidden metadata on every OS.'
    Assert-True ($sbom.components.name -contains 'nested/asset.bin') 'Delivery inventory must include files inside framework bundles.'
    Write-Checksums -Bundle $inventory
    Assert-True (@(Get-Content -LiteralPath (Join-Path $inventory 'checksums.sha256') | Where-Object { $_.EndsWith('*.hidden-metadata') }).Count -eq 1) 'Checksums must include hidden metadata on every OS.'

    $depsInventory = Join-Path $scratch 'deps-inventory'
    New-Item -ItemType Directory -Path $depsInventory | Out-Null
    [IO.File]::WriteAllBytes((Join-Path $depsInventory 'a.bin'), [byte[]](0x61))
    $fakeAssets = Join-Path $scratch 'project.assets.json'
    Set-Content -LiteralPath $fakeAssets -Value '{"libraries":{"Some.Package/1.2.3":{"type":"package"},"local-project/1.0.0":{"type":"project"}}}'
    $fakeCargoLock = Join-Path $scratch 'Cargo.lock'
    Set-Content -LiteralPath $fakeCargoLock -Value @'
[[package]]
name = "third-party-crate"
version = "0.4.1"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "rustolonia"
version = "0.1.0"
'@
    Set-Content -LiteralPath (Join-Path $depsInventory 'STATIC-LINUX-PROVENANCE.tsv') -Value "# archive`tpackage`tversion`tsha256`tdistribution", "libfontconfig.a`tlibfontconfig-dev:arm64`t2.13.1`t$('a' * 64)`tubuntu"
    & (Join-Path $root 'rust' 'generate-sbom.ps1') -Rid win-x64 -Bundle $depsInventory -CargoLockPath $fakeCargoLock -ProjectAssetsJsonPath $fakeAssets -ProducerPin 'deadbeef'
    $depsSbom = Get-Content -LiteralPath (Join-Path $depsInventory 'sbom.cdx.json') -Raw | ConvertFrom-Json
    Assert-True (@($depsSbom.components | Where-Object { $_.type -eq 'library' -and $_.purl -eq 'pkg:nuget/Some.Package@1.2.3' }).Count -eq 1) 'SBOM must include resolved NuGet package dependencies.'
    Assert-True (@($depsSbom.components | Where-Object { $_.type -eq 'library' -and $_.name -eq 'local-project' }).Count -eq 0) 'SBOM must not list local project references as third-party dependencies.'
    Assert-True (@($depsSbom.components | Where-Object { $_.type -eq 'library' -and $_.purl -eq 'pkg:cargo/third-party-crate@0.4.1' }).Count -eq 1) 'SBOM must include resolved Cargo dependencies.'
    Assert-True (@($depsSbom.components | Where-Object { $_.type -eq 'library' -and $_.name -eq 'rustolonia' -and $_.version -eq '0.1.0' }).Count -eq 0) 'SBOM must not list workspace-local crates without a [source] as third-party dependencies.'
    Assert-True (@($depsSbom.components | Where-Object { $_.type -eq 'library' -and $_.purl -eq 'pkg:deb/ubuntu/libfontconfig-dev@2.13.1?arch=arm64' }).Count -eq 1) 'SBOM must identify static Linux system packages.'
    Assert-True (@($depsSbom.metadata.properties | Where-Object { $_.name -eq 'avalonia:producer-pin' -and $_.value -eq 'deadbeef' }).Count -eq 1) 'SBOM must record the producer pin used to build the bundle.'
    & (Join-Path $root 'rust' 'generate-sbom.ps1') -Rid win-x64 -Bundle $depsInventory -CargoLockPath (Join-Path $scratch 'missing.lock') -ProjectAssetsJsonPath (Join-Path $scratch 'missing.assets.json')
    $missingSbom = Get-Content -LiteralPath (Join-Path $depsInventory 'sbom.cdx.json') -Raw | ConvertFrom-Json
    foreach ($ecosystem in @('nuget', 'cargo')) {
        $source = @($missingSbom.metadata.properties | Where-Object { $_.name -eq "avalonia:$ecosystem-dependency-source" })
        Assert-True ($source.Count -eq 1 -and $source[0].value -like 'unavailable:*does not exist') 'Missing supplied dependency files must not be reported as available.'
    }

    # Prebuilt host release assets consumed by rustolonia-sys/build.rs.
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid linux-arm64) -eq 'rustolonia-host-1.2.3-linux-arm64.tar.gz') 'Host asset names must match rustolonia-sys/build.rs.'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid linux-arm64 -LinuxBackend Drm) -eq 'rustolonia-host-1.2.3-linux-arm64-drm.tar.gz') 'DRM must have a separate release asset.'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid linux-x64 -LinuxBackend Drm -Symbols) -eq 'rustolonia-host-1.2.3-linux-x64-drm-symbols.tar.gz') 'DRM symbols must not overwrite desktop symbols.'
    Assert-Throws { Get-HostAssetName -Version '1.2.3' -Rid ios-arm64 -LinuxBackend Drm } 'requires a Linux RID'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid iossimulator-arm64) -eq 'rustolonia-host-1.2.3-iossimulator-arm64.tar.gz') 'iOS host asset names must follow the release convention.'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid osx-x64 -Flavor devtools -Symbols) -eq 'rustolonia-host-1.2.3-osx-x64-devtools-symbols.tar.gz') 'Host asset names must encode flavor and symbols.'
    Assert-Throws { Get-HostAssetName -Version '1.2.3' -Rid 'freebsd-x64' } 'Unsupported RID'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid osx-arm64 -Linkage Static) -eq 'rustolonia-host-1.2.3-osx-arm64-static.tar.gz') 'Static hosts must have a separate release asset.'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid linux-x64 -LinuxBackend Drm -Linkage Static) -eq 'rustolonia-host-1.2.3-linux-x64-drm-static.tar.gz') 'Static asset names must match rustolonia-sys host_variant.'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid linux-musl-arm64 -Linkage Static) -eq 'rustolonia-host-1.2.3-linux-musl-arm64-static.tar.gz') 'Fully static musl hosts need a distinct RID and asset.'
    Assert-Throws { Get-HostAssetName -Version '1.2.3' -Rid linux-musl-x64 } 'only with static linkage'
    Assert-Throws { Get-HostAssetName -Version '1.2.3' -Rid linux-musl-x64 -LinuxBackend Drm -Linkage Static } 'requires a glibc Linux RID'
    Assert-True ((Get-RidTargetInfo -Rid linux-musl-x64).Triple -eq 'x86_64-unknown-linux-musl') 'The musl asset must select the musl Rust target.'
    Assert-Throws { Get-HostAssetName -Version '1.2.3' -Rid ios-arm64 -Linkage Static } 'Only desktop RIDs'
    Assert-Throws { Get-HostAssetName -Version '1.2.3' -Rid $script:BrowserHostRid -Linkage Static } 'Only desktop RIDs'
    Assert-True ((Get-HostAssetName -Version '1.2.3' -Rid $script:NetWasmHostRid) -eq 'rustolonia-host-1.2.3-browser-netwasm.tar.gz') 'The NetWasm host must have its own release asset.'
    Assert-Throws { Get-HostAssetName -Version '1.2.3' -Rid $script:NetWasmHostRid -Linkage Static } 'Only desktop RIDs'
    Assert-True ((Get-RidTargetInfo -Rid win-x64).StaticHostFileName -eq 'rustolonia_host.lib') 'Windows static hosts must be .lib archives.'
    Assert-True ((Get-RidTargetInfo -Rid linux-arm64).StaticHostFileName -eq 'librustolonia_host.a') 'Unix static hosts must be .a archives.'
    $muslStage = Join-Path $scratch 'musl-static-provenance'
    New-Item -ItemType Directory -Path $muslStage | Out-Null
    $sourcePins = Join-Path $root 'rust/linux-musl-static-sources.tsv'
    $stagedPins = Join-Path $muslStage 'STATIC-LINUX-MUSL-SOURCES.tsv'
    Copy-Item -LiteralPath $sourcePins -Destination $stagedPins
    $muslNotices = Join-Path $muslStage 'STATIC-LINUX-NOTICES.txt'
    [IO.File]::WriteAllText($muslNotices, 'verified notices')
    $muslLines = @('# archive	package	version	sha256	distribution')
    foreach ($line in Get-Content -LiteralPath $sourcePins) {
        if ($line.StartsWith('#') -or -not $line) { continue }
        $file, $owner, $packageVersion, $sourceName, $sourceHash = $line -split "`t"
        $archive = Join-Path $muslStage $file
        [IO.File]::WriteAllText($archive, "archive $file")
        $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
        $distribution = if ($owner.StartsWith('xorg-')) { 'xorg' } else { 'alpine' }
        $muslLines += "$file`t$($owner):aarch64`t$packageVersion`t$hash`t$distribution"
    }
    $muslLines += "# notices-sha256`t$((Get-FileHash -LiteralPath $muslNotices -Algorithm SHA256).Hash.ToLowerInvariant())"
    $muslLines += "# sources-sha256`t$((Get-FileHash -LiteralPath $stagedPins -Algorithm SHA256).Hash.ToLowerInvariant())"
    $muslProvenance = Join-Path $muslStage 'STATIC-LINUX-PROVENANCE.tsv'
    [IO.File]::WriteAllLines($muslProvenance, [string[]]$muslLines)
    Assert-LinuxMuslStaticProvenance -Rid linux-musl-arm64 -Directory $muslStage
    [IO.File]::WriteAllText((Join-Path $muslStage 'libssl.a'), 'tampered')
    Assert-Throws { Assert-LinuxMuslStaticProvenance -Rid linux-musl-arm64 -Directory $muslStage } 'archive does not match'
    [IO.File]::WriteAllText((Join-Path $muslStage 'libssl.a'), 'archive libssl.a')
    [IO.File]::WriteAllText($muslNotices, 'tampered')
    Assert-Throws { Assert-LinuxMuslStaticProvenance -Rid linux-musl-arm64 -Directory $muslStage } 'notice or source metadata does not match'
    [IO.File]::WriteAllText($muslNotices, 'verified notices')
    & (Join-Path $root 'rust/generate-sbom.ps1') -Rid linux-musl-arm64 -Bundle $muslStage
    $muslSbom = Get-Content -LiteralPath (Join-Path $muslStage 'sbom.cdx.json') -Raw | ConvertFrom-Json
    Assert-True (@($muslSbom.components | Where-Object { $_.type -eq 'library' -and $_.purl -eq 'pkg:apk/alpine/openssl-libs-static@3.5.9-r1?arch=aarch64&distro=3.24' }).Count -eq 2) 'The musl SBOM must identify both static OpenSSL archives.'
    Assert-True (@($muslSbom.components | Where-Object { $_.type -eq 'library' -and $_.purl -eq 'pkg:generic/xorg/libxau@1.0.12?arch=aarch64' }).Count -eq 1) 'The musl SBOM must identify source-built X11 archives.'
    $resolvedLines = @("# baseline-sha256`t$((Get-FileHash -LiteralPath $sourcePins -Algorithm SHA256).Hash.ToLowerInvariant())")
    $resolvedLines += @(Get-Content -LiteralPath $sourcePins | ForEach-Object {
        $_.Replace("3.5.9-r1`topenssl-3.5.9.tar.gz", "3.5.10-r0`topenssl-3.5.10.tar.gz")
    })
    $owners = @(Get-Content -LiteralPath $sourcePins | Where-Object { $_ -and -not $_.StartsWith('#') } |
        ForEach-Object { ($_ -split "`t")[1] } | Where-Object { -not $_.StartsWith('xorg-') } | Sort-Object -Unique)
    foreach ($owner in $owners) { $resolvedLines += "# alpine-aport`t$owner`tfixture`t$('a' * 40)" }
    [IO.File]::WriteAllLines($stagedPins, [string[]]$resolvedLines)
    $resolvedProvenance = @($muslLines | Where-Object { $_ -notmatch '^# sources-sha256' } |
        ForEach-Object { $_.Replace("`t3.5.9-r1`t", "`t3.5.10-r0`t") })
    $resolvedProvenance += "# sources-sha256`t$((Get-FileHash -LiteralPath $stagedPins -Algorithm SHA256).Hash.ToLowerInvariant())"
    [IO.File]::WriteAllLines($muslProvenance, [string[]]$resolvedProvenance)
    Assert-LinuxMuslStaticProvenance -Rid linux-musl-arm64 -Directory $muslStage
    & (Join-Path $root 'rust/generate-sbom.ps1') -Rid linux-musl-arm64 -Bundle $muslStage
    $resolvedSbom = Get-Content -LiteralPath (Join-Path $muslStage 'sbom.cdx.json') -Raw | ConvertFrom-Json
    Assert-True (@($resolvedSbom.components | Where-Object { $_.type -eq 'library' -and $_.purl -eq 'pkg:apk/alpine/openssl-libs-static@3.5.10-r0?arch=aarch64&distro=3.24' }).Count -eq 2) 'The resolved musl SBOM must use the installed OpenSSL version.'
    [IO.File]::WriteAllLines($stagedPins, [string[]]@($resolvedLines | Where-Object { $_ -notmatch '^# alpine-aport\topenssl-libs-static\t' }))
    Assert-Throws { Assert-LinuxMuslStaticProvenance -Rid linux-musl-arm64 -Directory $muslStage } 'Missing static musl aports source commit'
    [IO.File]::WriteAllLines($stagedPins, [string[]]@($resolvedLines | ForEach-Object { $_.Replace("libXau-1.0.12.tar.xz", "libXau-9.9.9.tar.xz") }))
    Assert-Throws { Assert-LinuxMuslStaticProvenance -Rid linux-musl-arm64 -Directory $muslStage } 'Source-built X11 pin changed'
    [IO.File]::WriteAllLines($stagedPins, [string[]]@($resolvedLines | Where-Object { $_ -notmatch '^libssl\.a\t' }))
    Assert-Throws { Assert-LinuxMuslStaticProvenance -Rid linux-musl-arm64 -Directory $muslStage } 'baseline archive inventory'
    $muslReleaseScript = Get-Content -LiteralPath (Join-Path $root 'rust/install-linux-musl-deps.sh') -Raw
    Assert-True ($muslReleaseScript -match '(?m)^apk add --no-cache --upgrade "\$@"') 'The musl release builder must allow apk to upgrade pre-installed base-image dependencies.'
    Assert-True ($muslReleaseScript -notmatch '\b(build-base|clang21|cmake|gn|meson|samurai)=') 'Build-only Alpine host tools must not be pinned to mutable apk revisions.'
    $staticCargo = New-CargoBuildCommand -ManifestPath 'Cargo.toml' -PackageName app -TargetTriple aarch64-apple-darwin -BinaryName app -Features @('rustolonia/static-host')
    Assert-True (($staticCargo -join ' ') -eq 'cargo build --manifest-path Cargo.toml -p app --features rustolonia/static-host --bin app --target aarch64-apple-darwin --release') 'Static consumer builds must enable rustolonia/static-host.'
    $releaseVersion = Get-RustoloniaReleaseVersion -RustoloniaRoot $root
    Assert-True ($releaseVersion -match '^\d+\.\d+\.\d+') 'The release version must come from release-manifest.json.'
    $abiFingerprint = Get-AbiFingerprint -RustoloniaRoot $root
    Assert-True ($abiFingerprint -match '^[0-9a-f]{64}$') 'The ABI fingerprint must be a lowercase SHA-256.'

    $hostStage = Join-Path $scratch 'host-stage'
    New-Item -ItemType Directory -Path $hostStage | Out-Null
    Set-Content -LiteralPath (Join-Path $hostStage 'rustolonia_host.dll') -Value 'host' -NoNewline
    Set-Content -LiteralPath (Join-Path $hostStage 'LICENSE') -Value 'license' -NoNewline
    Write-HostManifest -Directory $hostStage -Version $releaseVersion -Rid win-x64 -AbiFingerprint $abiFingerprint -RustoloniaRoot $root -SourceRevision 'abc'
    $hostManifestText = [IO.File]::ReadAllText((Join-Path $hostStage 'host-manifest.json'))
    Assert-True (-not $hostManifestText.Contains("`r")) 'host-manifest.json must use LF line endings.'
    # rustolonia-sys reads the first occurrence of each key, so these keys must be unique.
    foreach ($key in @('version', 'rid', 'abiFingerprint')) {
        Assert-True (([regex]::Matches($hostManifestText, "`"$key`"\s*:")).Count -eq 1) "host-manifest.json must contain '$key' exactly once."
    }
    $hostManifest = $hostManifestText | ConvertFrom-Json
    Assert-True ($hostManifest.version -eq $releaseVersion -and $hostManifest.rid -eq 'win-x64' -and $hostManifest.abiFingerprint -eq $abiFingerprint) 'host-manifest.json must record version, RID and ABI fingerprint.'
    Assert-True ($hostManifest.hostFile -eq 'rustolonia_host.dll') 'host-manifest.json must name the host library.'
    Assert-True ($hostManifest.linkage -eq 'Shared') 'host-manifest.json must record the host linkage.'
    Assert-True ((@($hostManifest.files.name) -join ',') -eq 'LICENSE,rustolonia_host.dll') 'host-manifest.json must hash every other bundle file.'
    Write-HostManifest -Directory $hostStage -Version $releaseVersion -Rid linux-arm64 -LinuxBackend Drm -AbiFingerprint $abiFingerprint -RustoloniaRoot $root
    $drmManifest = Get-Content -LiteralPath (Join-Path $hostStage 'host-manifest.json') -Raw | ConvertFrom-Json
    Assert-True ($drmManifest.platform -eq 'LinuxDrm' -and $drmManifest.rid -eq 'linux-arm64') 'DRM manifests must retain the real RID and record the selected platform.'
    Write-HostManifest -Directory $hostStage -Version $releaseVersion -Rid win-x64 -AbiFingerprint $abiFingerprint -RustoloniaRoot $root -SourceRevision 'abc'

    $archiveFiles = @('rustolonia_host.dll', 'LICENSE', 'host-manifest.json')
    $archiveA = Join-Path $scratch 'host-a.tar.gz'
    $archiveB = Join-Path $scratch 'host-b.tar.gz'
    New-DeterministicTarGz -SourceDirectory $hostStage -RelativePaths $archiveFiles -Destination $archiveA -Timestamp 1700000000
    (Get-Item -LiteralPath (Join-Path $hostStage 'LICENSE')).LastWriteTimeUtc = [datetime]::UtcNow.AddDays(-3)
    New-DeterministicTarGz -SourceDirectory $hostStage -RelativePaths @($archiveFiles[2], $archiveFiles[1], $archiveFiles[0]) -Destination $archiveB -Timestamp 1700000000
    Assert-True ((Get-FileHash $archiveA).Hash -eq (Get-FileHash $archiveB).Hash) 'Host tarballs must be byte-identical for identical inputs.'
    $extracted = Join-Path $scratch 'host-extracted'
    New-Item -ItemType Directory -Path $extracted | Out-Null
    $archiveStream = [IO.Compression.GZipStream]::new([IO.File]::OpenRead($archiveA), [IO.Compression.CompressionMode]::Decompress)
    try { [Formats.Tar.TarFile]::ExtractToDirectory($archiveStream, $extracted, $false) }
    finally { $archiveStream.Dispose() }
    Assert-True (((@(Get-ChildItem -LiteralPath $extracted -File).Name | Sort-Object) -join ',') -eq 'host-manifest.json,LICENSE,rustolonia_host.dll') 'Host tarballs must have a flat root.'
    Assert-Throws { New-DeterministicTarGz -SourceDirectory $hostStage -RelativePaths @('../escape.txt') -Destination (Join-Path $scratch 'bad.tar.gz') } 'relative path inside'
    $assetHash = Write-AssetChecksum -Asset $archiveA
    Assert-True ((Get-Content -LiteralPath "$archiveA.sha256" -Raw) -eq "$assetHash  host-a.tar.gz`n") 'Checksum sidecars must use sha256sum format.'

    New-Item -ItemType Directory -Path (Join-Path $hostStage 'nested') | Out-Null
    Set-Content -LiteralPath (Join-Path $hostStage 'nested' 'framework-bin') -Value 'binary' -NoNewline
    $modeArchive = Join-Path $scratch 'host-modes.tar.gz'
    New-DeterministicTarGz -SourceDirectory $hostStage -RelativePaths @('LICENSE', 'nested/framework-bin') `
        -ExecutablePaths @('nested/framework-bin') -Destination $modeArchive
    $gzipStream = [IO.Compression.GZipStream]::new([IO.File]::OpenRead($modeArchive), [IO.Compression.CompressionMode]::Decompress)
    try {
        $tarReader = [Formats.Tar.TarReader]::new($gzipStream)
        try {
            $modes = @{}
            while ($entry = $tarReader.GetNextEntry()) { $modes[$entry.Name] = $entry.Mode }
            Assert-True (($modes['nested/framework-bin'] -band [IO.UnixFileMode]::UserExecute) -ne 0) 'Explicit framework binaries must retain executable mode.'
            Assert-True (($modes['LICENSE'] -band [IO.UnixFileMode]::UserExecute) -eq 0) 'Ordinary archive files must not become executable.'
        }
        finally { $tarReader.Dispose() }
    }
    finally { $gzipStream.Dispose() }

    $releaseRoot = Join-Path $scratch 'release-root'
    foreach ($relative in @('rust/rustolonia/Cargo.toml', 'rust/rustolonia-macros/Cargo.toml', 'rust/rustolonia-sys/Cargo.toml', 'rust/rustolonia-bindgen/Cargo.toml', 'rust/rustolonia-apk/Cargo.toml', 'rust/rustolonia-nskia-sys/Cargo.toml', 'rust/rustolonia-core/Cargo.toml', 'rust/rustolonia-theme/Cargo.toml', 'rust/rustolonia-theme-fluent/Cargo.toml', 'rust/rustolonia-theme-simple/Cargo.toml', 'rust/rustolonia-host/Cargo.toml', 'rust/rustolonia-parity/Cargo.toml', 'rust/release-manifest.json', 'build/SharedVersion.props', 'rust/rustolonia-sys/host-checksums.txt', 'rust/rustolonia-nskia-sys/nskia-checksums.txt')) {
        $destination = Join-Path $releaseRoot $relative
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
        Copy-Item -LiteralPath (Join-Path $root $relative) -Destination $destination
    }
    $prepareRelease = Join-Path $root 'rust' 'prepare-release.ps1'
    & $prepareRelease -Version 9.8.7-rc.1 -SkipCargoUpdate -RustoloniaRoot $releaseRoot | Out-Null
    Assert-True ((Get-RustoloniaReleaseVersion -RustoloniaRoot $releaseRoot) -eq '9.8.7-rc.1') 'prepare-release must bump every crate version.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia/Cargo.toml') -Raw) -match 'rustolonia-sys = \{ version = "=9\.8\.7-rc\.1"') 'prepare-release must bump the exact rustolonia-sys pin.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia/Cargo.toml') -Raw) -match 'rustolonia-host = \{ version = "=9\.8\.7-rc\.1"') 'prepare-release must bump the exact rustolonia-host pin.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-host/Cargo.toml') -Raw) -match 'rustolonia-core = \{ version = "=9\.8\.7-rc\.1"') 'prepare-release must bump the exact rustolonia-core pin.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-theme-simple/Cargo.toml') -Raw) -match 'rustolonia-theme = \{ version = "=9\.8\.7-rc\.1"') 'prepare-release must bump the exact rustolonia-theme pin of the theme crates.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-core/Cargo.toml') -Raw) -match 'rustolonia-nskia-sys = \{ version = "=9\.8\.7-rc\.1"') 'prepare-release must bump the exact rustolonia-nskia-sys pin of rustolonia-core.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $releaseRoot 'build/SharedVersion.props') -Raw) -match '<Version>9\.8\.7-rc\.1</Version>') 'prepare-release must bump SharedVersion.props.'
    Assert-True ((Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-apk/Cargo.toml') -Raw) -match '(?m)^version = "9\.8\.7-rc\.1"') 'prepare-release must bump rustolonia-apk.'
    $sumsLines = foreach ($rid in @('win-x64', 'win-arm64', 'linux-x64', 'linux-arm64', 'osx-x64', 'osx-arm64')) {
        "$('a' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $rid)"
        "$('b' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $rid -Symbols)"
    }
    $sumsLines += foreach ($rid in $script:IosHostRids) {
        "$('c' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $rid)"
    }
    $sumsLines += foreach ($rid in @('linux-x64', 'linux-arm64')) {
        "$('f' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $rid -LinuxBackend Drm)"
    }
    $sumsLines += foreach ($rid in @('win-x64', 'win-arm64', 'linux-x64', 'linux-arm64', 'osx-x64', 'osx-arm64')) {
        "$('9' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $rid -Linkage Static)"
    }
    $sumsLines += foreach ($rid in @('linux-x64', 'linux-arm64')) {
        "$('8' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $rid -LinuxBackend Drm -Linkage Static)"
    }
    $sumsLines += foreach ($rid in $script:MuslStaticHostRids) {
        "$('7' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $rid -Linkage Static)"
    }
    $sumsLines += "$('d' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $script:BrowserHostRid)"
    $sumsLines += "$('c' * 64)  $(Get-HostAssetName -Version '9.8.7-rc.1' -Rid $script:NetWasmHostRid)"
    $sumsLines += "$('e' * 64)  $(Get-AndroidHostAssetName -Version '9.8.7-rc.1')"
    $sumsLines += foreach ($rid in @('win-x64', 'win-arm64', 'linux-x64', 'linux-arm64', 'osx-x64', 'osx-arm64')) {
        "$('6' * 64)  rustolonia-nskia-9.8.7-rc.1-$rid.tar.gz"
    }
    $sumsLines += "$('f' * 64)  unrelated.apk"
    $sumsFile = Join-Path $scratch 'SHA256SUMS'
    [IO.File]::WriteAllLines($sumsFile, [string[]]$sumsLines)
    & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot | Out-Null
    $checksumLines = @(Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-sys/host-checksums.txt') | Where-Object { $_ -and -not $_.StartsWith('#') })
    Assert-True ($checksumLines.Count -eq 24) 'host-checksums.txt must list every desktop, DRM, static, musl, iOS, browser and NetWasm host tarball and the Android host APK.'
    Assert-True (@($checksumLines | Where-Object { $_ -like '*symbols*' -or $_ -like '*unrelated*' -or $_ -like '*nskia*' }).Count -eq 0) 'host-checksums.txt must not list symbol tarballs, libnskia or other files.'
    $nskiaChecksumLines = @(Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-nskia-sys/nskia-checksums.txt') | Where-Object { $_ -and -not $_.StartsWith('#') })
    Assert-True ($nskiaChecksumLines.Count -eq 6 -and @($nskiaChecksumLines | Where-Object { $_ -notlike "$('6' * 64)  rustolonia-nskia-9.8.7-rc.1-*.tar.gz" }).Count -eq 0) 'nskia-checksums.txt must list the static libnskia of every RID.'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*nskia-9.8.7-rc.1-linux-arm64.tar.gz' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-nskia-9\.8\.7-rc\.1-linux-arm64'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Select-Object -Skip 2))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-win-x64'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*iossimulator-arm64.tar.gz' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-iossimulator-arm64'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*-browser-wasm.tar.gz' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-browser-wasm'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*-browser-netwasm.tar.gz' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-browser-netwasm'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*-android.apk' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-android\.apk'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*linux-arm64-drm.tar.gz' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-linux-arm64-drm'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*osx-arm64-static.tar.gz' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-osx-arm64-static'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*linux-musl-arm64-static.tar.gz' }))
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-linux-musl-arm64-static'

    function Invoke-ChecksumsFromTestRelease([string]$ReleaseSums) {
        function gh {
            $destinationIndex = [Array]::IndexOf($args, '--dir') + 1
            if ($destinationIndex -lt 1 -or $destinationIndex -ge $args.Count) { throw 'Missing gh download directory.' }
            Copy-Item -LiteralPath $ReleaseSums -Destination (Join-Path $args[$destinationIndex] 'SHA256SUMS')
        }
        & $prepareRelease -Checksums -FromRelease -RustoloniaRoot $releaseRoot
    }

    [IO.File]::WriteAllLines($sumsFile, [string[]]$sumsLines)
    $releaseWarnings = @(Invoke-ChecksumsFromTestRelease $sumsFile 3>&1 | Where-Object { $_ -is [System.Management.Automation.WarningRecord] })
    Assert-True ($releaseWarnings.Count -eq 0) 'Recovering a complete release must not warn about missing hosts.'
    $checksumLines = @(Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-sys/host-checksums.txt') | Where-Object { $_ -and -not $_.StartsWith('#') })
    Assert-True ($checksumLines.Count -eq 24) 'Complete release recovery must retain every host.'

    $desktopOnlySums = @($sumsLines | Where-Object { $_ -notlike '*-ios*.tar.gz' -and $_ -notlike '*-browser-wasm.tar.gz' -and $_ -notlike '*-browser-netwasm.tar.gz' -and $_ -notlike '*-drm.tar.gz' -and $_ -notlike '*-static.tar.gz' -and $_ -notlike '*.apk' })
    [IO.File]::WriteAllLines($sumsFile, [string[]]$desktopOnlySums)
    $releaseWarnings = @(Invoke-ChecksumsFromTestRelease $sumsFile 3>&1 | Where-Object { $_ -is [System.Management.Automation.WarningRecord] })
    Assert-True ($releaseWarnings.Count -eq 7 -and $releaseWarnings[0].Message -match 'legacy desktop-only') 'Recovering a legacy release must warn about missing iOS, browser, NetWasm, DRM, static, musl and Android hosts.'
    $checksumLines = @(Get-Content -LiteralPath (Join-Path $releaseRoot 'rust/rustolonia-sys/host-checksums.txt') | Where-Object { $_ -and -not $_.StartsWith('#') })
    Assert-True ($checksumLines.Count -eq 6) 'Legacy release recovery must retain the desktop hosts.'
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot } 'no entry for rustolonia-host-9\.8\.7-rc\.1-ios-arm64'

    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*linux-musl-*-static.tar.gz' }))
    $releaseWarnings = @(Invoke-ChecksumsFromTestRelease $sumsFile 3>&1 | Where-Object { $_ -is [System.Management.Automation.WarningRecord] })
    Assert-True ($releaseWarnings.Count -eq 1 -and $releaseWarnings[0].Message -match 'no fully static Linux musl') 'Recovering an older static release must not require musl assets.'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*linux-musl-x64-static.tar.gz' }))
    Assert-Throws { Invoke-ChecksumsFromTestRelease $sumsFile } 'no entry for rustolonia-host-9\.8\.7-rc\.1-linux-musl-x64-static'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*iossimulator-arm64.tar.gz' }))
    Assert-Throws { Invoke-ChecksumsFromTestRelease $sumsFile } 'no entry for rustolonia-host-9\.8\.7-rc\.1-iossimulator-arm64'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*linux-arm64-drm.tar.gz' }))
    Assert-Throws { Invoke-ChecksumsFromTestRelease $sumsFile } 'no entry for rustolonia-host-9\.8\.7-rc\.1-linux-arm64-drm'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*rustolonia-nskia-*' }))
    $releaseWarnings = @(Invoke-ChecksumsFromTestRelease $sumsFile 3>&1 | Where-Object { $_ -is [System.Management.Automation.WarningRecord] })
    Assert-True ($releaseWarnings.Count -eq 1 -and $releaseWarnings[0].Message -match 'no static libnskia') 'Recovering a release without libnskia must warn, not fail.'
    [IO.File]::WriteAllLines($sumsFile, [string[]]($sumsLines | Where-Object { $_ -notlike '*nskia-9.8.7-rc.1-osx-x64.tar.gz' }))
    Assert-Throws { Invoke-ChecksumsFromTestRelease $sumsFile } 'no entry for rustolonia-nskia-9\.8\.7-rc\.1-osx-x64'

    # phase=all commits the checksums on the build source and tags it.
    [IO.File]::WriteAllLines($sumsFile, [string[]]$sumsLines)
    & $prepareRelease -Version 9.8.7-rc.1 -SkipCargoUpdate -RustoloniaRoot $releaseRoot | Out-Null
    & git -C $releaseRoot init --quiet
    foreach ($setting in @('user.name=Release Test', 'user.email=release@example.invalid', 'commit.gpgsign=false', 'tag.gpgsign=false', 'core.autocrlf=false')) {
        $key, $value = $setting -split '=', 2
        & git -C $releaseRoot config $key $value
    }
    & git -C $releaseRoot add --all
    & git -C $releaseRoot commit --quiet -m 'Prepare release 9.8.7-rc.1'
    $releaseSource = (& git -C $releaseRoot rev-parse HEAD).Trim()
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -RustoloniaRoot $releaseRoot -SourceRevision $releaseSource } 'only used with -CommitAndTag'
    $propsPath = Join-Path $releaseRoot 'build/SharedVersion.props'
    $cleanProps = [IO.File]::ReadAllBytes($propsPath)
    Add-Content -LiteralPath $propsPath -Value '<!-- dirty -->'
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -CommitAndTag -SourceRevision $releaseSource -RustoloniaRoot $releaseRoot } 'working tree has changes'
    [IO.File]::WriteAllBytes($propsPath, $cleanProps)
    & $prepareRelease -Checksums -SumsFile $sumsFile -CommitAndTag -SourceRevision $releaseSource -RustoloniaRoot $releaseRoot | Out-Null
    Assert-True ((& git -C $releaseRoot rev-parse 'HEAD^').Trim() -eq $releaseSource) 'The checksum commit must sit directly on the build source.'
    Assert-True ((& git -C $releaseRoot rev-parse 'v9.8.7-rc.1^{commit}').Trim() -eq (& git -C $releaseRoot rev-parse HEAD).Trim()) 'The release tag must point at the checksum commit.'
    Assert-True ((& git -C $releaseRoot cat-file -t 'v9.8.7-rc.1').Trim() -eq 'tag') 'The release tag must be annotated.'
    Assert-True (((& git -C $releaseRoot diff --name-only $releaseSource HEAD) -join ',') -eq 'rust/rustolonia-nskia-sys/nskia-checksums.txt,rust/rustolonia-sys/host-checksums.txt') 'The checksum commit must change only the host and libnskia checksums.'
    Assert-True ((& git -C $releaseRoot log -1 --format=%s).Trim() -eq 'Pin rustolonia 9.8.7-rc.1 release host checksums') 'Unexpected checksum commit message.'
    Assert-True (@(& git -C $releaseRoot status --porcelain).Count -eq 0) 'The checksum commit must leave a clean tree.'
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -CommitAndTag -SourceRevision $releaseSource -RustoloniaRoot $releaseRoot } 'is not the build source revision'
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -CommitAndTag -RustoloniaRoot $releaseRoot } 'Tag v9\.8\.7-rc\.1 already exists'
    & git -C $releaseRoot tag -d v9.8.7-rc.1 | Out-Null
    Assert-Throws { & $prepareRelease -Checksums -SumsFile $sumsFile -CommitAndTag -RustoloniaRoot $releaseRoot } 'already list these hashes'

    if ($RunNativeSmoke -or $RunStaticNativeSmoke) {
        $nativeTempRoot = [IO.Path]::GetTempPath()
        if ($IsMacOS) {
            # /var is a symlink to /private/var. MSBuild canonicalizes the project
            # directory before resolving references, so create the external smoke
            # consumer under the physical path as well.
            Push-Location -LiteralPath $nativeTempRoot
            try { $nativeTempRoot = (& /bin/pwd -P).Trim() }
            finally { Pop-Location }
        }
        $nativeScratch = Join-Path $nativeTempRoot ('rustolonia-native-' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $nativeScratch | Out-Null
        try {
            if ($RunNativeSmoke) { Test-NativeConsumer -Scratch $nativeScratch }
            if ($RunStaticNativeSmoke) { Test-NativeConsumer -Scratch $nativeScratch -Static }
        }
        finally {
            if (Test-Path -LiteralPath $nativeScratch) { Remove-Item -LiteralPath $nativeScratch -Recurse -Force }
        }
    }
}
finally {
    if (Test-Path -LiteralPath $scratch) { Remove-Item -LiteralPath $scratch -Recurse -Force }
}

Write-Host 'Helper and scaffold regressions passed.'

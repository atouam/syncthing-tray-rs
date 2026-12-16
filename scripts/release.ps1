#Requires -Version 7.0
[CmdletBinding()]
param(
    [string]$Compiler,
    [ValidatePattern('^v\d+\.\d+\.\d+$')][string]$SyncthingTag,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$work = Join-Path $root 'target\installer'
$target = 'x86_64-pc-windows-msvc'

function Resolve-InnoCompiler {
    if ($Compiler) { return (Get-Item -LiteralPath $Compiler).FullName }
    $candidates = @(
        "$work\compiler\ISCC.exe"
        (Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue).Source
        "$env:ProgramFiles\Inno Setup 7\ISCC.exe"
        "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe"
        "${env:ProgramFiles(x86)}\Inno Setup 7\ISCC.exe"
    )
    foreach ($path in $candidates) {
        if ($path -and (Test-Path -LiteralPath $path -PathType Leaf)) { return $path }
    }
    throw 'Install Inno Setup 7 or pass -Compiler with the path to ISCC.exe.'
}

function Build-Tray {
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot read Cargo package version.' }
    $version = ($metadata.packages | Where-Object name -eq 'syncthing-tray').version
    if (!$version) { throw 'Missing syncthing-tray package version.' }
    $flags = if ($Offline) { '--offline' }
    cargo build --profile dist --locked --target $target --target-dir "$root\target" $flags | Out-Host
    if ($LASTEXITCODE) { throw 'Tray build failed.' }
    return $version
}

function Get-SyncthingArchive {
    if ($Offline) {
        if (!$SyncthingTag) { throw 'Use -Offline with a previously built -SyncthingTag.' }
        $tag = $SyncthingTag
        $digest = Get-Content -LiteralPath "$work\syncthing-windows-amd64-$tag.zip.sha256" -TotalCount 1
    } else {
        $release = if ($SyncthingTag) { "tags/$SyncthingTag" } else { 'latest' }
        $info = Invoke-RestMethod "https://api.github.com/repos/syncthing/syncthing/releases/$release" -UserAgent 'syncthing-tray-builder'
        $tag = $info.tag_name
        if ($tag -cnotmatch '^v\d+\.\d+\.\d+$' -or $info.prerelease -or $info.draft -or
            ($SyncthingTag -and $tag -cne $SyncthingTag)) { throw 'Expected a stable Syncthing release.' }
        $digest = ($info.assets | Where-Object name -eq "syncthing-windows-amd64-$tag.zip").digest
    }
    if ($digest -notmatch '^sha256:[0-9a-f]{64}$') { throw 'Missing Syncthing SHA-256.' }
    $name = "syncthing-windows-amd64-$tag"
    $archive = "$work\$name.zip"
    $candidate = $archive
    if (!(Test-Path -LiteralPath $archive)) {
        if ($Offline) { throw "Missing cached archive $archive" }
        $candidate = "$archive.partial"
        Invoke-WebRequest "https://github.com/syncthing/syncthing/releases/download/$tag/$name.zip" -OutFile $candidate
    }
    if ("sha256:$((Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash)" -ne $digest) {
        throw "SHA-256 mismatch for $candidate"
    }
    if ($candidate -ne $archive) { Move-Item -LiteralPath $candidate -Destination $archive }
    if (!$Offline) { Set-Content -LiteralPath "$archive.sha256" -Value $digest -Encoding ascii }
    Expand-Archive -LiteralPath $archive -DestinationPath $work -Force
    @(
        "Syncthing $tag for Windows x64, unmodified upstream executable."
        "License: Mozilla Public License 2.0 (see LICENSE.txt)."
        "Source: https://github.com/syncthing/syncthing/tree/$tag"
        "Release: https://github.com/syncthing/syncthing/releases/tag/$tag"
        "Archive $digest"
    ) | Set-Content "$work\SOURCE.txt" -Encoding ascii
    return @{ Version = $tag.Substring(1); Directory = "$work\$name" }
}

function Build-Installers($Iscc, $Version, $TrayExe, $Engine) {
    & $Iscc /Q "/DTrayVersion=$Version" "/DTrayExe=$TrayExe" installer/tray.iss
    if ($LASTEXITCODE) { throw 'Tray package compilation failed.' }
    & $Iscc /Q "/DTrayVersion=$Version" "/DEngineVersion=$($Engine.Version)" "/DEngineDir=$($Engine.Directory)" installer/syncthing.iss
    if ($LASTEXITCODE) { throw 'Setup compilation failed.' }
}

function Publish-Release($TrayExe) {
    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null
    $sums = foreach ($source in $TrayExe, "$work\syncthing-tray-setup.exe") {
        $file = Copy-Item -LiteralPath $source -Destination $dist -Force -PassThru
        "$((Get-FileHash -LiteralPath $file.FullName).Hash)  $($file.Name)"
    }
    $sums | Set-Content "$dist\SHA256SUMS" -Encoding ascii
}

Push-Location $root
try {
    New-Item -ItemType Directory -Force $work | Out-Null
    $iscc = Resolve-InnoCompiler
    $version = Build-Tray
    $trayExe = "$root\target\$target\dist\syncthing-tray.exe"
    $engine = Get-SyncthingArchive
    Build-Installers $iscc $version $trayExe $engine
    Publish-Release $trayExe
    Write-Output "Built syncthing-tray $version with optional Syncthing $($engine.Version) in $root\dist"
} finally {
    Pop-Location
}

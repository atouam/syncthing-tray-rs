# Builds the tray and its installer into dist. Needs Rust and Inno Setup 7.
[CmdletBinding()]
param([string]$Compiler)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$trayExe = "$root\target\$target\dist\syncthing-tray.exe"
$setup = "$root\target\installer\syncthing-tray-setup.exe"

$iscc = @(
    $Compiler
    "$root\target\installer\compiler\ISCC.exe"
    "$env:ProgramFiles\Inno Setup 7\ISCC.exe"
    "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe"
    "${env:ProgramFiles(x86)}\Inno Setup 7\ISCC.exe"
) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
if (!$iscc) { throw 'Install Inno Setup 7 or pass -Compiler with the path to ISCC.exe.' }

Push-Location $root
try {
    $version = (cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json).packages[0].version
    if (!$version) { throw 'Cannot read the package version.' }
    cargo build --profile dist --locked --target $target --target-dir "$root\target"
    if ($LASTEXITCODE) { throw 'Tray build failed.' }
    & $iscc /Q "/DTrayVersion=$version" "/DTrayExe=$trayExe" installer/setup.iss
    if ($LASTEXITCODE) { throw 'Installer build failed.' }

    New-Item -ItemType Directory -Force dist | Out-Null
    $trayExe, $setup | ForEach-Object {
        $file = Copy-Item -LiteralPath $_ -Destination dist -Force -PassThru
        "$((Get-FileHash -LiteralPath $file.FullName).Hash)  $($file.Name)"
    } | Set-Content dist\SHA256SUMS -Encoding ascii
    Write-Output "Built syncthing-tray $version in $root\dist"
} finally {
    Pop-Location
}

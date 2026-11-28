param(
    [switch]$CreateDesktopShortcut,
    [switch]$Launch
)

$ErrorActionPreference = "Stop"

# Ensure Cargo & Rustup MSVC toolchain are on PATH
$toolchainBin = Join-Path $env:USERPROFILE ".rustup\toolchains\stable-x86_64-pc-windows-msvc\bin"
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $toolchainBin) {
    $env:PATH = "$toolchainBin;$cargoBin;$env:PATH"
}

Write-Host "[GameVault] Building optimized standalone --release binary (zero console window)..." -ForegroundColor Cyan
cargo build --release --bin gamevault

$releaseExe = Join-Path $PSScriptRoot "target\release\gamevault.exe"
$distDir = Join-Path $PSScriptRoot "dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

$distExe = Join-Path $distDir "GameVault.exe"
Copy-Item -Path $releaseExe -Destination $distExe -Force

$icoSrc = Join-Path $PSScriptRoot "assets\gamevault.ico"
$distIco = Join-Path $distDir "GameVault.ico"
if (Test-Path $icoSrc) {
    Copy-Item -Path $icoSrc -Destination $distIco -Force
}

$sizeMb = [Math]::Round((Get-Item $distExe).Length / 1MB, 2)
Write-Host "[GameVault] Ready: $distExe ($sizeMb MB)" -ForegroundColor Green

if ($CreateDesktopShortcut) {
    $desktop = [Environment]::GetFolderPath("Desktop")
    $lnkPath = Join-Path $desktop "GameVault.lnk"
    $wsh = New-Object -ComObject WScript.Shell
    $sc = $wsh.CreateShortcut($lnkPath)
    $sc.TargetPath = $distExe
    $sc.WorkingDirectory = $distDir
    $sc.Description = "GameVault - Quan ly thu vien & cap nhat game PC"
    if (Test-Path $distIco) {
        $sc.IconLocation = "$distIco,0"
    }
    $sc.Save()
    Write-Host "[GameVault] Desktop shortcut created: $lnkPath" -ForegroundColor Green
}

if ($Launch) {
    Start-Process -FilePath $distExe -WorkingDirectory $distDir
}

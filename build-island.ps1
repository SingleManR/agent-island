$ErrorActionPreference = "Stop"
$rustBin = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin"
$cleanPath = ($env:PATH -split ';' | Where-Object { $_ -notmatch 'STM32_SDK' }) -join ';'
$env:PATH = "$rustBin;$env:USERPROFILE\.cargo\bin;D:\Program Files\nodejs;$cleanPath;E:\STM32_SDK\mingw64\bin"

Set-Location $PSScriptRoot
Write-Host "[1/2] Building frontend..." -ForegroundColor Cyan
& "D:\Program Files\nodejs\npm.cmd" run build

Write-Host "[2/2] Building Tauri desktop binary..." -ForegroundColor Cyan
Set-Location "$PSScriptRoot\src-tauri"
cargo build --release --features tauri/custom-protocol

$outDir = "$PSScriptRoot\src-tauri\target\release"
foreach ($dll in @("libgcc_s_seh-1.dll", "libwinpthread-1.dll")) {
    if (Test-Path "$rustBin\$dll") {
        Copy-Item "$rustBin\$dll" $outDir -Force
    }
}
$wvDll = Get-ChildItem "$outDir\build" -Recurse -Filter "WebView2Loader.dll" -ErrorAction SilentlyContinue | Where-Object { $_.FullName -match "x64" } | Select-Object -First 1
if ($wvDll) {
    Copy-Item $wvDll.FullName "$outDir\WebView2Loader.dll" -Force
}
$appDir = "$PSScriptRoot\app"
New-Item -ItemType Directory -Force -Path $appDir | Out-Null
Copy-Item "$outDir\agent-dynamic-island.exe" "$appDir\AgentIsland.exe" -Force
foreach ($f in @("WebView2Loader.dll", "libgcc_s_seh-1.dll", "libwinpthread-1.dll")) {
    if (Test-Path "$outDir\$f") { Copy-Item "$outDir\$f" "$appDir\$f" -Force }
}
Write-Host "Build complete: $appDir\AgentIsland.exe" -ForegroundColor Green

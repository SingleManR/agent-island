@echo off
chcp 65001 >nul
cd /d "%~dp0"

if exist "%~dp0src-tauri\target\release\agent-dynamic-island.exe" (
    copy /Y "%~dp0src-tauri\target\release\agent-dynamic-island.exe" "%~dp0app\AgentIsland.exe" >nul 2>&1
) else if exist "%~dp0src-tauri\target\debug\agent-dynamic-island.exe" (
    copy /Y "%~dp0src-tauri\target\debug\agent-dynamic-island.exe" "%~dp0app\AgentIsland.exe" >nul 2>&1
)

if exist "%~dp0app\AgentIsland.exe" (
    start "" "%~dp0app\AgentIsland.exe"
) else (
    echo 未找到已编译程序，请先运行 build-island.ps1
    pause
)

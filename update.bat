@echo off
chcp 65001 >nul
cd /d "%~dp0"

if exist "%~dp0Updater.exe.new" (
    move /y "%~dp0Updater.exe.new" "%~dp0Updater.exe" >nul 2>&1
)

if exist "%~dp0Updater.exe" (
    start "" "%~dp0Updater.exe"
    exit /b 0
)

set "APP_DIR=%~dp0"
if "%APP_DIR:~-1%"=="\" set "APP_DIR=%APP_DIR:~0,-1%"

if exist "%APP_DIR%\installer\updater_ui.ps1" (
    powershell -NoProfile -ExecutionPolicy Bypass -STA -File "%APP_DIR%\installer\updater_ui.ps1" -AppDir "%APP_DIR%"
    if errorlevel 1 pause
    exit /b %errorlevel%
)
pause

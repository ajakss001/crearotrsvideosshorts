@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
cd /d "%~dp0"

set "APP_DIR=%~dp0"
if "%APP_DIR:~-1%"=="\" set "APP_DIR=%APP_DIR:~0,-1%"

if exist "%APP_DIR%\installer\updater_ui.ps1" (
    powershell -NoProfile -ExecutionPolicy Bypass -STA -File "%APP_DIR%\installer\updater_ui.ps1" -AppDir "%APP_DIR%"
    if errorlevel 1 (
        echo.
        echo [ERROR] Updater failed with code %errorlevel%.
        pause
    )
    exit /b %errorlevel%
)

echo ==================================================
echo   ShortCut Studio - Updater (GitHub Sync)
echo ==================================================
set "ZIP_URL=https://github.com/ajakss001/crearotrsvideosshorts/archive/refs/heads/main.zip"
powershell -NoProfile -Command "$ProgressPreference='SilentlyContinue'; curl.exe -L --fail -o '%TEMP%\shortscut_update.zip' '%ZIP_URL%'; tar.exe -xf '%TEMP%\shortscut_update.zip' -C '%TEMP%\shortscut_update_dir'"
echo Done!
pause

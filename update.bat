@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
cd /d "%~dp0"

if exist "%~dp0installer\updater_ui.ps1" (
    powershell -NoProfile -ExecutionPolicy Bypass -STA -WindowStyle Hidden -File "%~dp0installer\updater_ui.ps1" -AppDir "%~dp0"
    exit /b %errorlevel%
)

echo ==================================================
echo   ShortCut Studio - Updater (GitHub Sync)
echo ==================================================
set "ZIP_URL=https://github.com/ajakss001/crearotrsvideosshorts/archive/refs/heads/main.zip"
powershell -NoProfile -Command "$ProgressPreference='SilentlyContinue'; curl.exe -L --fail -o '%TEMP%\shortscut_update.zip' '%ZIP_URL%'; tar.exe -xf '%TEMP%\shortscut_update.zip' -C '%TEMP%\shortscut_update_dir'"
echo Done!
pause

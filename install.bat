@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
cd /d "%~dp0"

echo ==================================================
echo   Morozov Studio - Native Installer (Windows)
echo ==================================================

:: 1. Unpack bundled FFmpeg if not yet installed (no Python required)
if not exist "bin\ffmpeg\ffmpeg.exe" (
    if exist "vendor\ffmpeg\ffmpeg-win64.zip.part001" (
        echo [INFO] Installing bundled FFmpeg into bin\ffmpeg...
        if not exist "bin\ffmpeg" mkdir "bin\ffmpeg"
        set "TMP_FFZIP=%TEMP%\mrz_ffmpeg_%RANDOM%.zip"
        copy /b "vendor\ffmpeg\ffmpeg-win64.zip.part*" "!TMP_FFZIP!" >nul
        if errorlevel 1 (
            echo [ERROR] Failed to assemble FFmpeg archive parts.
            pause
            exit /b 1
        )
        tar -xf "!TMP_FFZIP!" -C "%~dp0bin\ffmpeg" >nul 2>&1
        if errorlevel 1 (
            powershell -NoProfile -Command "Expand-Archive -Path '!TMP_FFZIP!' -DestinationPath '%~dp0bin\ffmpeg' -Force"
        )
        del /q "!TMP_FFZIP!" >nul 2>&1
        if not exist "bin\ffmpeg\ffmpeg.exe" (
            echo [ERROR] Failed to extract FFmpeg into bin\ffmpeg.
            pause
            exit /b 1
        )
    ) else (
        echo [WARNING] Bundled FFmpeg archive not found in vendor\ffmpeg.
    )
) else (
    echo [OK] Bundled FFmpeg already installed at bin\ffmpeg
)

:: Register bin\ffmpeg in User PATH safely
if exist "%~dp0bin\ffmpeg\ffmpeg.exe" (
    powershell -NoProfile -Command "$t = '%~dp0bin\ffmpeg'; $cur = [Environment]::GetEnvironmentVariable('Path', 'User'); if (-not $cur) { $cur = '' }; $parts = $cur -split ';' | Where-Object { $_ -ne '' }; if ($parts -notcontains $t) { [Environment]::SetEnvironmentVariable('Path', (($parts + $t) -join ';'), 'User') }" >nul 2>&1
)

:: 2. Create Desktop shortcut for 1-click native app launch
if exist "%~dp0Morozov Studio.exe" (
    powershell -NoProfile -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\Morozov Studio.lnk'); $s.TargetPath = '%~dp0Morozov Studio.exe'; $s.WorkingDirectory = '%~dp0'; $s.IconLocation = '%~dp0frontend\favicon.ico,0'; $s.Description = 'Morozov Studio - Pro Video Editor'; $s.Save()" >nul 2>&1
    echo [OK] Desktop shortcut created: Morozov Studio.lnk
) else (
    echo [ERROR] Morozov Studio.exe not found!
    pause
    exit /b 1
)

echo.
echo ==================================================
echo   Installation complete! Starting Morozov Studio...
echo ==================================================
start "" "%~dp0Morozov Studio.exe"
exit /b 0

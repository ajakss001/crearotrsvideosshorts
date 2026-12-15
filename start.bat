@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
cd /d "%~dp0"

if not exist "bin\ffmpeg\ffmpeg.exe" (
    if exist "vendor\ffmpeg\ffmpeg-win64.zip.part001" (
        echo [INFO] Extracting bundled FFmpeg...
        if not exist "bin\ffmpeg" mkdir "bin\ffmpeg"
        set "TMP_FFZIP=%TEMP%\sc_ffmpeg_%RANDOM%.zip"
        copy /b "vendor\ffmpeg\ffmpeg-win64.zip.part*" "!TMP_FFZIP!" >nul
        tar -xf "!TMP_FFZIP!" -C "%~dp0bin\ffmpeg" >nul 2>&1
        if errorlevel 1 (
            powershell -NoProfile -Command "Expand-Archive -Path '!TMP_FFZIP!' -DestinationPath '%~dp0bin\ffmpeg' -Force"
        )
        del /q "!TMP_FFZIP!" >nul 2>&1
    )
)

if exist "%~dp0ShortCut Studio.exe" (
    start "" "%~dp0ShortCut Studio.exe"
    exit /b 0
)

echo [ERROR] ShortCut Studio.exe not found!
pause
exit /b 1

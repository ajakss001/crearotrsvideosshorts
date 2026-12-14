@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
cd /d "%~dp0"

echo ==================================================
echo   ShortCut Studio - Local AI Video Clipper (9:16)
echo ==================================================

:: 1. Locate real Python only if .venv does not exist yet
if not exist ".venv\Scripts\python.exe" (
    set "PYTHON_EXE="
    for %%P in (
        "%LOCALAPPDATA%\Programs\Python\Python312\python.exe"
        "%LOCALAPPDATA%\Programs\Python\Python311\python.exe"
        "python"
        "py"
    ) do (
        if not defined PYTHON_EXE (
            %%~P -c "import sys; assert sys.version_info >= (3, 10)" >nul 2>&1
            if !errorlevel! == 0 (
                set "PYTHON_EXE=%%~P"
            )
        )
    )

    if not defined PYTHON_EXE (
        echo [INFO] Python 3.10+ not found. Running install.bat...
        call "%~dp0install.bat"
        exit /b %errorlevel%
    )
    echo [OK] Python: !PYTHON_EXE!
    echo [INFO] Creating virtual environment .venv...
    !PYTHON_EXE! -m venv .venv
    if errorlevel 1 (
        echo [ERROR] Failed to create .venv
        pause
        exit /b 1
    )
) else (
    echo [OK] Using existing .venv Python
)

call ".venv\Scripts\activate.bat"

:: 2. Install bundled FFmpeg automatically if not yet unpacked
if not exist "bin\ffmpeg\ffmpeg.exe" (
    if exist "vendor\ffmpeg\ffmpeg-win64.zip.part001" (
        echo [INFO] Installing bundled FFmpeg automatically...
        python installer\unpack_ffmpeg.py
    )
)

if exist "bin\ffmpeg\ffmpeg.exe" (
    set "PATH=%~dp0bin\ffmpeg;%PATH%"
)

where ffmpeg >nul 2>&1
if errorlevel 1 (
    for /d %%D in ("%LOCALAPPDATA%\Microsoft\WinGet\Packages\Gyan.FFmpeg*") do (
        for /r "%%D" %%F in (ffmpeg.exe) do (
            if exist "%%F" (
                set "PATH=%%~dpF;%PATH%"
            )
        )
    )
    if exist "%LOCALAPPDATA%\Microsoft\WinGet\Links\ffmpeg.exe" (
        set "PATH=%LOCALAPPDATA%\Microsoft\WinGet\Links;%PATH%"
    )
    if exist "C:\ffmpeg\bin\ffmpeg.exe" (
        set "PATH=C:\ffmpeg\bin;%PATH%"
    )
)

where ffmpeg >nul 2>&1
if errorlevel 1 (
    echo [ERROR] FFmpeg not found! Run install.bat to unpack bundled FFmpeg.
    pause
    exit /b 1
)
echo [OK] FFmpeg found.

:: 3. Install dependencies on first run
if not exist ".venv\.deps_installed" (
    echo [INFO] Installing dependencies from requirements.txt...
    python -m pip install --upgrade pip
    pip install -r requirements.txt
    if errorlevel 1 (
        echo [ERROR] Failed to install requirements.txt
        pause
        exit /b 1
    )
    echo installed> ".venv\.deps_installed"
)

:: 4. Open browser once server responds, then start FastAPI
set HF_HUB_DISABLE_XET=1
set HF_HUB_DISABLE_SYMLINKS_WARNING=1
set HF_HUB_DOWNLOAD_TIMEOUT=60
echo [INFO] Starting ShortCut Studio at http://localhost:8000 ...
start "" /b powershell -NoProfile -WindowStyle Hidden -Command "for ($i=0; $i -lt 60; $i++) { try { $c = New-Object Net.Sockets.TcpClient('127.0.0.1', 8000); $c.Close(); Start-Process 'http://localhost:8000'; break } catch { Start-Sleep -Milliseconds 500 } }"

python -m uvicorn backend.main:app --host 127.0.0.1 --port 8000
pause

@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
cd /d "%~dp0"

echo ==================================================
echo   ShortCut Studio - Auto Installer (Windows)
echo ==================================================

:: 1. Locate Python 3.10+ (or install automatically via winget)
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
    echo [INFO] Python 3.10+ not found. Installing Python 3.12 via winget...
    where winget >nul 2>&1
    if errorlevel 1 (
        echo [ERROR] Python 3.10+ and winget were not found.
        echo Please install Python 3.12 from https://www.python.org/downloads/
        pause
        exit /b 1
    )
    winget install Python.Python.3.12 --silent --accept-package-agreements --accept-source-agreements
    if exist "%LOCALAPPDATA%\Programs\Python\Python312\python.exe" (
        set "PYTHON_EXE=%LOCALAPPDATA%\Programs\Python\Python312\python.exe"
    ) else (
        echo [ERROR] Python 3.12 installation did not complete automatically.
        pause
        exit /b 1
    )
)
echo [OK] Python: !PYTHON_EXE!

:: 2. Create virtual environment if needed
if not exist ".venv\Scripts\python.exe" (
    echo [INFO] Creating virtual environment .venv...
    !PYTHON_EXE! -m venv .venv
    if errorlevel 1 (
        echo [ERROR] Failed to create .venv
        pause
        exit /b 1
    )
)
call ".venv\Scripts\activate.bat"

:: 3. Install Python dependencies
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

:: 4. Unpack bundled FFmpeg from vendor/ffmpeg/ into bin/ffmpeg/ and register in User PATH
echo [INFO] Installing bundled FFmpeg into system...
python installer\unpack_ffmpeg.py
if errorlevel 1 (
    echo [ERROR] Failed to install bundled FFmpeg.
    pause
    exit /b 1
)

:: 5. Create Desktop shortcut for 1-click PC App launch (silent, no console)
if exist "%~dp0ShortCut Studio.exe" (
    powershell -NoProfile -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\ShortCut Studio.lnk'); $s.TargetPath = '%~dp0ShortCut Studio.exe'; $s.WorkingDirectory = '%~dp0'; $s.IconLocation = '%~dp0frontend\favicon.ico,0'; $s.Description = 'ShortCut Studio 9:16 AI Video Editor'; $s.Save()" >nul 2>&1
) else (
    powershell -NoProfile -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\ShortCut Studio.lnk'); $s.TargetPath = 'wscript.exe'; $s.Arguments = '\"%~dp0ShortCutStudio.vbs\"'; $s.WorkingDirectory = '%~dp0'; $s.IconLocation = '%~dp0frontend\favicon.ico,0'; $s.Description = 'ShortCut Studio 9:16 AI Video Editor'; $s.Save()" >nul 2>&1
)
echo [OK] Desktop shortcut created: ShortCut Studio.lnk

echo.
echo ==================================================
echo   Installation complete! Starting ShortCut Studio...
echo ==================================================
if exist "%~dp0ShortCut Studio.exe" (
    start "" "%~dp0ShortCut Studio.exe"
) else (
    call "%~dp0start.bat"
)

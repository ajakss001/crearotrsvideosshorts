@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
cd /d "%~dp0"

echo ==================================================
echo   ShortCut Studio - Updater (GitHub Sync)
echo ==================================================
set "REPO_URL=https://github.com/ajakss001/crearotrsvideosshorts.git"
set "ZIP_URL=https://github.com/ajakss001/crearotrsvideosshorts/archive/refs/heads/main.zip"

where git >nul 2>&1
if %errorlevel% == 0 (
    if exist ".git" (
        echo [INFO] Pulling latest updates via Git...
        git fetch origin main
        if !errorlevel! == 0 (
            git reset --hard origin/main
            goto :post_update
        )
        echo [WARN] Git pull failed, falling back to ZIP download...
    )
)

echo [INFO] Downloading latest release archive from GitHub...
powershell -NoProfile -Command ^
  "$ErrorActionPreference='Stop'; " ^
  "$ProgressPreference='SilentlyContinue'; " ^
  "$tmpZip = Join-Path $env:TEMP 'shortscut_update.zip'; " ^
  "$tmpDir = Join-Path $env:TEMP 'shortscut_update_dir'; " ^
  "if (Test-Path $tmpDir) { Remove-Item $tmpDir -Recurse -Force }; " ^
  "if (Get-Command curl.exe -ErrorAction SilentlyContinue) { " ^
  "  & curl.exe -L --fail --retry 2 -o $tmpZip '%ZIP_URL%'; " ^
  "  if ($LASTEXITCODE -ne 0) { throw 'curl download failed' } " ^
  "} else { " ^
  "  Invoke-WebRequest -Uri '%ZIP_URL%' -OutFile $tmpZip -UseBasicParsing; " ^
  "}; " ^
  "Expand-Archive -Path $tmpZip -DestinationPath $tmpDir -Force; " ^
  "$src = (Get-ChildItem $tmpDir -Directory | Select-Object -First 1).FullName; " ^
  "$keep = @('.venv', 'bin', 'uploads', 'output', 'work', '.git'); " ^
  "Get-ChildItem $src -Force | Where-Object { $keep -notcontains $_.Name } | ForEach-Object { " ^
  "  Copy-Item $_.FullName -Destination (Join-Path (Get-Location) $_.Name) -Recurse -Force " ^
  "}; " ^
  "Remove-Item $tmpZip -Force -ErrorAction SilentlyContinue; " ^
  "Remove-Item $tmpDir -Recurse -Force -ErrorAction SilentlyContinue; " ^
  "Write-Output '[OK] Files updated from GitHub!'"

if errorlevel 1 (
    echo [ERROR] Failed to download update from GitHub. Check your internet connection.
    pause
    exit /b 1
)

:post_update
if exist ".venv\Scripts\python.exe" (
    call ".venv\Scripts\activate.bat"
    echo [INFO] Updating Python dependencies...
    python -m pip install -r requirements.txt --quiet
    if exist "vendor\ffmpeg\ffmpeg-win64.zip.part001" (
        echo [INFO] Checking bundled FFmpeg...
        python installer\unpack_ffmpeg.py
    )
) else (
    echo [INFO] Virtual environment not found, running install.bat...
    call "%~dp0install.bat"
    exit /b %errorlevel%
)

echo.
echo ==================================================
echo   Update complete! You can now start ShortCut Studio.
echo ==================================================
pause

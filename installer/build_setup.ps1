param(
    [switch]$SkipBuild,
    [string]$Version = "3.0.0"
)

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$RustDir = Join-Path $Root "rust-app"
$DistDir = Join-Path $Root "dist"
$BinFFmpeg = Join-Path $Root "bin\ffmpeg"
$VendorFFmpeg = Join-Path $Root "vendor\ffmpeg"

$env:Path = "$env:USERPROFILE\.cargo\bin;$env:LOCALAPPDATA\winlibs\mingw64\bin;$env:Path"

Write-Host "=====================================================" -ForegroundColor Cyan
Write-Host "  Morozov Studio v$Version - Single-File Setup Builder" -ForegroundColor Cyan
Write-Host "=====================================================" -ForegroundColor Cyan

if (-not $SkipBuild) {
    Write-Host "[1/4] Building release binaries (morozov_studio & morozov-setup)..."
    Push-Location $RustDir
    try {
        cargo build --release --bin morozov_studio --bin morozov-setup
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
    Copy-Item (Join-Path $RustDir "target\release\morozov_studio.exe") (Join-Path $Root "Morozov Studio.exe") -Force
}

$StubExe = Join-Path $RustDir "target\release\morozov-setup.exe"
$AppExe = Join-Path $Root "Morozov Studio.exe"
$IconFile = Join-Path $Root "frontend\favicon.ico"
$FFmpegExe = Join-Path $BinFFmpeg "ffmpeg.exe"
$FFprobeExe = Join-Path $BinFFmpeg "ffprobe.exe"

if (-not (Test-Path $StubExe)) { throw "Missing setup stub: $StubExe" }
if (-not (Test-Path $AppExe)) { throw "Missing app exe: $AppExe" }
if (-not (Test-Path $IconFile)) { throw "Missing icon: $IconFile" }

Write-Host "[2/4] Verifying bundled FFmpeg..."
if (-not (Test-Path $FFmpegExe) -or -not (Test-Path $FFprobeExe)) {
    $parts = Get-ChildItem (Join-Path $VendorFFmpeg "ffmpeg-win64.zip.part*") | Sort-Object Name
    if (-not $parts) {
        throw "FFmpeg not found in $BinFFmpeg and no archive parts in $VendorFFmpeg"
    }
    New-Item -ItemType Directory -Force -Path $BinFFmpeg | Out-Null
    $tmpZip = Join-Path $env:TEMP ("mrz_ffmpeg_" + [System.Guid]::NewGuid().ToString("N") + ".zip")
    Write-Host "  Assembling FFmpeg from $($parts.Count) vendor parts..."
    $outStream = [System.IO.File]::Create($tmpZip)
    try {
        foreach ($pt in $parts) {
            $inStream = [System.IO.File]::OpenRead($pt.FullName)
            try { $inStream.CopyTo($outStream) } finally { $inStream.Dispose() }
        }
    } finally {
        $outStream.Dispose()
    }
    try {
        Expand-Archive -Path $tmpZip -DestinationPath $BinFFmpeg -Force
    } finally {
        Remove-Item $tmpZip -Force -ErrorAction SilentlyContinue
    }
}
if (-not (Test-Path $FFmpegExe) -or -not (Test-Path $FFprobeExe)) {
    throw "Failed to locate ffmpeg.exe / ffprobe.exe in $BinFFmpeg"
}

Write-Host "[3/4] Packing single-file compressed payload..."
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
$PayloadZip = Join-Path $DistDir "_payload.zip"
if (Test-Path $PayloadZip) { Remove-Item $PayloadZip -Force }

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$zipArch = [System.IO.Compression.ZipFile]::Open($PayloadZip, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    $items = @(
        @{ Path = $AppExe;     Entry = "Morozov Studio.exe" },
        @{ Path = $IconFile;   Entry = "frontend/favicon.ico" },
        @{ Path = $FFmpegExe;  Entry = "bin/ffmpeg/ffmpeg.exe" },
        @{ Path = $FFprobeExe; Entry = "bin/ffmpeg/ffprobe.exe" }
    )
    foreach ($it in $items) {
        Write-Host ("  + " + $it.Entry)
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zipArch,
            $it.Path,
            $it.Entry,
            [System.IO.Compression.CompressionLevel]::Optimal
        ) | Out-Null
    }
} finally {
    $zipArch.Dispose()
}

Write-Host "[4/4] Assembling self-extracting installer..."
$OutSetup = Join-Path $DistDir "MorozovStudio-Setup-$Version.exe"
if (Test-Path $OutSetup) { Remove-Item $OutSetup -Force }

$stubLen = [uint64](Get-Item $StubExe).Length
$zipLen = [uint64](Get-Item $PayloadZip).Length
$magicBytes = [System.Text.Encoding]::ASCII.GetBytes("MRZSFX01")

$outFs = [System.IO.File]::Create($OutSetup)
try {
    foreach ($partPath in @($StubExe, $PayloadZip)) {
        $inFs = [System.IO.File]::OpenRead($partPath)
        try {
            $inFs.CopyTo($outFs, 1048576)
        } finally {
            $inFs.Dispose()
        }
    }
    $outFs.Write([System.BitConverter]::GetBytes($stubLen), 0, 8)
    $outFs.Write([System.BitConverter]::GetBytes($zipLen), 0, 8)
    $outFs.Write($magicBytes, 0, 8)
} finally {
    $outFs.Dispose()
    Remove-Item $PayloadZip -Force -ErrorAction SilentlyContinue
}

$finalInfo = Get-Item $OutSetup
$sizeMB = [math]::Round($finalInfo.Length / 1MB, 2)
$sha = (Get-FileHash $OutSetup -Algorithm SHA256).Hash

Write-Host ""
Write-Host "[OK] Single-file installer ready:" -ForegroundColor Green
Write-Host "     Path   : $($finalInfo.FullName)"
Write-Host "     Size   : $sizeMB MB"
Write-Host "     SHA256 : $sha"

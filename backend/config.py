"""Application paths and binary discovery for ShortCut Studio."""

from __future__ import annotations

import os
import shutil
from pathlib import Path

BASE_DIR = Path(__file__).resolve().parent.parent
UPLOADS_DIR = BASE_DIR / "uploads"
WORK_DIR = BASE_DIR / "work"
OUTPUT_DIR = BASE_DIR / "output"
FRONTEND_DIR = BASE_DIR / "frontend"

ALLOWED_VIDEO_EXTENSIONS = {".mp4", ".mov", ".mkv", ".webm"}
ALLOWED_AUDIO_EXTENSIONS = {".mp3", ".wav", ".m4a", ".aac", ".ogg"}


def ensure_dirs() -> None:
    """Create required runtime directories if they do not exist."""
    for directory in (UPLOADS_DIR, WORK_DIR, OUTPUT_DIR):
        directory.mkdir(parents=True, exist_ok=True)


def _candidate_bin_dirs() -> list[Path]:
    """Build candidate directories where FFmpeg binaries may reside on Windows."""
    dirs: list[Path] = []
    local_app_data = os.environ.get("LOCALAPPDATA", "")
    if local_app_data:
        local_path = Path(local_app_data)
        winget_links = local_path / "Microsoft" / "WinGet" / "Links"
        if winget_links.is_dir():
            dirs.append(winget_links)
        winget_pkgs = local_path / "Microsoft" / "WinGet" / "Packages"
        if winget_pkgs.is_dir():
            for pkg_dir in winget_pkgs.glob("Gyan.FFmpeg*"):
                for bin_dir in pkg_dir.rglob("bin"):
                    if bin_dir.is_dir():
                        dirs.append(bin_dir)
    for static_dir in (
        Path("C:/ffmpeg/bin"),
        Path("C:/Program Files/ffmpeg/bin"),
        Path("C:/ProgramData/chocolatey/bin"),
    ):
        if static_dir.is_dir():
            dirs.append(static_dir)
    return dirs


def _find_binary(name: str) -> str:
    """Locate an executable in bundled bin/ffmpeg, PATH, or common Windows folders."""
    exe_name = f"{name}.exe" if os.name == "nt" and not name.endswith(".exe") else name
    bundled = BASE_DIR / "bin" / "ffmpeg" / exe_name
    if bundled.is_file():
        return str(bundled)

    found = shutil.which(name)
    if found:
        return found

    for directory in _candidate_bin_dirs():
        candidate = directory / exe_name
        if candidate.is_file():
            return str(candidate)

    raise FileNotFoundError(
        f"Executable '{name}' was not found in bundled bin/ffmpeg, PATH, or standard FFmpeg folders. "
        "Please run install.bat to unpack bundled FFmpeg."
    )


def find_ffmpeg() -> str:
    """Return full path to ffmpeg executable."""
    return _find_binary("ffmpeg")


def find_ffprobe() -> str:
    """Return full path to ffprobe executable."""
    return _find_binary("ffprobe")


ensure_dirs()

"""Unpack bundled FFmpeg & FFprobe from vendor/ffmpeg/*.part* into bin/ffmpeg/."""

from __future__ import annotations

import os
import subprocess
import sys
import zipfile
from pathlib import Path

BASE_DIR = Path(__file__).resolve().parent.parent
VENDOR_DIR = BASE_DIR / "vendor" / "ffmpeg"
BIN_DIR = BASE_DIR / "bin" / "ffmpeg"


def add_to_user_path(target_dir: Path) -> None:
    """Safely append target_dir to Windows User PATH without duplicates or truncation."""
    if os.name != "nt":
        return
    target_str = str(target_dir.resolve())
    ps_cmd = (
        f"$t = '{target_str}'; "
        "$cur = [Environment]::GetEnvironmentVariable('Path', 'User'); "
        "if (-not $cur) { $cur = '' }; "
        "$parts = $cur -split ';' | Where-Object { $_ -ne '' }; "
        "if ($parts -notcontains $t) { "
        "  $next = ($parts + $t) -join ';'; "
        "  [Environment]::SetEnvironmentVariable('Path', $next, 'User'); "
        "  Write-Output 'ADDED_TO_PATH' "
        "} else { Write-Output 'ALREADY_IN_PATH' }"
    )
    subprocess.run(["powershell", "-NoProfile", "-Command", ps_cmd], check=False)


def main() -> int:
    ffmpeg_exe = BIN_DIR / "ffmpeg.exe"
    ffprobe_exe = BIN_DIR / "ffprobe.exe"
    if ffmpeg_exe.is_file() and ffprobe_exe.is_file():
        print(f"[OK] Bundled FFmpeg already installed at {BIN_DIR}")
        add_to_user_path(BIN_DIR)
        return 0

    parts = sorted(VENDOR_DIR.glob("ffmpeg-win64.zip.part*"))
    if not parts:
        print(f"[ERROR] Bundled FFmpeg parts not found in {VENDOR_DIR}", file=sys.stderr)
        return 1

    BIN_DIR.mkdir(parents=True, exist_ok=True)
    tmp_zip = BIN_DIR / "_tmp_ffmpeg.zip"
    print(f"[INFO] Assembling {len(parts)} bundled FFmpeg archive parts...")
    with tmp_zip.open("wb") as out_f:
        for part in parts:
            out_f.write(part.read_bytes())

    print(f"[INFO] Extracting FFmpeg & FFprobe into {BIN_DIR}...")
    try:
        with zipfile.ZipFile(tmp_zip, "r") as zf:
            zf.extractall(BIN_DIR)
    finally:
        tmp_zip.unlink(missing_ok=True)

    if not ffmpeg_exe.is_file() or not ffprobe_exe.is_file():
        print("[ERROR] Extraction finished, but ffmpeg.exe/ffprobe.exe are missing!", file=sys.stderr)
        return 1

    add_to_user_path(BIN_DIR)
    print(f"[OK] FFmpeg installed successfully into {BIN_DIR}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

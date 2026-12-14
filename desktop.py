"""Desktop PC application launcher for ShortCut Studio (runs FastAPI + dedicated app window)."""

from __future__ import annotations

import atexit
import os
import shutil
import socket
import subprocess
import sys
import threading
import time
import traceback
import webbrowser
from pathlib import Path

BASE_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE_DIR))

# pythonw.exe has sys.stdout=None and sys.stderr=None on Windows, which crashes uvicorn's formatter/isatty()
if sys.stdout is None or sys.stderr is None:
    _log_path = BASE_DIR / "work" / "app.log"
    _log_path.parent.mkdir(parents=True, exist_ok=True)
    _log_stream = open(_log_path, "w", encoding="utf-8", buffering=1)
    if sys.stdout is None:
        sys.stdout = _log_stream
    if sys.stderr is None:
        sys.stderr = _log_stream

os.environ.setdefault("HF_HUB_DISABLE_XET", "1")
os.environ.setdefault("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")
os.environ.setdefault("HF_HUB_DOWNLOAD_TIMEOUT", "60")


def _find_free_port(preferred: int = 8001) -> int:
    for port in [preferred, *range(8010, 8100)]:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            if s.connect_ex(("127.0.0.1", port)) != 0:
                return port
    return preferred


def _wait_ready(port: int, timeout_sec: float = 20.0) -> bool:
    deadline = time.time() + timeout_sec
    while time.time() < deadline:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            if s.connect_ex(("127.0.0.1", port)) == 0:
                return True
        time.sleep(0.25)
    return False


def _find_app_browser() -> str | None:
    candidates = [
        Path(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
        Path(r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"),
        Path(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
        Path(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
    ]
    for c in candidates:
        if c.is_file():
            return str(c)
    return shutil.which("msedge") or shutil.which("chrome")


def main() -> None:
    import uvicorn
    from backend.main import app, cleanup_uploaded_and_temp_files

    atexit.register(cleanup_uploaded_and_temp_files)

    port = _find_free_port(8001)
    url = f"http://127.0.0.1:{port}"

    config = uvicorn.Config(app, host="127.0.0.1", port=port, log_level="warning")
    server = uvicorn.Server(config)
    srv_thread = threading.Thread(target=server.run, daemon=True)
    srv_thread.start()

    if not _wait_ready(port):
        raise RuntimeError("ShortCut Studio backend failed to start.")

    try:
        # Prefer native pywebview desktop window if installed
        try:
            import webview  # type: ignore

            webview.create_window("ShortCut Studio — AI 9:16 Video Editor", url, width=1440, height=920)
            webview.start()
            return
        except ImportError:
            pass

        # Otherwise launch dedicated Edge/Chrome App Mode window (no tabs/address bar)
        # Use a per-session profile dir so Edge/Chrome never delegates to an existing instance and exits early
        browser_exe = _find_app_browser()
        if browser_exe:
            profile_dir = BASE_DIR / "work" / f"_desktop_profile_{port}"
            profile_dir.mkdir(parents=True, exist_ok=True)
            proc = subprocess.Popen(
                [
                    browser_exe,
                    f"--app={url}",
                    "--window-size=1440,920",
                    f"--user-data-dir={profile_dir}",
                    "--no-first-run",
                    "--no-default-browser-check",
                ]
            )
            proc.wait()
            return

        # Ultimate fallback
        webbrowser.open(url)
        try:
            while srv_thread.is_alive():
                time.sleep(0.5)
        except KeyboardInterrupt:
            pass
    finally:
        server.should_exit = True
        srv_thread.join(timeout=3.0)
        cleanup_uploaded_and_temp_files()


if __name__ == "__main__":
    try:
        main()
    except BaseException:
        err_log = BASE_DIR / "work" / "launcher_error.log"
        err_log.parent.mkdir(parents=True, exist_ok=True)
        err_log.write_text(traceback.format_exc(), encoding="utf-8")
        raise

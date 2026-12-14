"""FastAPI application and SSE background job orchestration for ShortCut Studio."""

from __future__ import annotations

import asyncio
from contextlib import asynccontextmanager
import json
import logging
import os
import shutil
import threading
import time
import uuid
from pathlib import Path
from typing import Any
from urllib.parse import quote

from fastapi import FastAPI, File, HTTPException, UploadFile
from fastapi.responses import FileResponse, HTMLResponse, StreamingResponse
from fastapi.staticfiles import StaticFiles

from .analyzer import analyze_clip_hook_and_retention
from .config import (
    ALLOWED_AUDIO_EXTENSIONS,
    ALLOWED_VIDEO_EXTENSIONS,
    FRONTEND_DIR,
    OUTPUT_DIR,
    UPLOADS_DIR,
    WORK_DIR,
    find_ffmpeg,
    find_ffprobe,
)
from .highlights import find_highlights
from .models import (
    AnalyzeRequest,
    HookAnalyzeRequest,
    LocalPathRequest,
    RenderRequest,
    StreamerPreviewRequest,
    TranscribeRequest,
)
from .renderer import probe_video, render_clip, render_trailer
from .sfx import SFX_CATALOG, detect_music_beats, ensure_sfx_file, extract_waveform_peaks
from .tracker import compute_streamer_switch_intervals
from .transcriber import is_cuda_available, transcribe_video

logging.basicConfig(level=logging.INFO, format="%(asctime)s [%(levelname)s] %(name)s: %(message)s")
logger = logging.getLogger(__name__)

_PROJECTS: dict[str, dict[str, Any]] = {}
_JOBS: dict[str, dict[str, Any]] = {}
_JOB_LOCK = threading.Lock()
_PRESERVED_WORK_DIRS = {"_desktop_app_profile", "_sfx_library"}


def _dir_size_bytes(path: Path) -> int:
    if path.is_file():
        try:
            return path.stat().st_size
        except OSError:
            return 0
    total = 0
    for root, _dirs, files in os.walk(path):
        for fname in files:
            try:
                total += (Path(root) / fname).stat().st_size
            except OSError:
                pass
    return total


def _remove_entry_with_retry(entry: Path) -> bool:
    for attempt in range(3):
        try:
            if entry.is_dir() and not entry.is_symlink():
                shutil.rmtree(entry, ignore_errors=False)
            else:
                entry.unlink(missing_ok=True)
            return True
        except PermissionError:
            if attempt < 2:
                time.sleep(0.15)
        except OSError:
            if attempt < 2:
                time.sleep(0.15)
    # Final best-effort cleanup on Windows handle edge cases
    try:
        if entry.is_dir() and not entry.is_symlink():
            shutil.rmtree(entry, ignore_errors=True)
        else:
            entry.unlink(missing_ok=True)
    except OSError:
        pass
    return not entry.exists()


def cleanup_uploaded_and_temp_files() -> dict[str, Any]:
    """Delete uploaded source videos in uploads/ and temp job files in work/ (preserving output/ and shared caches)."""
    deleted_items = 0
    freed_bytes = 0

    if UPLOADS_DIR.is_dir():
        for entry in list(UPLOADS_DIR.iterdir()):
            if entry.name == ".gitkeep":
                continue
            size = _dir_size_bytes(entry)
            if _remove_entry_with_retry(entry):
                deleted_items += 1
                freed_bytes += size

    if WORK_DIR.is_dir():
        for entry in list(WORK_DIR.iterdir()):
            if entry.name in _PRESERVED_WORK_DIRS or entry.name == ".gitkeep":
                continue
            size = _dir_size_bytes(entry)
            if _remove_entry_with_retry(entry):
                deleted_items += 1
                freed_bytes += size

    freed_mb = round(freed_bytes / (1024 * 1024), 2)
    if deleted_items > 0:
        logger.info("Auto-cleanup freed %.2f MB across %d items.", freed_mb, deleted_items)
    return {"deleted_items": deleted_items, "freed_mb": freed_mb}


@asynccontextmanager
async def lifespan(_app: FastAPI):
    cleanup_uploaded_and_temp_files()
    try:
        yield
    finally:
        cleanup_uploaded_and_temp_files()
        _PROJECTS.clear()


app = FastAPI(title="ShortCut Studio", version="1.0.0", lifespan=lifespan)
if FRONTEND_DIR.is_dir():
    app.mount("/static", StaticFiles(directory=str(FRONTEND_DIR)), name="static")


def _update_job(
    job_id: str,
    *,
    status: str | None = None,
    stage: str | None = None,
    progress: float | None = None,
    message: str | None = None,
    result: Any = None,
    error: str | None = None,
) -> None:
    """Thread-safe job progress update."""
    with _JOB_LOCK:
        job = _JOBS.get(job_id)
        if not job:
            return
        if status is not None:
            job["status"] = status
        if stage is not None:
            job["stage"] = stage
        if progress is not None:
            job["progress"] = round(float(progress), 1)
        if message is not None:
            job["message"] = message
        if result is not None:
            job["result"] = result
        if error is not None:
            job["error"] = error
        job["seq"] += 1


def _get_job_snapshot(job_id: str) -> dict[str, Any]:
    with _JOB_LOCK:
        job = _JOBS.get(job_id)
        if not job:
            raise HTTPException(status_code=404, detail="Задача не найдена")
        return dict(job)


@app.get("/", response_class=HTMLResponse)
def serve_index() -> HTMLResponse:
    """Serve main frontend SPA."""
    index_file = FRONTEND_DIR / "index.html"
    if not index_file.is_file():
        return HTMLResponse("<h1>ShortCut Studio frontend not found</h1>", status_code=404)
    return HTMLResponse(index_file.read_text(encoding="utf-8"))


@app.get("/api/health")
def health_check() -> dict[str, Any]:
    """Check FFmpeg, FFprobe, and CUDA readiness."""
    ffmpeg_ok = False
    ffprobe_ok = False
    ffmpeg_path = None
    try:
        ffmpeg_path = find_ffmpeg()
        ffmpeg_ok = True
    except FileNotFoundError:
        pass
    try:
        find_ffprobe()
        ffprobe_ok = True
    except FileNotFoundError:
        pass

    return {
        "status": "ok" if (ffmpeg_ok and ffprobe_ok) else "missing_ffmpeg",
        "ffmpeg_ok": ffmpeg_ok,
        "ffprobe_ok": ffprobe_ok,
        "ffmpeg_path": ffmpeg_path,
        "cuda_available": is_cuda_available(),
        "models": ["small", "medium", "large-v3"],
        "output_dir": str(OUTPUT_DIR),
    }


@app.post("/api/upload")
async def upload_video(file: UploadFile = File(...)) -> dict[str, Any]:
    """Upload source video and probe its technical metadata."""
    filename = Path(file.filename or "video.mp4").name
    ext = Path(filename).suffix.lower()
    if ext not in ALLOWED_VIDEO_EXTENSIONS:
        raise HTTPException(
            status_code=400,
            detail=f"Неподдерживаемый формат '{ext}'. Разрешены: {', '.join(sorted(ALLOWED_VIDEO_EXTENSIONS))}",
        )

    project_id = uuid.uuid4().hex[:12]
    proj_dir = UPLOADS_DIR / project_id
    proj_dir.mkdir(parents=True, exist_ok=True)
    dest_path = proj_dir / filename

    try:
        with dest_path.open("wb") as out_f:
            while chunk := await file.read(1024 * 1024):
                out_f.write(chunk)
    except OSError as exc:
        shutil.rmtree(proj_dir, ignore_errors=True)
        free_gb = round(shutil.disk_usage(UPLOADS_DIR).free / (1024 ** 3), 2)
        if getattr(exc, "errno", None) == 28:
            raise HTTPException(
                status_code=507,
                detail=(
                    f"Недостаточно места на диске (свободно {free_gb} ГБ). "
                    "Для больших видео используйте кнопку «Открыть с ПК без копирования»."
                ),
            ) from exc
        raise HTTPException(status_code=500, detail=f"Ошибка записи файла: {exc}") from exc

    try:
        meta = probe_video(str(dest_path))
    except Exception as exc:
        shutil.rmtree(proj_dir, ignore_errors=True)
        raise HTTPException(status_code=400, detail=f"Ошибка чтения видео: {exc}") from exc

    project = {
        "project_id": project_id,
        "filename": filename,
        "video_path": str(dest_path),
        "media_url": f"/api/media/{project_id}",
        **meta,
    }
    _PROJECTS[project_id] = project
    return project


def _register_local_video(file_path: Path) -> dict[str, Any]:
    """Register an existing local video file into _PROJECTS without copying."""
    if not file_path.is_file():
        raise HTTPException(status_code=404, detail=f"Файл не найден: {file_path}")
    ext = file_path.suffix.lower()
    if ext not in ALLOWED_VIDEO_EXTENSIONS:
        raise HTTPException(
            status_code=400,
            detail=f"Неподдерживаемый формат '{ext}'. Разрешены: {', '.join(sorted(ALLOWED_VIDEO_EXTENSIONS))}",
        )
    try:
        meta = probe_video(str(file_path))
    except Exception as exc:
        raise HTTPException(status_code=400, detail=f"Ошибка чтения видео: {exc}") from exc

    project_id = uuid.uuid4().hex[:12]
    project = {
        "project_id": project_id,
        "filename": file_path.name,
        "video_path": str(file_path),
        "media_url": f"/api/media/{project_id}",
        **meta,
    }
    _PROJECTS[project_id] = project
    return project


@app.post("/api/open-local")
def open_local_video(req: LocalPathRequest) -> dict[str, Any]:
    """Open an existing video file by local disk path without copying."""
    raw = req.path.strip().strip('"').strip("'")
    if not raw:
        raise HTTPException(status_code=400, detail="Укажите путь к видеофайлу")
    return _register_local_video(Path(raw))


@app.post("/api/pick-local")
def pick_local_video() -> dict[str, Any]:
    """Open native Windows file picker dialog and load selected video without copying."""
    import subprocess

    ps_script = (
        "Add-Type -AssemblyName System.Windows.Forms; "
        "$f = New-Object System.Windows.Forms.Form; $f.TopMost = $true; "
        "$d = New-Object System.Windows.Forms.OpenFileDialog; "
        "$d.Filter = 'Video Files|*.mp4;*.mov;*.mkv;*.webm|All Files|*.*'; "
        "$d.Title = 'Выберите видео для ShortCut Studio (без копирования)'; "
        "if ($d.ShowDialog($f) -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }"
    )
    proc = subprocess.run(
        ["powershell", "-NoProfile", "-STA", "-Command", ps_script],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    selected = (proc.stdout or "").strip()
    if not selected:
        raise HTTPException(status_code=400, detail="Файл не выбран")
    return _register_local_video(Path(selected))


@app.get("/api/media/{project_id}")
def stream_media(project_id: str) -> FileResponse:
    """Serve uploaded video with range request support for HTML5 seeking."""
    proj = _PROJECTS.get(project_id)
    if not proj:
        raise HTTPException(status_code=404, detail="Проект не найден")
    path = Path(proj["video_path"])
    if not path.is_file():
        raise HTTPException(status_code=404, detail="Видеофайл не найден")
    return FileResponse(str(path), filename=proj["filename"])


@app.post("/api/upload-music")
async def upload_music(file: UploadFile = File(...)) -> dict[str, str]:
    """Upload optional background music track."""
    filename = Path(file.filename or "music.mp3").name
    ext = Path(filename).suffix.lower()
    if ext not in ALLOWED_AUDIO_EXTENSIONS:
        raise HTTPException(
            status_code=400,
            detail=f"Неподдерживаемый аудиоформат '{ext}'. Разрешены: .mp3, .wav, .m4a, .aac, .ogg",
        )

    music_id = uuid.uuid4().hex[:12]
    music_dir = UPLOADS_DIR / "music" / music_id
    music_dir.mkdir(parents=True, exist_ok=True)
    dest_path = music_dir / filename

    with dest_path.open("wb") as out_f:
        while chunk := await file.read(512 * 1024):
            out_f.write(chunk)

    return {"music_id": music_id, "filename": filename}


@app.post("/api/upload-lut")
async def upload_lut(file: UploadFile = File(...)) -> dict[str, str]:
    """Upload a .cube 3D LUT file for Lumetri color grading."""
    filename = Path(file.filename or "look.cube").name
    if Path(filename).suffix.lower() != ".cube":
        raise HTTPException(status_code=400, detail="Поддерживаются только LUT-файлы формата .cube")

    lut_id = uuid.uuid4().hex[:12]
    lut_dir = UPLOADS_DIR / "luts" / lut_id
    lut_dir.mkdir(parents=True, exist_ok=True)
    dest_path = lut_dir / filename
    with dest_path.open("wb") as out_f:
        while chunk := await file.read(256 * 1024):
            out_f.write(chunk)
    return {"lut_id": lut_id, "filename": filename}


@app.get("/api/projects/{project_id}/waveform")
def get_project_waveform(project_id: str, bins: int = 500) -> dict[str, Any]:
    """Extract and cache normalized waveform envelope peaks for timeline visualization."""
    proj = _PROJECTS.get(project_id)
    if not proj:
        raise HTTPException(status_code=404, detail="Проект не найден")
    cached = proj.get("waveform")
    if cached and len(cached) == bins:
        return {"peaks": cached, "duration": proj["duration"]}
    peaks = extract_waveform_peaks(proj["video_path"], float(proj["duration"]), num_bins=bins)
    proj["waveform"] = peaks
    return {"peaks": peaks, "duration": proj["duration"]}


@app.post("/api/analyze-hook")
def analyze_hook_endpoint(req: HookAnalyzeRequest) -> dict[str, Any]:
    """Run deep offline Hook & Retention analysis for the selected clip interval."""
    proj = _PROJECTS.get(req.project_id)
    if not proj:
        raise HTTPException(status_code=404, detail="Проект не найден")
    return analyze_clip_hook_and_retention(
        proj["video_path"],
        clip_start=req.clip_start,
        clip_end=req.clip_end,
        words=req.words,
        banner_text=req.banner_text,
    )


@app.post("/api/preview-streamer-switches")
def preview_streamer_switches(req: StreamerPreviewRequest) -> dict[str, Any]:
    """Detect intervals where main video pauses and host speaks on webcam."""
    proj = _PROJECTS.get(req.project_id)
    if not proj:
        raise HTTPException(status_code=404, detail="Проект не найден")
    intervals = compute_streamer_switch_intervals(
        proj["video_path"],
        clip_start=req.clip_start,
        clip_end=req.clip_end,
        webcam_rect=req.streamer.webcam_rect,
        content_rect=req.streamer.content_rect,
        pause_sensitivity=req.streamer.pause_sensitivity,
    )
    return {
        "intervals": [[s, e] for s, e in intervals],
        "count": len(intervals),
    }


@app.get("/api/sfx")
def list_sfx_catalog() -> dict[str, Any]:
    """Return available offline viral SFX items."""
    return {
        "items": [
            {"id": key, "label": label, "preview_url": f"/api/sfx/{key}"}
            for key, label in SFX_CATALOG.items()
        ]
    }


@app.get("/api/sfx/{name}")
def get_sfx_audio(name: str) -> FileResponse:
    """Serve synthesized offline SFX WAV for browser preview."""
    try:
        wav_path = ensure_sfx_file(name)
    except ValueError as exc:
        raise HTTPException(status_code=404, detail=str(exc)) from exc
    return FileResponse(str(wav_path), media_type="audio/wav", filename=f"{name}.wav")


@app.get("/api/music/{music_id}/beats")
def get_music_beats(music_id: str) -> dict[str, Any]:
    """Detect beat timestamps in an uploaded background music track."""
    music_dir = UPLOADS_DIR / "music" / music_id
    if not music_dir.is_dir():
        raise HTTPException(status_code=404, detail="Музыкальный трек не найден")
    files = [p for p in music_dir.iterdir() if p.is_file()]
    if not files:
        raise HTTPException(status_code=404, detail="Музыкальный файл отсутствует")
    beats = detect_music_beats(str(files[0]))
    return {"music_id": music_id, "beats": beats}


@app.post("/api/analyze")
def start_analyze(req: AnalyzeRequest) -> dict[str, str]:
    """Start background Whisper transcription + highlight extraction job."""
    proj = _PROJECTS.get(req.project_id)
    if not proj:
        raise HTTPException(status_code=404, detail="Проект не найден")

    job_id = uuid.uuid4().hex[:12]
    with _JOB_LOCK:
        _JOBS[job_id] = {
            "job_id": job_id,
            "type": "analyze",
            "status": "running",
            "stage": "transcribing" if req.enable_subtitles else "highlights",
            "progress": 0.0 if req.enable_subtitles else 25.0,
            "message": (
                "Подготовка к транскрибации..."
                if req.enable_subtitles
                else "Поиск лучших моментов без плагина субтитров..."
            ),
            "result": None,
            "error": None,
            "seq": 0,
        }

    def _worker() -> None:
        try:
            job_work_dir = WORK_DIR / job_id

            if req.enable_subtitles:
                def on_transcribe_progress(pct: float, msg: str) -> None:
                    _update_job(
                        job_id,
                        stage="transcribing",
                        progress=pct * 0.72,
                        message=msg,
                    )

                tr_res = transcribe_video(
                    proj["video_path"],
                    work_dir=job_work_dir,
                    model_size=req.model_size,
                    language=req.language,
                    progress_cb=on_transcribe_progress,
                )
            else:
                tr_res = {"words": [], "language": "none", "device_used": "disabled"}

            _update_job(
                job_id,
                stage="highlights",
                progress=78.0,
                message="Поиск лучших моментов (анализ аудио-всплесков и динамики)...",
            )

            clips = find_highlights(
                proj["video_path"],
                words=tr_res["words"],
                duration=float(proj["duration"]),
                preset=req.preset,
                llm=req.llm,
            )

            _update_job(
                job_id,
                status="done",
                stage="done",
                progress=100.0,
                message=f"Готово! Найдено клипов: {len(clips)}",
                result={
                    "project_id": req.project_id,
                    "subtitles_enabled": req.enable_subtitles,
                    "language": tr_res["language"],
                    "device_used": tr_res["device_used"],
                    "words": [w.model_dump() for w in tr_res["words"]],
                    "clips": [c.model_dump() for c in clips],
                },
            )
        except Exception as exc:
            logger.exception("Analyze job %s failed", job_id)
            _update_job(
                job_id,
                status="error",
                stage="error",
                message=f"Ошибка анализа: {exc}",
                error=str(exc),
            )

    threading.Thread(target=_worker, daemon=True).start()
    return {"job_id": job_id}


@app.post("/api/transcribe")
def start_transcribe_only(req: TranscribeRequest) -> dict[str, str]:
    """Run Whisper transcription separately when user enables subtitles inside Studio."""
    proj = _PROJECTS.get(req.project_id)
    if not proj:
        raise HTTPException(status_code=404, detail="Проект не найден")

    job_id = uuid.uuid4().hex[:12]
    with _JOB_LOCK:
        _JOBS[job_id] = {
            "job_id": job_id,
            "type": "transcribe",
            "status": "running",
            "stage": "transcribing",
            "progress": 0.0,
            "message": "Запуск распознавания речи...",
            "result": None,
            "error": None,
            "seq": 0,
        }

    def _worker() -> None:
        try:
            job_work_dir = WORK_DIR / job_id

            def on_progress(pct: float, msg: str) -> None:
                _update_job(job_id, stage="transcribing", progress=pct, message=msg)

            tr_res = transcribe_video(
                proj["video_path"],
                work_dir=job_work_dir,
                model_size=req.model_size,
                language=req.language,
                progress_cb=on_progress,
            )
            _update_job(
                job_id,
                status="done",
                stage="done",
                progress=100.0,
                message=f"Готово! Распознано слов: {len(tr_res['words'])}",
                result={
                    "words": [w.model_dump() for w in tr_res["words"]],
                    "language": tr_res["language"],
                    "device_used": tr_res["device_used"],
                },
            )
        except Exception as exc:
            logger.exception("Transcribe job %s failed", job_id)
            _update_job(
                job_id,
                status="error",
                stage="error",
                message=f"Ошибка распознавания: {exc}",
                error=str(exc),
            )

    threading.Thread(target=_worker, daemon=True).start()
    return {"job_id": job_id}


@app.post("/api/render")
def start_render(req: RenderRequest) -> dict[str, str]:
    """Start background FFmpeg rendering job for selected clips."""
    proj = _PROJECTS.get(req.project_id)
    if not proj:
        raise HTTPException(status_code=404, detail="Проект не найден")

    selected_clips = [c for c in req.clips if c.selected]
    if not selected_clips:
        raise HTTPException(status_code=400, detail="Выберите хотя бы один клип для рендера")

    job_id = uuid.uuid4().hex[:12]
    with _JOB_LOCK:
        _JOBS[job_id] = {
            "job_id": job_id,
            "type": "render",
            "status": "running",
            "stage": "rendering",
            "progress": 0.0,
            "message": f"Запуск рендера ({len(selected_clips)} клип(ов))...",
            "result": None,
            "error": None,
            "seq": 0,
        }

    def _worker() -> None:
        try:
            if req.trailer.merge_clips:
                def on_trailer_progress(pct: float, msg: str) -> None:
                    _update_job(job_id, stage="rendering", progress=pct, message=msg)

                trailer_info = render_trailer(
                    job_id=job_id,
                    clips=selected_clips,
                    video_path=proj["video_path"],
                    meta=proj,
                    req=req,
                    progress_cb=on_trailer_progress,
                )
                _update_job(
                    job_id,
                    status="done",
                    stage="done",
                    progress=100.0,
                    message=f"AAA-трейлер готов: {trailer_info['filename']}",
                    result={"outputs": [trailer_info]},
                )
                return

            outputs: list[dict] = []
            total = len(selected_clips)
            for idx, clip in enumerate(selected_clips, start=1):
                base_pct = ((idx - 1) / total) * 100.0
                span_pct = 100.0 / total

                def on_clip_progress(pct: float, msg: str, b=base_pct, s=span_pct) -> None:
                    _update_job(
                        job_id,
                        stage="rendering",
                        progress=b + (pct / 100.0) * s,
                        message=f"[{idx}/{total}] {msg}",
                    )

                out_info = render_clip(
                    job_id=job_id,
                    clip_idx=idx,
                    clip=clip,
                    video_path=proj["video_path"],
                    meta=proj,
                    req=req,
                    progress_cb=on_clip_progress,
                )
                outputs.append(out_info)

            _update_job(
                job_id,
                status="done",
                stage="done",
                progress=100.0,
                message=f"Рендер завершён! Создано клипов: {len(outputs)}",
                result={"outputs": outputs},
            )
        except Exception as exc:
            logger.exception("Render job %s failed", job_id)
            _update_job(
                job_id,
                status="error",
                stage="error",
                message=f"Ошибка рендера: {exc}",
                error=str(exc),
            )

    threading.Thread(target=_worker, daemon=True).start()
    return {"job_id": job_id}


@app.get("/api/jobs/{job_id}")
def get_job(job_id: str) -> dict[str, Any]:
    """Fetch JSON snapshot of a background job."""
    return _get_job_snapshot(job_id)


@app.get("/api/jobs/{job_id}/events")
async def stream_job_events(job_id: str) -> StreamingResponse:
    """Stream real-time SSE job progress updates."""
    _get_job_snapshot(job_id)

    async def event_generator():
        last_seq = -1
        idle_ticks = 0
        while True:
            snap = _get_job_snapshot(job_id)
            if snap["seq"] != last_seq:
                last_seq = snap["seq"]
                idle_ticks = 0
                payload = json.dumps(snap, ensure_ascii=False)
                yield f"data: {payload}\n\n"
            else:
                idle_ticks += 1
                if idle_ticks >= 40:
                    idle_ticks = 0
                    yield ": keepalive\n\n"
            if snap["status"] in ("done", "error"):
                break
            await asyncio.sleep(0.25)

    return StreamingResponse(
        event_generator(),
        media_type="text/event-stream",
        headers={"Cache-Control": "no-cache", "X-Accel-Buffering": "no"},
    )


@app.get("/api/outputs")
def list_outputs() -> dict[str, Any]:
    """List generated MP4 clips inside output/."""
    OUTPUT_DIR.mkdir(parents=True, exist_ok=True)
    items = []
    for p in sorted(OUTPUT_DIR.glob("*.mp4"), key=lambda x: x.stat().st_mtime, reverse=True):
        stat = p.stat()
        items.append(
            {
                "filename": p.name,
                "size_mb": round(stat.st_size / (1024 * 1024), 2),
                "download_url": f"/api/download/{quote(p.name)}",
            }
        )
    return {"output_dir": str(OUTPUT_DIR), "files": items}


@app.get("/api/download/{filename}")
def download_output(filename: str) -> FileResponse:
    """Download a rendered MP4 clip from output/."""
    safe_name = Path(filename).name
    target = (OUTPUT_DIR / safe_name).resolve()
    if not target.is_file() or target.parent != OUTPUT_DIR.resolve():
        raise HTTPException(status_code=404, detail="Файл не найден")
    return FileResponse(str(target), media_type="video/mp4", filename=safe_name)


@app.post("/api/open-output")
def open_output_folder() -> dict[str, str]:
    """Open the output/ folder in Windows Explorer."""
    import subprocess

    OUTPUT_DIR.mkdir(parents=True, exist_ok=True)
    if os.name == "nt":
        try:
            subprocess.Popen(["explorer.exe", str(OUTPUT_DIR.resolve())])
        except Exception:
            os.startfile(str(OUTPUT_DIR))
    return {"status": "opened", "path": str(OUTPUT_DIR.resolve())}


@app.post("/api/cleanup-temp")
def cleanup_temp_endpoint() -> dict[str, Any]:
    """Cleanup uploaded source videos and temp work folders while preserving output/."""
    res = cleanup_uploaded_and_temp_files()
    _PROJECTS.clear()
    return {"status": "cleaned", **res}

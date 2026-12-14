"""Speech-to-text transcription with word-level timestamps using faster-whisper."""

from __future__ import annotations

import logging
import os
import subprocess
import threading
import wave
from pathlib import Path
from typing import Callable, Optional

os.environ.setdefault("HF_HUB_DISABLE_XET", "1")
os.environ.setdefault("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")
os.environ.setdefault("HF_HUB_DOWNLOAD_TIMEOUT", "60")

import ctranslate2
import numpy as np
from faster_whisper import WhisperModel

from .config import find_ffmpeg
from .models import WordItem

logger = logging.getLogger(__name__)

_MODEL_LOCK = threading.Lock()
_MODEL_CACHE: dict[tuple[str, str, str], WhisperModel] = {}


def is_cuda_available() -> bool:
    """Return True if CTranslate2 sees at least one CUDA device."""
    try:
        return ctranslate2.get_cuda_device_count() > 0
    except Exception:
        return False


def _get_model(model_size: str, device: str, compute_type: str) -> WhisperModel:
    """Load or return a cached WhisperModel for (model_size, device, compute_type), preferring local offline cache first."""
    key = (model_size, device, compute_type)
    with _MODEL_LOCK:
        if key not in _MODEL_CACHE:
            logger.info("Loading Whisper model %s on %s (%s)", model_size, device, compute_type)
            try:
                _MODEL_CACHE[key] = WhisperModel(
                    model_size,
                    device=device,
                    compute_type=compute_type,
                    local_files_only=True,
                )
            except Exception as local_exc:
                logger.info("Local cache miss for Whisper %s (%s); trying download...", model_size, local_exc)
                try:
                    _MODEL_CACHE[key] = WhisperModel(
                        model_size,
                        device=device,
                        compute_type=compute_type,
                        local_files_only=False,
                    )
                except Exception as net_exc:
                    raise RuntimeError(
                        f"Модель Whisper '{model_size}' не найдена в локальном кэше и недоступна без интернета. "
                        "Для работы полностью офлайн отключите опцию субтитров или загрузите модель один раз при наличии сети."
                    ) from net_exc
        return _MODEL_CACHE[key]


def _extract_wav_16k(video_path: str, wav_path: Path) -> None:
    """Extract 16kHz mono PCM WAV from video for reliable Whisper decoding."""
    ffmpeg = find_ffmpeg()
    cmd = [
        ffmpeg,
        "-y",
        "-i",
        video_path,
        "-vn",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-c:a",
        "pcm_s16le",
        str(wav_path),
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if proc.returncode != 0:
        raise RuntimeError(f"FFmpeg audio extraction failed: {proc.stderr[-600:]}")


def _load_wav_float32(wav_path: Path) -> np.ndarray:
    """Read 16kHz mono PCM WAV into float32 numpy array, bypassing PyAV decode_audio."""
    with wave.open(str(wav_path), "rb") as wf:
        frames = wf.readframes(wf.getnframes())
    if not frames:
        return np.zeros(0, dtype=np.float32)
    return np.frombuffer(frames, dtype=np.int16).astype(np.float32) / 32768.0


def _run_transcribe(
    audio_array: np.ndarray,
    model_size: str,
    language: str,
    device: str,
    compute_type: str,
    progress_cb: Optional[Callable[[float, str], None]] = None,
) -> dict:
    """Execute transcription on a specific device/compute_type."""
    model = _get_model(model_size, device, compute_type)
    lang_arg = None if language == "auto" else language

    segments, info = model.transcribe(
        audio_array,
        language=lang_arg,
        word_timestamps=True,
        vad_filter=True,
        vad_parameters={"min_silence_duration_ms": 400},
    )

    total_duration = max(float(getattr(info, "duration", 0.0) or 0.0), 0.1)
    words: list[WordItem] = []

    for seg in segments:
        if seg.words:
            for w in seg.words:
                text = (w.word or "").strip()
                if not text:
                    continue
                start = max(0.0, float(w.start))
                end = max(start + 0.04, float(w.end))
                words.append(
                    WordItem(
                        start=round(start, 3),
                        end=round(end, 3),
                        word=text,
                    )
                )
        if progress_cb:
            pct = min(100.0, max(0.0, (float(seg.end) / total_duration) * 100.0))
            progress_cb(pct, f"Транскрибация ({device.upper()}): {pct:.0f}%")

    if progress_cb:
        progress_cb(100.0, f"Транскрибация завершена ({device.upper()})")

    return {
        "language": getattr(info, "language", language),
        "duration": total_duration,
        "device_used": device,
        "words": words,
    }


def transcribe_video(
    video_path: str,
    work_dir: Path,
    model_size: str = "small",
    language: str = "auto",
    progress_cb: Optional[Callable[[float, str], None]] = None,
) -> dict:
    """Transcribe video with word timestamps, trying CUDA float16 and falling back to CPU int8."""
    work_dir.mkdir(parents=True, exist_ok=True)
    wav_path = work_dir / "audio_16k.wav"

    if progress_cb:
        progress_cb(2.0, "Извлечение аудиодорожки...")
    _extract_wav_16k(video_path, wav_path)
    audio_array = _load_wav_float32(wav_path)

    if is_cuda_available():
        try:
            if progress_cb:
                progress_cb(5.0, f"Загрузка модели Whisper ({model_size}, CUDA)...")
            return _run_transcribe(
                audio_array,
                model_size=model_size,
                language=language,
                device="cuda",
                compute_type="float16",
                progress_cb=progress_cb,
            )
        except Exception as exc:
            logger.warning("CUDA transcription failed, falling back to CPU int8: %s", exc)
            if progress_cb:
                progress_cb(5.0, "CUDA недоступна (нет cuBLAS/cuDNN), переключение на CPU int8...")

    if progress_cb:
        progress_cb(5.0, f"Загрузка модели Whisper ({model_size}, CPU int8)...")
    return _run_transcribe(
        audio_array,
        model_size=model_size,
        language=language,
        device="cpu",
        compute_type="int8",
        progress_cb=progress_cb,
    )

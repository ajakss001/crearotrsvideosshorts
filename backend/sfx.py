"""Offline procedural viral SFX synthesis, waveform extraction, and beat detection."""

from __future__ import annotations

import subprocess
import wave
from pathlib import Path

import numpy as np

from .config import WORK_DIR, find_ffmpeg

SFX_DIR = WORK_DIR / "_sfx_library"
SFX_CATALOG = {
    "whoosh": "Whoosh (свист перехода)",
    "pop": "Pop (пузырь/текст)",
    "riser": "Riser (нарастание)",
    "boom": "Boom (удар баса)",
    "glitch": "Glitch (цифровой сбой)",
    "shutter": "Shutter (затвор камеры)",
    "braaam": "Braaam (кино-бас Inception)",
    "sub_drop": "Sub-Drop (глубокий дроп)",
    "heartbeat": "Heartbeat (пульс напряжения)",
    "impact_hit": "Impact Hit (удар перехода)",
}


def _write_wav(path: Path, samples: np.ndarray, sr: int = 48000) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    clipped = np.clip(samples, -1.0, 1.0)
    pcm = (clipped * 32767.0).astype(np.int16)
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes(pcm.tobytes())
    return path


def ensure_sfx_file(name: str) -> Path:
    """Return path to an offline synthesized viral SFX WAV file."""
    if name not in SFX_CATALOG:
        raise ValueError(f"Неизвестный SFX: {name}")
    out_path = SFX_DIR / f"{name}.wav"
    if out_path.is_file() and out_path.stat().st_size > 1000:
        return out_path

    sr = 48000
    rng = np.random.default_rng(42)

    if name == "whoosh":
        dur = 0.55
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        noise = rng.normal(0, 1.0, t.size)
        kernel = np.ones(18) / 18.0
        smooth = np.convolve(noise, kernel, mode="same")
        env = np.sin(np.pi * (t / dur)) ** 1.8
        sweep = np.sin(2 * np.pi * (160 + 520 * np.sin(np.pi * t / dur)) * t) * 0.22
        sig = (smooth * 1.9 + sweep) * env * 0.85
    elif name == "pop":
        dur = 0.14
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        freq = 760 * np.exp(-t * 18.0) + 180
        phase = 2 * np.pi * np.cumsum(freq) / sr
        env = np.exp(-t * 28.0) * (1 - np.exp(-t * 400.0))
        sig = np.sin(phase) * env * 0.92
    elif name == "riser":
        dur = 1.4
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        frac = t / dur
        freq = 120 * (6.5 ** frac)
        phase = 2 * np.pi * np.cumsum(freq) / sr
        noise = np.convolve(rng.normal(0, 1.0, t.size), np.ones(10) / 10.0, mode="same")
        env = (frac ** 2.2) * np.clip((dur - t) / 0.04, 0, 1)
        sig = (0.55 * np.sin(phase) + 0.35 * noise) * env * 0.85
    elif name == "boom":
        dur = 0.95
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        freq = 115 * np.exp(-t * 7.5) + 34
        phase = 2 * np.pi * np.cumsum(freq) / sr
        click = rng.normal(0, 1.0, t.size) * np.exp(-t * 55.0) * 0.4
        env = np.exp(-t * 4.2) * (1 - np.exp(-t * 350.0))
        sig = np.tanh((np.sin(phase) * 1.4 + click) * env) * 0.92
    elif name == "glitch":
        dur = 0.28
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        gate = ((np.floor(t * 42) % 2) == 0).astype(np.float32)
        carrier = np.sign(np.sin(2 * np.pi * (420 + 900 * np.sin(2 * np.pi * 24 * t)) * t))
        noise = rng.normal(0, 0.5, t.size)
        env = np.exp(-t * 5.0) * gate
        sig = (0.5 * carrier + 0.4 * noise) * env * 0.72
    elif name == "braaam":
        dur = 2.1
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        f0 = 54.0
        harmonics = (
            1.0 * np.sin(2 * np.pi * f0 * t)
            + 0.72 * np.sin(2 * np.pi * (f0 * 2.005) * t)
            + 0.55 * np.sin(2 * np.pi * (f0 * 3.01) * t)
            + 0.35 * np.sin(2 * np.pi * (f0 * 4.98) * t)
        )
        grit = np.convolve(rng.normal(0, 0.35, t.size), np.ones(12) / 12.0, mode="same")
        env = (1.0 - np.exp(-t * 18.0)) * np.exp(-np.maximum(0.0, t - 0.35) * 1.45)
        sig = np.tanh((harmonics * 0.65 + grit * 0.35) * 1.6) * env * 0.92
    elif name == "sub_drop":
        dur = 1.65
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        freq = 135.0 * np.exp(-t * 4.8) + 32.0
        phase = 2 * np.pi * np.cumsum(freq) / sr
        env = (1.0 - np.exp(-t * 120.0)) * np.exp(-t * 1.85)
        sig = np.tanh(np.sin(phase) * 1.35) * env * 0.94
    elif name == "heartbeat":
        dur = 1.25
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        p1 = np.exp(-((t - 0.14) / 0.055) ** 2) * np.sin(2 * np.pi * 58.0 * t)
        p2 = 0.75 * np.exp(-((t - 0.36) / 0.055) ** 2) * np.sin(2 * np.pi * 50.0 * t)
        sig = np.tanh((p1 + p2) * 1.7) * 0.90
    elif name == "impact_hit":
        dur = 0.75
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        freq = 160.0 * np.exp(-t * 14.0) + 42.0
        phase = 2 * np.pi * np.cumsum(freq) / sr
        crack = rng.normal(0, 1.0, t.size) * np.exp(-t * 48.0) * 0.55
        body = np.sin(phase) * np.exp(-t * 5.2)
        env = 1.0 - np.exp(-t * 500.0)
        sig = np.tanh((body * 1.3 + crack) * env) * 0.92
    else:  # shutter
        dur = 0.22
        t = np.linspace(0, dur, int(sr * dur), endpoint=False)
        n = rng.normal(0, 1.0, t.size)
        c1 = np.exp(-((t - 0.025) / 0.008) ** 2) * (t >= 0.015)
        c2 = np.exp(-((t - 0.085) / 0.010) ** 2) * (t >= 0.075)
        tone = np.sin(2 * np.pi * 1600 * t) * 0.35
        sig = (n * 0.85 + tone) * (c1 + 0.75 * c2) * 0.9

    return _write_wav(out_path, sig, sr=sr)


def extract_waveform_peaks(video_path: str, duration: float, num_bins: int = 500) -> list[float]:
    """Extract normalized [0..1] audio waveform peak envelope via FFmpeg 8kHz mono PCM."""
    ffmpeg = find_ffmpeg()
    num_bins = max(50, min(1500, int(num_bins)))
    cmd = [
        ffmpeg,
        "-i",
        video_path,
        "-vn",
        "-ac",
        "1",
        "-ar",
        "8000",
        "-f",
        "s16le",
        "pipe:1",
    ]
    proc = subprocess.run(cmd, capture_output=True)
    if proc.returncode != 0 or not proc.stdout:
        return [0.0] * num_bins

    samples = np.abs(np.frombuffer(proc.stdout, dtype=np.int16).astype(np.float32) / 32768.0)
    if samples.size == 0:
        return [0.0] * num_bins

    chunk = max(1, samples.size // num_bins)
    peaks: list[float] = []
    for i in range(num_bins):
        seg = samples[i * chunk : (i + 1) * chunk]
        peaks.append(float(np.max(seg)) if seg.size else 0.0)

    max_p = max(peaks) if peaks else 1.0
    if max_p > 1e-6:
        peaks = [round(p / max_p, 3) for p in peaks]
    return peaks


def detect_music_beats(audio_path: str, max_duration: float = 180.0) -> list[float]:
    """Detect musical beat timestamps offline using FFmpeg PCM + onset energy flux."""
    ffmpeg = find_ffmpeg()
    sr = 11025
    cmd = [
        ffmpeg,
        "-t",
        f"{max_duration:.1f}",
        "-i",
        audio_path,
        "-vn",
        "-ac",
        "1",
        "-ar",
        str(sr),
        "-f",
        "s16le",
        "pipe:1",
    ]
    proc = subprocess.run(cmd, capture_output=True)
    if proc.returncode != 0 or not proc.stdout:
        return []

    samples = np.frombuffer(proc.stdout, dtype=np.int16).astype(np.float32) / 32768.0
    hop = 256
    n_frames = samples.size // hop
    if n_frames < 8:
        return []

    frames = samples[: n_frames * hop].reshape(n_frames, hop)
    energy = np.sqrt(np.mean(frames * frames, axis=1))
    flux = np.maximum(0.0, np.diff(energy, prepend=energy[0]))

    win = 25
    kernel = np.ones(win) / win
    local_mean = np.convolve(flux, kernel, mode="same")
    thresh = local_mean * 1.65 + float(np.std(flux)) * 0.45

    beats: list[float] = []
    min_gap_sec = 0.28
    last_t = -1.0
    for i in range(1, n_frames - 1):
        if flux[i] > thresh[i] and flux[i] >= flux[i - 1] and flux[i] >= flux[i + 1]:
            t = round((i * hop) / sr, 3)
            if t - last_t >= min_gap_sec:
                beats.append(t)
                last_t = t
    return beats

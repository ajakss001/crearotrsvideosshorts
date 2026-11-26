"""Silence detection and word timestamp remapping for jump-cut editing."""

from __future__ import annotations

import re
import subprocess

from .config import find_ffmpeg
from .models import WordItem

_SILENCE_START_RE = re.compile(r"silence_start:\s*([0-9]+(?:\.[0-9]+)?)")
_SILENCE_END_RE = re.compile(r"silence_end:\s*([0-9]+(?:\.[0-9]+)?)")


def detect_silences(
    video_path: str,
    clip_start: float,
    clip_end: float,
    threshold_db: float = -35.0,
    min_duration: float = 0.45,
) -> list[tuple[float, float]]:
    """Detect silent ranges (relative to clip_start) using FFmpeg silencedetect."""
    clip_dur = max(0.0, clip_end - clip_start)
    if clip_dur <= 0.1:
        return []

    ffmpeg = find_ffmpeg()
    cmd = [
        ffmpeg,
        "-ss",
        f"{clip_start:.3f}",
        "-t",
        f"{clip_dur:.3f}",
        "-i",
        video_path,
        "-vn",
        "-af",
        f"silencedetect=noise={threshold_db:.1f}dB:d={min_duration:.2f}",
        "-f",
        "null",
        "-",
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")

    silences: list[tuple[float, float]] = []
    current_start: float | None = None

    for line in proc.stderr.splitlines():
        m_start = _SILENCE_START_RE.search(line)
        if m_start:
            current_start = max(0.0, float(m_start.group(1)))
            continue
        m_end = _SILENCE_END_RE.search(line)
        if m_end and current_start is not None:
            end_t = min(clip_dur, float(m_end.group(1)))
            if end_t > current_start:
                silences.append((current_start, end_t))
            current_start = None

    if current_start is not None and clip_dur > current_start:
        silences.append((current_start, clip_dur))

    return silences


def compute_kept_segments(
    clip_duration: float,
    silences: list[tuple[float, float]],
    pad: float = 0.06,
) -> list[tuple[float, float]]:
    """Invert silent intervals into kept speech segments with padding."""
    if clip_duration <= 0.0:
        return []
    if not silences:
        return [(0.0, round(clip_duration, 3))]

    trimmed_silences: list[tuple[float, float]] = []
    for s_start, s_end in sorted(silences):
        ts = max(0.0, s_start + pad)
        te = min(clip_duration, s_end - pad)
        if te - ts > 0.05:
            trimmed_silences.append((ts, te))

    if not trimmed_silences:
        return [(0.0, round(clip_duration, 3))]

    kept: list[tuple[float, float]] = []
    cursor = 0.0
    for s_start, s_end in trimmed_silences:
        if s_start - cursor > 0.08:
            kept.append((cursor, s_start))
        cursor = max(cursor, s_end)

    if clip_duration - cursor > 0.08:
        kept.append((cursor, clip_duration))

    # Merge tiny gaps (< 0.10s) to avoid jarring micro-cuts
    merged: list[tuple[float, float]] = []
    for seg_s, seg_e in kept:
        if merged and seg_s - merged[-1][1] < 0.10:
            merged[-1] = (merged[-1][0], seg_e)
        else:
            merged.append((seg_s, seg_e))

    result = [(round(s, 3), round(e, 3)) for s, e in merged if e - s >= 0.08]
    return result if result else [(0.0, round(clip_duration, 3))]


def remap_words_for_segments(
    words: list[WordItem],
    clip_start: float,
    clip_end: float,
    kept_segments: list[tuple[float, float]],
) -> list[WordItem]:
    """Shift word timestamps from original clip time onto jump-cut timeline."""
    # Precompute cumulative start offsets for each kept segment
    seg_offsets: list[tuple[float, float, float]] = []
    acc = 0.0
    for ks, ke in kept_segments:
        seg_offsets.append((ks, ke, acc))
        acc += ke - ks

    remapped: list[WordItem] = []
    for w in words:
        if w.end <= clip_start or w.start >= clip_end:
            continue
        rel_s = max(0.0, w.start - clip_start)
        rel_e = min(clip_end - clip_start, w.end - clip_start)
        if rel_e <= rel_s:
            continue

        # Pick kept segment with maximum overlap
        best_seg = None
        best_overlap = 0.0
        for ks, ke, offset in seg_offsets:
            ov = min(rel_e, ke) - max(rel_s, ks)
            if ov > best_overlap:
                best_overlap = ov
                best_seg = (ks, ke, offset)

        if best_seg is None:
            continue

        ks, ke, offset = best_seg
        clamped_s = max(rel_s, ks)
        clamped_e = min(rel_e, ke)
        new_s = offset + (clamped_s - ks)
        new_e = max(new_s + 0.04, offset + (clamped_e - ks))
        remapped.append(
            WordItem(
                start=round(new_s, 3),
                end=round(new_e, 3),
                word=w.word,
            )
        )

    remapped.sort(key=lambda item: item.start)
    return remapped

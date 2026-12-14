"""OpenCV face & motion auto-tracking for 9:16 vertical crop."""

from __future__ import annotations

import logging
import subprocess
from typing import Any, Optional

import cv2
import numpy as np

from .config import find_ffmpeg

logger = logging.getLogger(__name__)

_FACE_CASCADE: Optional[object] = None
_CASCADE_CHECKED = False


def _get_face_cascade() -> Optional[object]:
    """Lazily load OpenCV Haar frontal face detector if available in this build."""
    global _FACE_CASCADE, _CASCADE_CHECKED
    if not _CASCADE_CHECKED:
        _CASCADE_CHECKED = True
        cascade_cls = getattr(cv2, "CascadeClassifier", None)
        data_mod = getattr(cv2, "data", None)
        if cascade_cls is not None and data_mod is not None and hasattr(data_mod, "haarcascades"):
            cascade_path = data_mod.haarcascades + "haarcascade_frontalface_default.xml"
            clf = cascade_cls(cascade_path)
            if not clf.empty():
                _FACE_CASCADE = clf
    return _FACE_CASCADE


def _build_piecewise_x_expr(keyframes: list[tuple[float, int]]) -> str:
    """Construct an FFmpeg piecewise-linear expression for dynamic crop X."""
    if not keyframes:
        return "(iw-1080)/2"
    if len(keyframes) == 1:
        return str(keyframes[0][1])

    # Cap keyframe count to keep FFmpeg filter expression concise
    if len(keyframes) > 36:
        step = max(1, len(keyframes) // 36)
        keyframes = keyframes[::step] + ([keyframes[-1]] if keyframes[-1] != keyframes[::step][-1] else [])

    # Build nested if(lt(t, t_{i+1}), lerp, ...) from the tail backwards
    expr = str(keyframes[-1][1])
    for i in range(len(keyframes) - 2, -1, -1):
        t0, x0 = keyframes[i]
        t1, x1 = keyframes[i + 1]
        dt = max(0.05, t1 - t0)
        if x0 == x1:
            seg_expr = str(x0)
        else:
            dx = x1 - x0
            seg_expr = f"({x0}+({dx})*(t-{t0:.2f})/{dt:.2f})"
        expr = f"if(lt(t,{t1:.2f}),{seg_expr},{expr})"
    return expr


def _remap_time_to_kept(t_rel: float, kept_segments: list[tuple[float, float]]) -> Optional[float]:
    """Map clip-relative time onto jump-cut output time, returning None if cut."""
    acc = 0.0
    for ks, ke in kept_segments:
        if ks <= t_rel <= ke:
            return acc + (t_rel - ks)
        acc += ke - ks
    return None


def compute_autotrack_crop_x(
    video_path: str,
    clip_start: float,
    clip_end: float,
    src_w: int,
    src_h: int,
    kept_segments: Optional[list[tuple[float, float]]] = None,
) -> str:
    """Track speaker face or motion center and return an FFmpeg crop X expression."""
    if src_h <= 0 or src_w <= 0:
        return "(iw-1080)/2"

    aspect_after_scale = src_w / src_h
    if aspect_after_scale < (1080.0 / 1920.0):
        # Video is already narrower than 9:16; scaled width is 1080
        return "0"

    scaled_w = src_w * (1920.0 / src_h)
    # Subtract 2px buffer so FFmpeg scale=-2 even rounding never causes x+1080 > iw
    max_x = max(0, int(scaled_w - 1082.0))
    if max_x <= 2:
        return "0"

    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        logger.warning("OpenCV could not open %s for autotrack, using center crop", video_path)
        return "(iw-1080)/2"

    try:
        cascade = _get_face_cascade()
        sample_interval = 0.25  # ~4 FPS sampling
        clip_dur = max(0.1, clip_end - clip_start)
        ema_cx = 0.5
        prev_gray: Optional[np.ndarray] = None
        raw_samples: list[tuple[float, int]] = []

        t_rel = 0.0
        while t_rel <= clip_dur + 0.01:
            abs_t = clip_start + min(t_rel, clip_dur)
            cap.set(cv2.CAP_PROP_POS_MSEC, abs_t * 1000.0)
            ok, frame = cap.read()
            if not ok or frame is None:
                t_rel += sample_interval
                continue

            fh, fw = frame.shape[:2]
            proc_w = min(480, fw)
            proc_h = max(1, int(round(fh * (proc_w / fw))))
            small = cv2.resize(frame, (proc_w, proc_h))
            gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)

            target_cx: Optional[float] = None

            if cascade is not None:
                faces = cascade.detectMultiScale(
                    gray,
                    scaleFactor=1.15,
                    minNeighbors=4,
                    minSize=(28, 28),
                )
                if len(faces) > 0:
                    # Choose the largest detected face
                    fx, fy, f_w, f_h = max(faces, key=lambda rect: rect[2] * rect[3])
                    target_cx = (fx + f_w * 0.5) / proc_w

            if target_cx is None and prev_gray is not None:
                diff = cv2.absdiff(gray, prev_gray)
                _, thresh = cv2.threshold(diff, 22, 255, cv2.THRESH_BINARY)
                col_energy = np.sum(thresh, axis=0, dtype=np.float64)
                total_energy = float(np.sum(col_energy))
                if total_energy > proc_w * proc_h * 0.8:
                    xs = np.arange(proc_w, dtype=np.float64)
                    target_cx = float(np.sum(xs * col_energy) / total_energy) / proc_w

            prev_gray = gray
            if target_cx is not None:
                ema_cx = 0.18 * target_cx + 0.82 * ema_cx

            crop_x = int(round(max(0.0, min(float(max_x), ema_cx * scaled_w - 540.0))))
            out_t = t_rel
            if kept_segments is not None:
                mapped = _remap_time_to_kept(t_rel, kept_segments)
                if mapped is None:
                    t_rel += sample_interval
                    continue
                out_t = mapped

            raw_samples.append((out_t, crop_x))
            t_rel += sample_interval

        if not raw_samples:
            return "(iw-1080)/2"

        # Downsample to ~1 keyframe per 0.8s for smooth piecewise linear pan
        keyframes: list[tuple[float, int]] = [raw_samples[0]]
        for t_val, x_val in raw_samples[1:]:
            if t_val - keyframes[-1][0] >= 0.8:
                keyframes.append((t_val, x_val))
        if raw_samples[-1][0] > keyframes[-1][0]:
            keyframes.append(raw_samples[-1])

        return _build_piecewise_x_expr(keyframes)
    finally:
        cap.release()


def _extract_clip_rms_bins(video_path: str, clip_start: float, clip_dur: float, step: float = 0.25) -> np.ndarray:
    """Extract normalized [0..1] RMS audio bins per `step` seconds inside clip."""
    n_bins = max(1, int(np.ceil(clip_dur / step)))
    try:
        ffmpeg = find_ffmpeg()
        proc = subprocess.run(
            [
                ffmpeg,
                "-ss",
                f"{clip_start:.3f}",
                "-t",
                f"{clip_dur:.3f}",
                "-i",
                video_path,
                "-vn",
                "-ac",
                "1",
                "-ar",
                "16000",
                "-f",
                "s16le",
                "pipe:1",
            ],
            capture_output=True,
        )
        if proc.returncode != 0 or not proc.stdout:
            return np.zeros(n_bins, dtype=np.float32)
        samples = np.frombuffer(proc.stdout, dtype=np.int16).astype(np.float32) / 32768.0
    except Exception:
        return np.zeros(n_bins, dtype=np.float32)

    hop = int(round(16000 * step))
    rms = np.zeros(n_bins, dtype=np.float32)
    for i in range(n_bins):
        seg = samples[i * hop : (i + 1) * hop]
        if seg.size > 0:
            rms[i] = float(np.sqrt(np.mean(seg * seg)))

    ref = float(np.percentile(rms, 85)) if rms.size else 0.0
    if ref > 1e-5:
        rms = np.clip(rms / ref, 0.0, 1.5)
    return rms


def _rect_to_px(rect: Any, w: int, h: int) -> tuple[int, int, int, int]:
    rx = float(getattr(rect, "x", 0.0))
    ry = float(getattr(rect, "y", 0.0))
    rw = float(getattr(rect, "w", 1.0))
    rh = float(getattr(rect, "h", 1.0))
    x0 = max(0, min(w - 2, int(round(rx * w))))
    y0 = max(0, min(h - 2, int(round(ry * h))))
    x1 = max(x0 + 2, min(w, int(round((rx + rw) * w))))
    y1 = max(y0 + 2, min(h, int(round((ry + rh) * h))))
    return x0, y0, x1, y1


def compute_streamer_switch_intervals(
    video_path: str,
    clip_start: float,
    clip_end: float,
    webcam_rect: Any,
    content_rect: Any,
    pause_sensitivity: float = 2.4,
    kept_segments: Optional[list[tuple[float, float]]] = None,
) -> list[tuple[float, float]]:
    """Detect intervals when main video is paused and host speaks on webcam."""
    clip_dur = max(0.2, float(clip_end) - float(clip_start))
    step = 0.25
    rms_bins = _extract_clip_rms_bins(video_path, clip_start, clip_dur, step=step)

    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        return []

    raw_flags: list[tuple[float, bool]] = []
    try:
        prev_gray: Optional[np.ndarray] = None
        t_rel = 0.0
        bin_idx = 0
        while t_rel <= clip_dur + 0.01:
            abs_t = clip_start + min(t_rel, clip_dur)
            cap.set(cv2.CAP_PROP_POS_MSEC, abs_t * 1000.0)
            ok, frame = cap.read()
            if not ok or frame is None:
                t_rel += step
                bin_idx += 1
                continue

            fh, fw = frame.shape[:2]
            proc_w = min(480, fw)
            proc_h = max(1, int(round(fh * (proc_w / fw))))
            small = cv2.resize(frame, (proc_w, proc_h))
            gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)

            is_cam_active = False
            if prev_gray is not None:
                diff = cv2.absdiff(gray, prev_gray)
                wx0, wy0, wx1, wy1 = _rect_to_px(webcam_rect, proc_w, proc_h)
                cx0, cy0, cx1, cy1 = _rect_to_px(content_rect, proc_w, proc_h)

                cam_patch = diff[wy0:wy1, wx0:wx1]
                cam_motion = float(np.mean(cam_patch)) if cam_patch.size else 0.0

                # Mask out webcam region inside content_rect so host movement never mimics video motion
                content_mask = np.ones((cy1 - cy0, cx1 - cx0), dtype=bool)
                ix0, iy0 = max(cx0, wx0) - cx0, max(cy0, wy0) - cy0
                ix1, iy1 = min(cx1, wx1) - cx0, min(cy1, wy1) - cy0
                if ix1 > ix0 and iy1 > iy0:
                    content_mask[iy0:iy1, ix0:ix1] = False

                content_patch = diff[cy0:cy1, cx0:cx1]
                if content_patch.size and np.any(content_mask):
                    content_motion = float(np.mean(content_patch[content_mask]))
                else:
                    content_motion = float(np.mean(content_patch)) if content_patch.size else 0.0

                audio_level = float(rms_bins[min(bin_idx, len(rms_bins) - 1)]) if len(rms_bins) else 0.0
                video_paused = content_motion < float(pause_sensitivity)
                host_speaking_or_moving = (audio_level > 0.22) or (cam_motion > 1.5)
                is_cam_active = bool(video_paused and host_speaking_or_moving)

            prev_gray = gray
            raw_flags.append((round(t_rel, 2), is_cam_active))
            t_rel += step
            bin_idx += 1
    finally:
        cap.release()

    # Build contiguous intervals
    intervals: list[tuple[float, float]] = []
    cur_start: Optional[float] = None
    for t_val, active in raw_flags:
        if active and cur_start is None:
            cur_start = max(0.0, t_val - step * 0.5)
        elif not active and cur_start is not None:
            intervals.append((cur_start, min(clip_dur, t_val)))
            cur_start = None
    if cur_start is not None:
        intervals.append((cur_start, clip_dur))

    if not intervals:
        return []

    # Merge gaps < 0.75s and filter intervals < 0.85s (rock-solid hysteresis, no flicker)
    merged: list[tuple[float, float]] = [intervals[0]]
    for s, e in intervals[1:]:
        ps, pe = merged[-1]
        if s - pe < 0.75:
            merged[-1] = (ps, e)
        else:
            merged.append((s, e))

    stable = [(round(s, 2), round(e, 2)) for s, e in merged if (e - s) >= 0.85]

    if kept_segments is not None and stable:
        remapped: list[tuple[float, float]] = []
        for s, e in stable:
            acc = 0.0
            for ks, ke in kept_segments:
                os_t = max(s, ks)
                oe_t = min(e, ke)
                if oe_t > os_t + 0.25:
                    remapped.append((round(acc + (os_t - ks), 2), round(acc + (oe_t - ks), 2)))
                acc += ke - ks
        stable = remapped

    return stable[:10]

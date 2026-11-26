"""OpenCV face & motion auto-tracking for 9:16 vertical crop."""

from __future__ import annotations

import logging
from typing import Optional

import cv2
import numpy as np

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

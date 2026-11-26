"""Offline Hook & Retention Analysis Engine (Audio + OpenCV Visual + EN/RU NLP)."""

from __future__ import annotations

import logging
import re
import subprocess
from typing import Any

import cv2
import numpy as np

from .config import find_ffmpeg
from .models import WordItem

logger = logging.getLogger(__name__)

_HOOK_PATTERNS_EN = [
    (r"\?", "Вопрос-интрига в начале"),
    (r"\b(never|nobody|secret|mistake|stop|wait|watch|impossible|forever|crazy|insane|truth|wrong)\b", "Сильное эмоциональное слово / контраст"),
    (r"\b(you|your|yours)\b", "Прямое обращение к зрителю"),
    (r"\b\d+\b", "Конкретные цифры / факты"),
    (r"\b(ai|game|money|free|hack|pro|viral|first|best|worst)\b", "Виральный триггер ниши"),
]

_HOOK_PATTERNS_RU = [
    (r"\?", "Вопрос-интрига в начале"),
    (r"\b(никогда|никто|секрет|ошибка|стоп|смотри|смотрите|невозможно|шок|правда|прорыв|лучший)\b", "Сильное эмоциональное слово / контраст"),
    (r"\b(ты|вы|твой|ваш|тебе|вам)\b", "Прямое обращение к зрителю"),
    (r"\b\d+\b", "Конкретные цифры / факты"),
]


def _extract_clip_audio_16k(video_path: str, start: float, duration: float) -> np.ndarray:
    ffmpeg = find_ffmpeg()
    cmd = [
        ffmpeg,
        "-ss",
        f"{start:.3f}",
        "-t",
        f"{duration:.3f}",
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
    ]
    proc = subprocess.run(cmd, capture_output=True)
    if proc.returncode != 0 or not proc.stdout:
        return np.zeros(0, dtype=np.float32)
    return np.frombuffer(proc.stdout, dtype=np.int16).astype(np.float32) / 32768.0


def _analyze_visual(video_path: str, start: float, duration: float) -> dict[str, Any]:
    """Sample frames at ~2 fps with OpenCV to measure face presence, motion, and brightness."""
    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        return {
            "face_in_hook": False,
            "hook_motion": 0.0,
            "avg_brightness": 120.0,
            "avg_contrast": 45.0,
            "motion_timeline": [],
            "static_span": None,
        }

    cascade = None
    cascade_cls = getattr(cv2, "CascadeClassifier", None)
    if cascade_cls is not None:
        haar_dir = getattr(getattr(cv2, "data", None), "haarcascades", "")
        if haar_dir:
            c = cascade_cls(haar_dir + "haarcascade_frontalface_default.xml")
            if not c.empty():
                cascade = c

    sample_step = 0.5
    n_samples = max(2, min(120, int(duration / sample_step)))
    prev_gray = None
    face_in_hook = False
    hook_motions: list[float] = []
    brightness_vals: list[float] = []
    contrast_vals: list[float] = []
    motion_timeline: list[tuple[float, float]] = []

    for i in range(n_samples):
        rel_t = i * sample_step
        cap.set(cv2.CAP_PROP_POS_MSEC, (start + rel_t) * 1000.0)
        ok, frame = cap.read()
        if not ok or frame is None:
            continue

        small = cv2.resize(frame, (320, 180))
        gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)
        brightness_vals.append(float(np.mean(gray)))
        contrast_vals.append(float(np.std(gray)))

        if rel_t <= 3.5 and cascade is not None and not face_in_hook:
            faces = cascade.detectMultiScale(gray, scaleFactor=1.15, minNeighbors=4, minSize=(26, 26))
            if len(faces) > 0:
                face_in_hook = True

        diff_score = 0.0
        if prev_gray is not None:
            diff_score = float(np.mean(cv2.absdiff(gray, prev_gray)))
            if rel_t <= 3.5:
                hook_motions.append(diff_score)
        prev_gray = gray
        motion_timeline.append((round(rel_t, 1), diff_score))

    cap.release()

    static_span = None
    run_start = None
    best_len = 0.0
    for rel_t, mv in motion_timeline:
        if mv < 3.2:
            if run_start is None:
                run_start = rel_t
        else:
            if run_start is not None:
                span_len = rel_t - run_start
                if span_len >= 4.5 and span_len > best_len:
                    best_len = span_len
                    static_span = (round(run_start, 1), round(rel_t, 1))
                run_start = None
    if run_start is not None:
        span_len = duration - run_start
        if span_len >= 4.5 and span_len > best_len:
            static_span = (round(run_start, 1), round(duration, 1))

    return {
        "face_in_hook": face_in_hook,
        "hook_motion": round(float(np.mean(hook_motions)) if hook_motions else 0.0, 2),
        "avg_brightness": round(float(np.mean(brightness_vals)) if brightness_vals else 110.0, 1),
        "avg_contrast": round(float(np.mean(contrast_vals)) if contrast_vals else 40.0, 1),
        "motion_timeline": motion_timeline,
        "static_span": static_span,
    }


def _analyze_nlp_hook(words: list[WordItem], clip_start: float, banner_text: str) -> tuple[int, list[str], float]:
    """Score semantic hook triggers from first 5s transcript and/or top banner text."""
    hook_words = [w for w in words if clip_start <= w.start <= clip_start + 5.0]
    w_per_sec = round(len(hook_words) / 5.0, 2) if hook_words else 0.0
    transcript_hook = " ".join(w.word.strip() for w in hook_words).strip()
    combined = f"{banner_text.strip()} {transcript_hook}".strip().lower()

    if not combined:
        return 35, ["Нет текста хука или субтитров в первые 5 сек"], w_per_sec

    hits: list[str] = []
    score = 45
    for pat, label in _HOOK_PATTERNS_EN + _HOOK_PATTERNS_RU:
        if re.search(pat, combined, flags=re.IGNORECASE):
            if label not in hits:
                hits.append(label)
                score += 14

    if len(combined) >= 18:
        score += 8
    return min(100, score), hits, w_per_sec


def analyze_clip_hook_and_retention(
    video_path: str,
    clip_start: float,
    clip_end: float,
    words: list[WordItem],
    banner_text: str = "",
) -> dict[str, Any]:
    """Run deep offline Hook Score (0-100), retention heatmap, and 1-click suggestions."""
    duration = max(0.5, clip_end - clip_start)
    samples = _extract_clip_audio_16k(video_path, clip_start, duration)

    bin_sec = 0.5
    n_bins = max(1, int(np.ceil(duration / bin_sec)))
    hop = int(16000 * bin_sec)
    rms_bins = np.zeros(n_bins, dtype=np.float32)
    for i in range(n_bins):
        seg = samples[i * hop : (i + 1) * hop]
        if seg.size > 0:
            rms_bins[i] = float(np.sqrt(np.mean(seg * seg)))

    ref_rms = float(np.percentile(rms_bins, 90)) if rms_bins.size else 0.05
    ref_rms = max(ref_rms, 0.015)

    leading_silence = 0.0
    silence_thresh = max(0.012, ref_rms * 0.16)
    for i in range(min(n_bins, 6)):
        if rms_bins[i] < silence_thresh:
            leading_silence += bin_sec
        else:
            break

    hook_rms = float(np.mean(rms_bins[: min(n_bins, 8)])) if rms_bins.size else 0.0
    audio_score = 72
    if leading_silence >= 0.5:
        audio_score -= int(min(38, leading_silence * 20))
    if hook_rms / ref_rms >= 0.65:
        audio_score += 18
    elif hook_rms / ref_rms < 0.3:
        audio_score -= 15
    audio_score = max(10, min(100, audio_score))

    long_pauses: list[tuple[float, float]] = []
    p_start = None
    for i, val in enumerate(rms_bins):
        t = i * bin_sec
        if val < silence_thresh:
            if p_start is None:
                p_start = t
        else:
            if p_start is not None and (t - p_start) >= 1.2:
                long_pauses.append((round(p_start, 1), round(t, 1)))
            p_start = None

    vis = _analyze_visual(video_path, clip_start, duration)
    visual_score = 52
    if vis["face_in_hook"]:
        visual_score += 20
    if vis["hook_motion"] >= 6.0:
        visual_score += 20
    elif vis["hook_motion"] >= 2.5:
        visual_score += 10
    else:
        visual_score -= 12
    if vis["avg_brightness"] < 42.0:
        visual_score -= 14
    elif 65.0 <= vis["avg_brightness"] <= 195.0:
        visual_score += 8
    visual_score = max(10, min(100, visual_score))

    nlp_score, nlp_hits, wps = _analyze_nlp_hook(words, clip_start, banner_text)
    hook_score = int(round(audio_score * 0.38 + visual_score * 0.34 + nlp_score * 0.28))

    motion_map = {round(t, 1): m for t, m in vis.get("motion_timeline", [])}
    heatmap: list[dict[str, Any]] = []
    for i in range(n_bins):
        rel_t = round(i * bin_sec, 1)
        a_norm = min(1.0, float(rms_bins[i]) / ref_rms)
        m_val = motion_map.get(rel_t, 4.0)
        m_norm = min(1.0, m_val / 12.0)
        w_active = any((w.start - clip_start) <= rel_t + bin_sec and (w.end - clip_start) >= rel_t for w in words)
        s_norm = 0.9 if w_active else 0.25

        eng = round((a_norm * 0.45 + m_norm * 0.35 + s_norm * 0.20) * 100)
        if rms_bins[i] < silence_thresh and m_val < 3.0:
            level = "cold"
            label = "Провал динамики / пауза"
        elif eng >= 62:
            level = "hot"
            label = "Пик энергии и внимания"
        elif eng >= 38:
            level = "mid"
            label = "Ровный темп"
        else:
            level = "cold"
            label = "Скучный / статичный участок"

        heatmap.append({"t": rel_t, "score": eng, "level": level, "label": label})

    suggestions: list[dict[str, Any]] = []
    if leading_silence >= 0.5:
        trim_to = round(clip_start + max(0.3, leading_silence - 0.1), 2)
        suggestions.append(
            {
                "id": "trim_start",
                "severity": "high",
                "title": f"0:00–0:0{leading_silence:.1f} — тишина на старте",
                "detail": "Зрители свайпают, если первые секунды молчат. Обрежьте начало клипа.",
                "action_label": "Вырезать старт",
                "action": "trim_start",
                "value": trim_to,
            }
        )

    if vis["static_span"]:
        s0, s1 = vis["static_span"]
        suggestions.append(
            {
                "id": "smart_zoom",
                "severity": "medium",
                "title": f"{s0:.1f}s–{s1:.1f}s — статичный кадр ({s1 - s0:.1f} сек)",
                "detail": "Длинный неподвижный кадр снижает удержание. Добавьте Smart Punch-In Zoom.",
                "action_label": "Вкл. Smart Zoom",
                "action": "enable_smart_zoom",
                "value": True,
            }
        )

    if not banner_text.strip() and nlp_score < 65:
        suggestions.append(
            {
                "id": "add_hook",
                "severity": "medium",
                "title": "Слабый текстовый хук в первые 3 сек",
                "detail": "Добавьте цепляющую верхнюю плашку, чтобы сразу удержать зрителя.",
                "action_label": "Добавить текст-хук",
                "action": "add_hook_banner",
                "value": "Watch what happens next...",
            }
        )

    if len(long_pauses) >= 1:
        suggestions.append(
            {
                "id": "jump_cut",
                "severity": "medium",
                "title": f"Найдено длинных пауз (>1.2s): {len(long_pauses)}",
                "detail": "Авто-вырезка пауз (Jump-Cut) сделает ролик намного динамичнее.",
                "action_label": "Вкл. Jump-Cut",
                "action": "enable_jump_cut",
                "value": True,
            }
        )

    if vis["avg_brightness"] < 48.0:
        suggestions.append(
            {
                "id": "boost_exposure",
                "severity": "low",
                "title": f"Тёмный кадр (яркость {vis['avg_brightness']:.0f}/255)",
                "detail": "Чуть поднимите экспозицию в Lumetri, чтобы ролик лучше смотрелся на телефонах.",
                "action_label": "Осветлить кадр",
                "action": "boost_exposure",
                "value": 0.12,
            }
        )

    return {
        "hook_score": hook_score,
        "breakdown": {
            "audio": audio_score,
            "visual": visual_score,
            "nlp": nlp_score,
        },
        "metrics": {
            "leading_silence_sec": round(leading_silence, 2),
            "speech_wps": wps,
            "face_in_hook": vis["face_in_hook"],
            "hook_motion": vis["hook_motion"],
            "avg_brightness": vis["avg_brightness"],
            "nlp_triggers": nlp_hits,
        },
        "heatmap": heatmap,
        "suggestions": suggestions,
    }

"""Highlight detection: offline audio-energy + speech-density scoring and optional LLM hooks."""

from __future__ import annotations

import json
import logging
import re
import subprocess
from typing import Literal, Optional

import httpx
import numpy as np

from .config import find_ffmpeg
from .models import ClipItem, LLMSettings, WordItem

logger = logging.getLogger(__name__)


def _extract_pcm_16k(video_path: str) -> np.ndarray:
    """Extract 16kHz mono float32 audio samples via FFmpeg pipe."""
    ffmpeg = find_ffmpeg()
    cmd = [
        ffmpeg,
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


def _compute_feature_bins(
    samples: np.ndarray,
    words: list[WordItem],
    duration: float,
    bin_sec: float = 0.5,
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Compute normalized RMS energy, positive energy spikes, and speech density per 0.5s bin."""
    n_bins = max(1, int(np.ceil(duration / bin_sec)))
    hop = int(round(16000 * bin_sec))

    rms = np.zeros(n_bins, dtype=np.float32)
    if samples.size > 0:
        for i in range(n_bins):
            chunk = samples[i * hop : (i + 1) * hop]
            if chunk.size > 0:
                rms[i] = float(np.sqrt(np.mean(chunk * chunk)))

    delta = np.zeros(n_bins, dtype=np.float32)
    if n_bins > 1:
        delta[1:] = np.maximum(0.0, rms[1:] - rms[:-1])

    speech = np.zeros(n_bins, dtype=np.float32)
    for w in words:
        idx = int(w.start / bin_sec)
        if 0 <= idx < n_bins:
            speech[idx] += 1.0 / bin_sec

    def _norm(arr: np.ndarray) -> np.ndarray:
        if arr.size == 0:
            return arr
        ref = float(np.percentile(arr, 95))
        if ref <= 1e-6:
            ref = float(np.max(arr))
        if ref <= 1e-6:
            return np.zeros_like(arr)
        return np.clip(arr / ref, 0.0, 1.5)

    return _norm(rms), _norm(delta), _norm(speech)


def _snap_to_words(
    ws: float,
    we: float,
    words: list[WordItem],
    duration: float,
    min_len: float = 15.0,
    max_len: float = 60.0,
) -> tuple[float, float]:
    """Snap candidate start/end softly toward nearby word boundaries."""
    if not words:
        return round(ws, 2), round(we, 2)

    best_start = ws
    best_s_dist = 1.5
    for w in words:
        d = abs(w.start - ws)
        if d < best_s_dist:
            best_s_dist = d
            best_start = max(0.0, w.start - 0.15)

    best_end = we
    best_e_dist = 1.5
    for w in words:
        d = abs(w.end - we)
        if d < best_e_dist and min_len <= (w.end + 0.20 - best_start) <= max_len:
            best_e_dist = d
            best_end = min(duration, w.end + 0.20)

    if best_end - best_start < min_len:
        best_end = min(duration, best_start + min_len)
    if best_end - best_start > max_len:
        best_end = best_start + max_len
    return round(best_start, 2), round(best_end, 2)


def _describe_reason(
    preset: Literal["gameplay", "talking"],
    mean_e: float,
    peak_d: float,
    mean_s: float,
) -> str:
    """Create a human-readable Russian summary of why this clip scored well."""
    reasons: list[str] = []
    if peak_d >= 0.75:
        reasons.append("резкий аудио-всплеск / эмоция")
    elif mean_e >= 0.65:
        reasons.append("высокая громкость и энергия")
    if mean_s >= 0.65:
        reasons.append("высокая плотность речи")
    if not reasons:
        reasons.append(
            "динамичный игровой момент" if preset == "gameplay" else "связный разговорный фрагмент"
        )
    return ", ".join(reasons).capitalize()


def _analyze_visual_timeline(
    video_path: str, duration: float, bin_sec: float = 0.5
) -> tuple[np.ndarray, np.ndarray, np.ndarray, list[float]]:
    """Sample frames via OpenCV to score motion, sharpness, contrast, and scene cuts per 0.5s bin."""
    n_bins = max(1, int(np.ceil(duration / bin_sec)))
    motion = np.zeros(n_bins, dtype=np.float32)
    sharpness = np.zeros(n_bins, dtype=np.float32)
    contrast = np.zeros(n_bins, dtype=np.float32)
    scene_cuts: list[float] = []

    try:
        import cv2
    except ImportError:
        return motion, sharpness, contrast, scene_cuts

    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        return motion, sharpness, contrast, scene_cuts

    try:
        fps = float(cap.get(cv2.CAP_PROP_FPS) or 30.0)
        if fps <= 1.0 or fps > 240.0:
            fps = 30.0
        total_frames = int(cap.get(cv2.CAP_PROP_FRAME_COUNT) or round(duration * fps))
        # Cap total reads to <= 500 frames so long 1h videos scan in ~2 seconds
        max_samples = min(n_bins, 500)
        sample_step_frames = max(1, int(round(max(fps * bin_sec, total_frames / max(1, max_samples)))))

        prev_gray = None
        diffs: list[tuple[float, float]] = []
        frame_idx = 0
        while frame_idx < total_frames:
            cap.set(cv2.CAP_PROP_POS_FRAMES, frame_idx)
            ok, frame = cap.read()
            if not ok or frame is None:
                break
            small = cv2.resize(frame, (160, 90), interpolation=cv2.INTER_AREA)
            gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)
            t_sec = frame_idx / fps
            b = min(n_bins - 1, max(0, int(t_sec / bin_sec)))

            lap_var = float(cv2.Laplacian(gray, cv2.CV_64F).var())
            c_std = float(np.std(gray))
            sharpness[b] = max(sharpness[b], lap_var)
            contrast[b] = max(contrast[b], c_std)

            if prev_gray is not None:
                mad = float(np.mean(np.abs(gray.astype(np.float32) - prev_gray.astype(np.float32))))
                motion[b] = max(motion[b], mad)
                diffs.append((t_sec, mad))
            prev_gray = gray
            frame_idx += sample_step_frames

        if diffs:
            vals = np.array([d[1] for d in diffs], dtype=np.float32)
            thresh = max(18.0, float(np.mean(vals) + 2.1 * np.std(vals)))
            for t_sec, mad in diffs:
                if mad >= thresh and (not scene_cuts or t_sec - scene_cuts[-1] >= 0.8):
                    scene_cuts.append(round(t_sec, 2))
    finally:
        cap.release()

    def _norm(arr: np.ndarray) -> np.ndarray:
        if arr.size == 0:
            return arr
        ref = float(np.percentile(arr, 95))
        if ref <= 1e-6:
            ref = float(np.max(arr))
        return np.clip(arr / ref, 0.0, 1.5) if ref > 1e-6 else np.zeros_like(arr)

    return _norm(motion), _norm(sharpness), _norm(contrast), scene_cuts


def _find_trailer_scenes_offline(
    video_path: str,
    rms: np.ndarray,
    delta: np.ndarray,
    duration: float,
    *,
    bin_sec: float = 0.5,
    max_clips: int = 8,
) -> list[ClipItem]:
    """Select short punchy AAA trailer scenes via OpenCV motion/sharpness/contrast + scene-cut alignment."""
    motion, sharpness, contrast, scene_cuts = _analyze_visual_timeline(video_path, duration, bin_sec=bin_sec)

    win_lengths = [L for L in (2.5, 3.5, 4.5) if L <= max(2.5, duration)]
    if not win_lengths:
        win_lengths = [max(0.8, round(duration, 2))]

    candidates: list[tuple[float, float, float, str]] = []
    step = 0.5 if duration <= 60 else 1.0
    for win_len in win_lengths:
        t = 0.0
        while t + win_len <= duration + 0.01:
            ws = round(t, 2)
            we = round(min(duration, t + win_len), 2)
            b0 = int(ws / bin_sec)
            b1 = max(b0 + 1, int(np.ceil(we / bin_sec)))
            m_val = float(np.mean(motion[b0:b1]))
            s_val = float(np.mean(sharpness[b0:b1]))
            c_val = float(np.mean(contrast[b0:b1]))
            a_val = float(np.max(delta[b0:b1])) if b1 > b0 else 0.0

            # Penalize windows that slice right across an internal scene cut
            internal_cuts = [sc for sc in scene_cuts if ws + 0.35 < sc < we - 0.35]
            cut_penalty = 0.35 * len(internal_cuts)

            # Prefer windows starting cleanly right after a detected scene cut
            starts_on_cut = any(abs(sc - ws) <= 0.45 for sc in scene_cuts)
            cut_bonus = 0.14 if starts_on_cut else 0.0

            score = 0.42 * m_val + 0.28 * s_val + 0.16 * c_val + 0.14 * a_val + cut_bonus - cut_penalty
            tags: list[str] = []
            if m_val >= 0.65:
                tags.append("высокая динамика")
            if s_val >= 0.65:
                tags.append("чёткий кадр")
            if starts_on_cut:
                tags.append("чистая склейка сцены")
            reason = f"Киношный кадр: {', '.join(tags) if tags else 'визуальный акцент для трейлера'}"
            candidates.append((score, ws, we, reason))
            t += step

    candidates.sort(key=lambda x: x[0], reverse=True)
    picked: list[tuple[float, float, float, str]] = []
    for sc, ws, we, reason in candidates:
        # Snap end just before any late internal scene cut
        for cut_t in scene_cuts:
            if ws + 1.4 <= cut_t < we:
                we = round(cut_t - 0.05, 2)
                break
        if any(max(0.0, min(we, pe) - max(ws, ps)) / max(0.2, min(we - ws, pe - ps)) > 0.2 for _, ps, pe, _ in picked):
            continue
        picked.append((sc, ws, we, reason))
        if len(picked) >= max_clips:
            break

    if not picked:
        picked.append((0.9, 0.0, round(min(duration, 4.0), 2), "Базовый кадр трейлера"))

    # Keep chronological order so the assembled trailer flows smoothly
    picked.sort(key=lambda x: x[1])
    max_sc = max(p[0] for p in picked) or 1.0
    clips: list[ClipItem] = []
    for idx, (sc, cs, ce, reason) in enumerate(picked, start=1):
        norm_score = round(min(99.0, max(60.0, (sc / max_sc) * 98.0)), 1)
        clips.append(
            ClipItem(
                id=f"clip_{idx}",
                title=f"Сцена #{idx}",
                start=cs,
                end=ce,
                score=norm_score,
                reason=reason,
                selected=idx <= 6,
            )
        )
    return clips


def find_highlights_offline(
    video_path: str,
    words: list[WordItem],
    duration: float,
    preset: Literal["gameplay", "talking", "trailer"] = "talking",
    min_clips: int = 3,
    max_clips: int = 10,
) -> list[ClipItem]:
    """Analyze audio energy spikes, speech density (or OpenCV visual action for trailers) to propose clips."""
    if duration <= 0.5:
        return []

    samples = _extract_pcm_16k(video_path)
    bin_sec = 0.5
    rms, delta, speech = _compute_feature_bins(samples, words, duration, bin_sec=bin_sec)

    if preset == "trailer":
        return _find_trailer_scenes_offline(video_path, rms, delta, duration, bin_sec=bin_sec, max_clips=min(8, max_clips))

    # Short videos (< 15s) return the full video as a ready-to-edit clip so test & short clips work smoothly
    if duration < 15.0:
        return [
            ClipItem(
                id="clip_1",
                title="Клип 1 (полный ролик)",
                start=0.0,
                end=round(duration, 2),
                score=95.0,
                reason="Короткий ролик (до 15 сек) — выбран целиком",
                selected=True,
            )
        ]

    win_lengths = [15.0, 22.0, 32.0, 45.0, 58.0]
    win_lengths = [L for L in win_lengths if L <= duration]
    if not win_lengths:
        win_lengths = [duration]

    candidates: list[tuple[float, float, float, str]] = []
    sentence_starts = {
        words[i].start
        for i in range(len(words))
        if i == 0 or words[i - 1].word.rstrip().endswith((".", "!", "?", "…"))
    }

    for win_len in win_lengths:
        step = 3.0 if duration > 30 else 1.5
        t = 0.0
        while t + win_len <= duration + 0.01:
            ws = t
            we = min(duration, t + win_len)
            b0 = int(ws / bin_sec)
            b1 = max(b0 + 1, int(np.ceil(we / bin_sec)))
            mean_e = float(np.mean(rms[b0:b1]))
            peak_d = float(np.max(delta[b0:b1])) if b1 > b0 else 0.0
            mean_s = float(np.mean(speech[b0:b1]))

            if preset == "gameplay":
                score = 0.45 * peak_d + 0.30 * mean_e + 0.25 * mean_s
            else:
                score = 0.50 * mean_s + 0.25 * mean_e + 0.25 * peak_d

            if any(abs(st - ws) < 1.0 for st in sentence_starts):
                score += 0.08

            reason = _describe_reason(preset, mean_e, peak_d, mean_s)
            candidates.append((score, ws, we, reason))
            t += step

    candidates.sort(key=lambda item: item[0], reverse=True)

    picked: list[tuple[float, float, float, str]] = []
    for score, ws, we, reason in candidates:
        snapped_s, snapped_e = _snap_to_words(ws, we, words, duration)
        overlaps = False
        for _, ps, pe, _ in picked:
            inter = max(0.0, min(snapped_e, pe) - max(snapped_s, ps))
            min_d = max(0.1, min(snapped_e - snapped_s, pe - ps))
            if inter / min_d > 0.30:
                overlaps = True
                break
        if not overlaps:
            picked.append((score, snapped_s, snapped_e, reason))
        if len(picked) >= max_clips:
            break

    # Ensure at least min_clips if video is long enough and some intervals weren't overlapping heavily
    if len(picked) < min_clips and duration >= 30.0:
        for score, ws, we, reason in candidates:
            if len(picked) >= min_clips:
                break
            snapped_s, snapped_e = _snap_to_words(ws, we, words, duration)
            if all(abs(snapped_s - ps) >= 6.0 for _, ps, _, _ in picked):
                picked.append((score, snapped_s, snapped_e, reason))

    if not picked:
        picked.append((0.8, 0.0, round(min(duration, 45.0), 2), "Базовый фрагмент"))

    max_score = max(p[0] for p in picked) or 1.0
    clips: list[ClipItem] = []
    for idx, (score, cs, ce, reason) in enumerate(picked, start=1):
        norm_score = round(min(99.0, max(50.0, (score / max_score) * 98.0)), 1)
        clips.append(
            ClipItem(
                id=f"clip_{idx}",
                title=f"Момент #{idx}",
                start=cs,
                end=ce,
                score=norm_score,
                reason=reason,
                selected=idx <= 5,
            )
        )
    return clips


def _format_transcript_for_llm(words: list[WordItem]) -> str:
    """Group words into timestamped sentences/lines for LLM hook detection."""
    if not words:
        return ""
    lines: list[str] = []
    buf: list[WordItem] = []
    for w in words:
        if buf and (
            w.start - buf[-1].end > 0.8
            or len(buf) >= 14
            or buf[-1].word.rstrip().endswith((".", "!", "?"))
        ):
            lines.append(f"[{buf[0].start:.1f}s - {buf[-1].end:.1f}s] " + " ".join(x.word for x in buf))
            buf = []
        buf.append(w)
    if buf:
        lines.append(f"[{buf[0].start:.1f}s - {buf[-1].end:.1f}s] " + " ".join(x.word for x in buf))
    return "\n".join(lines[:350])


def _extract_json_array(text: str) -> list[dict]:
    """Extract JSON array from raw or markdown-fenced LLM output."""
    cleaned = text.strip()
    m = re.search(r"\[.*\]", cleaned, flags=re.DOTALL)
    if not m:
        return []
    data = json.loads(m.group(0))
    return data if isinstance(data, list) else []


def find_highlights_llm(
    words: list[WordItem],
    duration: float,
    llm: LLMSettings,
) -> list[ClipItem]:
    """Optionally ask Ollama, OpenAI, or Gemini to select catchy hook clips from transcript."""
    if llm.provider == "none" or not words:
        return []

    transcript_text = _format_transcript_for_llm(words)
    if not transcript_text:
        return []

    prompt = (
        "Ты опытный продюсер TikTok/Reels/Shorts. Выбери от 3 до 6 самых цепляющих моментов (хуков) "
        f"длительностью 15-60 секунд из транскрипта видео (общая длительность {duration:.1f} сек). "
        "Верни ТОЛЬКО JSON-массив объектов вида: "
        '[{"start": 12.5, "end": 42.0, "title": "Краткий заголовок", "reason": "Почему цепляет"}].\n\n'
        f"Транскрипт:\n{transcript_text}"
    )

    try:
        raw_reply = ""
        with httpx.Client(timeout=45.0, trust_env=(llm.provider != "ollama")) as client:
            if llm.provider == "ollama":
                base = (llm.base_url or "http://localhost:11434").rstrip("/")
                resp = client.post(
                    f"{base}/api/chat",
                    json={
                        "model": llm.model or "llama3.1",
                        "messages": [{"role": "user", "content": prompt}],
                        "stream": False,
                    },
                )
                resp.raise_for_status()
                raw_reply = resp.json().get("message", {}).get("content", "")
            elif llm.provider == "openai":
                if not llm.api_key:
                    return []
                base = (llm.base_url or "https://api.openai.com/v1").rstrip("/")
                resp = client.post(
                    f"{base}/chat/completions",
                    headers={"Authorization": f"Bearer {llm.api_key}"},
                    json={
                        "model": llm.model or "gpt-4o-mini",
                        "messages": [{"role": "user", "content": prompt}],
                        "temperature": 0.3,
                    },
                )
                resp.raise_for_status()
                raw_reply = resp.json()["choices"][0]["message"]["content"]
            elif llm.provider == "gemini":
                if not llm.api_key:
                    return []
                model_name = llm.model or "gemini-2.0-flash"
                url = (
                    f"https://generativelanguage.googleapis.com/v1beta/models/"
                    f"{model_name}:generateContent?key={llm.api_key}"
                )
                resp = client.post(
                    url,
                    json={"contents": [{"parts": [{"text": prompt}]}]},
                )
                resp.raise_for_status()
                candidates = resp.json().get("candidates", [])
                if candidates:
                    raw_reply = candidates[0]["content"]["parts"][0].get("text", "")

        items = _extract_json_array(raw_reply)
        clips: list[ClipItem] = []
        for idx, item in enumerate(items, start=1):
            start = max(0.0, float(item.get("start", 0.0)))
            end = min(duration, float(item.get("end", 0.0)))
            if end - start < min(8.0, duration * 0.5) or end - start > 65.0:
                continue
            clips.append(
                ClipItem(
                    id=f"llm_{idx}",
                    title=str(item.get("title") or f"AI Хук #{idx}")[:60],
                    start=round(start, 2),
                    end=round(end, 2),
                    score=round(99.0 - (idx - 1) * 2.0, 1),
                    reason=f"LLM хук: {str(item.get('reason') or 'Сильное начало')}",
                    selected=True,
                )
            )
        return clips
    except Exception as exc:
        logger.warning("LLM highlight selection failed (%s), using offline clips: %s", llm.provider, exc)
        return []


def find_highlights(
    video_path: str,
    words: list[WordItem],
    duration: float,
    preset: Literal["gameplay", "talking", "trailer"] = "talking",
    llm: Optional[LLMSettings] = None,
) -> list[ClipItem]:
    """Run offline highlight scoring and prepend LLM hooks if configured."""
    offline_clips = find_highlights_offline(video_path, words, duration, preset=preset)
    if llm and llm.provider != "none":
        llm_clips = find_highlights_llm(words, duration, llm)
        if llm_clips:
            merged: list[ClipItem] = list(llm_clips)
            for c in offline_clips:
                if len(merged) >= 10:
                    break
                # Skip offline duplicates that strongly overlap LLM clips
                dup = any(
                    max(0.0, min(c.end, lc.end) - max(c.start, lc.start))
                    / max(0.1, min(c.end - c.start, lc.end - lc.start))
                    > 0.55
                    for lc in llm_clips
                )
                if not dup:
                    c.selected = False
                    merged.append(c)
            return merged
    return offline_clips

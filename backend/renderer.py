"""FFmpeg clip rendering pipeline (9:16 framing, jump-cut, ASS subtitles, audio mixing)."""

from __future__ import annotations

import logging
import re
import shutil
import subprocess
from pathlib import Path
from typing import Callable, Optional
from urllib.parse import quote

from .config import OUTPUT_DIR, UPLOADS_DIR, WORK_DIR, find_ffmpeg, find_ffprobe
from .models import AudioSettings, ClipItem, EditEffectsSettings, LumetriSettings, RenderRequest
from .sfx import detect_music_beats, ensure_sfx_file
from .silence import compute_kept_segments, detect_silences, remap_words_for_segments
from .subtitles import generate_ass_subtitles, generate_banner_ass, generate_title_card_ass
from .tracker import compute_autotrack_crop_x, compute_streamer_switch_intervals

logger = logging.getLogger(__name__)

_OUT_TIME_US_RE = re.compile(r"out_time_us=(\d+)")
_NVENC_CACHED: Optional[bool] = None


def _nvenc_available() -> bool:
    """Detect whether h264_nvenc GPU encoding works on this machine (cached)."""
    global _NVENC_CACHED
    if _NVENC_CACHED is not None:
        return _NVENC_CACHED
    try:
        ffmpeg = find_ffmpeg()
        proc = subprocess.run(
            [
                ffmpeg,
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=640x360:d=0.1:r=30",
                "-c:v",
                "h264_nvenc",
                "-f",
                "null",
                "-",
            ],
            capture_output=True,
            timeout=10,
        )
        _NVENC_CACHED = proc.returncode == 0
    except Exception:
        _NVENC_CACHED = False
    return _NVENC_CACHED


def probe_video(video_path: str) -> dict:
    """Probe duration, resolution, fps, and audio availability using ffprobe."""
    ffprobe = find_ffprobe()
    cmd = [
        ffprobe,
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        video_path,
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if proc.returncode != 0:
        raise RuntimeError(f"ffprobe failed for {video_path}: {proc.stderr}")

    import json

    info = json.loads(proc.stdout or "{}")
    streams = info.get("streams", [])
    v_stream = next((s for s in streams if s.get("codec_type") == "video"), None)
    a_stream = next((s for s in streams if s.get("codec_type") == "audio"), None)
    if v_stream is None:
        raise ValueError("Файл не содержит видеодорожку")

    width = int(v_stream.get("width", 1920))
    height = int(v_stream.get("height", 1080))
    duration = float(info.get("format", {}).get("duration") or v_stream.get("duration") or 0.0)

    fps = 30.0
    rate_str = v_stream.get("avg_frame_rate") or v_stream.get("r_frame_rate") or "30/1"
    if "/" in rate_str:
        num, den = rate_str.split("/", 1)
        if float(den) > 0:
            fps = round(float(num) / float(den), 2)
    else:
        fps = float(rate_str)

    return {
        "duration": round(duration, 3),
        "width": width,
        "height": height,
        "fps": fps,
        "has_audio": a_stream is not None,
    }


def _sanitize_filename(name: str) -> str:
    """Keep Cyrillic/Latin letters, digits, spaces, dashes, underscores cleanly for Windows & URLs."""
    cleaned = re.sub(r'[<>:"/\\|?*#%&+\x00-\x1f]', "_", name).strip(" .")
    return cleaned or "clip"


def _resolve_music_path(music_id: Optional[str]) -> Optional[Path]:
    """Locate uploaded background music file by music_id."""
    if not music_id:
        return None
    music_dir = UPLOADS_DIR / "music" / music_id
    if not music_dir.is_dir():
        return None
    files = [p for p in music_dir.iterdir() if p.is_file()]
    return files[0] if files else None


def _resolve_lut_path(lut_id: Optional[str]) -> Optional[Path]:
    """Locate uploaded .cube LUT file by lut_id."""
    if not lut_id:
        return None
    lut_dir = UPLOADS_DIR / "luts" / lut_id
    if not lut_dir.is_dir():
        return None
    files = [p for p in lut_dir.iterdir() if p.is_file()]
    return files[0] if files else None


def _build_color_grade_filter(preset: str) -> str:
    """Return Lumetri-style FFmpeg color grading filter chain for the chosen preset."""
    if preset == "gaming_punch":
        return (
            "eq=contrast=1.08:brightness=0.03:gamma=1.08:saturation=1.22,"
            "colorbalance=rs=0.01:gs=0.0:bs=0.02:rh=0.02:bh=0.02"
        )
    if preset == "cinema":
        return (
            "eq=contrast=1.08:brightness=0.01:gamma=1.04:saturation=1.08,"
            "colorbalance=rs=-0.02:gs=0.0:bs=0.03:rh=0.03:gh=0.01:bh=-0.02"
        )
    # Default: pro_reels
    return (
        "eq=contrast=1.05:brightness=0.02:gamma=1.05:saturation=1.16,"
        "colorbalance=rs=0.01:gs=0.0:bs=-0.01:rm=0.02:gm=0.01:bm=-0.01"
    )


def _build_capcut_filter(name: str) -> Optional[str]:
    """Return CapCut-style visual filter preset if selected."""
    if name == "warm_sunset":
        return "eq=contrast=1.06:saturation=1.22,colorbalance=rs=0.05:gs=0.01:bs=-0.04:rh=0.04:bh=-0.03"
    if name == "cold_ice":
        return "eq=contrast=1.08:saturation=0.92,colorbalance=rs=-0.04:gs=0.01:bs=0.06:rh=-0.02:bh=0.05"
    if name == "bw_noir":
        return "hue=s=0,eq=contrast=1.22:brightness=-0.02"
    if name == "vhs_rgb":
        return "eq=contrast=1.08:saturation=0.88,chromashift=cbh=4:crh=-4"
    if name == "film_grain":
        return "noise=alls=9:allf=t+u"
    return None


def _build_lumetri_filters(lumetri: LumetriSettings, clip_work_dir: Path) -> list[str]:
    """Build Premiere Pro Lumetri color grading, sharpness, vignette, and optional .cube LUT."""
    presets = {
        "none": (0.0, 1.0, 1.0, 0.0, 0.0, 0.0),
        "crisp_clean": (0.02, 1.06, 1.08, 0.0, 0.25, 0.0),
        "moody_dark": (-0.03, 1.14, 0.90, -0.04, 0.15, 0.16),
        "teal_orange": (0.0, 1.08, 1.14, 0.05, 0.15, 0.08),
        "warm_film": (0.02, 1.05, 1.12, 0.08, 0.10, 0.05),
    }
    p_exp, p_con, p_sat, p_temp, p_sharp, p_vig = presets.get(lumetri.preset, presets["none"])
    exp = max(-0.35, min(0.35, p_exp + float(lumetri.exposure)))
    con = max(0.65, min(1.55, p_con * float(lumetri.contrast)))
    sat = max(0.0, min(2.0, p_sat * float(lumetri.saturation)))
    temp = max(-0.25, min(0.25, p_temp + float(lumetri.temperature)))
    sharp = max(0.0, min(1.0, max(p_sharp, float(lumetri.sharpness))))
    vig = max(0.0, min(0.5, max(p_vig, float(lumetri.vignette_strength))))

    filters: list[str] = []
    if abs(exp) > 0.005 or abs(con - 1.0) > 0.01 or abs(sat - 1.0) > 0.01:
        filters.append(f"eq=brightness={exp:.3f}:contrast={con:.3f}:saturation={sat:.3f}")
    if abs(temp) > 0.005:
        filters.append(f"colorbalance=rs={temp:.3f}:bs={-temp:.3f}:rh={temp * 0.7:.3f}:bh={-temp * 0.7:.3f}")
    if sharp > 0.02:
        filters.append(f"cas=strength={sharp:.2f}")
    if vig > 0.02:
        angle = 0.12 + vig * 0.5
        filters.append(f"vignette={angle:.3f}")

    lut_path = _resolve_lut_path(lumetri.lut_id)
    if lut_path is not None:
        local_lut = clip_work_dir / "lut.cube"
        shutil.copy2(lut_path, local_lut)
        filters.append("lut3d=file=lut.cube")

    return filters


def _build_voice_mastering_filters(audio: AudioSettings, effects: EditEffectsSettings) -> list[str]:
    """Build Pro Audio Mastering chain: highpass, noise gate, denoise, 3-band EQ, de-esser, compressor, warmth."""
    filters: list[str] = []

    preset = getattr(audio, "audio_preset", "youtube_clear") or "youtube_clear"
    preset_map = {
        "custom": (0.0, 0.0, 0.0, 0.0, "soft"),
        "podcast_warm": (2.5, -2.0, 2.5, 0.35, "broadcast"),
        "youtube_clear": (0.5, -1.5, 3.0, 0.30, "punchy"),
        "gaming_stream": (0.0, -1.0, 2.0, 0.40, "broadcast"),
        "cinema_trailer": (3.5, -1.5, 2.5, 0.20, "punchy"),
    }
    p_bass, p_mid, p_pres, p_deess, p_comp = preset_map.get(preset, preset_map["custom"])

    if preset != "custom" or (effects.preset != "clean" and effects.voice_enhance):
        filters.append("highpass=f=80")

    if getattr(audio, "noise_gate_enabled", False):
        gate_db = float(getattr(audio, "noise_gate_db", -42.0))
        gate_lin = max(0.0005, min(0.2, 10.0 ** (gate_db / 20.0)))
        filters.append(f"agate=threshold={gate_lin:.5f}:ratio=3:attack=15:release=140")

    if audio.denoise:
        filters.append("afftdn=nf=-25")

    bass = max(-10.0, min(10.0, float(getattr(audio, "eq_bass_db", 0.0)) + (0.0 if preset == "custom" else p_bass * 0.6)))
    mid = max(-10.0, min(10.0, float(getattr(audio, "eq_mid_db", 0.0)) + (0.0 if preset == "custom" else p_mid * 0.6)))
    pres = max(-10.0, min(10.0, float(getattr(audio, "eq_presence_db", 0.0)) + (0.0 if preset == "custom" else p_pres * 0.6)))

    if abs(bass) > 0.2:
        filters.append(f"equalizer=f=110:t=q:w=1.2:g={bass:.2f}")
    if abs(mid) > 0.2:
        filters.append(f"equalizer=f=350:t=q:w=1.4:g={mid:.2f}")
    if abs(pres) > 0.2:
        filters.append(f"equalizer=f=3500:t=q:w=1.2:g={pres:.2f}")
    if pres > 1.2:
        filters.append(f"equalizer=f=10000:t=q:w=1.0:g={min(3.0, pres * 0.45):.2f}")

    deess_amt = float(getattr(audio, "deesser_amount", 0.25))
    if preset != "custom":
        deess_amt = max(deess_amt, p_deess * 0.8)
    if deess_amt > 0.05:
        filters.append(f"equalizer=f=6800:t=q:w=2.0:g={-deess_amt * 7.5:.2f}")

    comp_mode = getattr(audio, "compressor_mode", None) or p_comp
    if comp_mode == "broadcast":
        filters.append("acompressor=threshold=-22dB:ratio=4.5:attack=8:release=90:makeup=3")
    elif comp_mode == "punchy":
        filters.append("acompressor=threshold=-19dB:ratio=3.5:attack=10:release=110:makeup=2.2")
    elif comp_mode == "soft":
        filters.append("acompressor=threshold=-16dB:ratio=2.4:attack=14:release=140:makeup=1.5")

    warmth = float(getattr(audio, "warmth", 0.0))
    if warmth > 0.1:
        filters.append("asoftclip=type=tanh")

    return filters


def _build_master_limiter_filter(audio: AudioSettings) -> Optional[str]:
    """Return brickwall true-peak FFmpeg limiter string to prevent clipping across voice + music + SFX."""
    if not getattr(audio, "limiter_enabled", True):
        return None
    ceiling_db = float(getattr(audio, "limiter_ceiling_db", -1.0))
    limit_lin = max(0.35, min(0.99, 10.0 ** (ceiling_db / 20.0)))
    release_ms = max(10, min(300, int(getattr(audio, "limiter_release_ms", 60))))
    return f"alimiter=limit={limit_lin:.4f}:attack=5:release={release_ms}:level=false"


def _resolve_canvas_dims(aspect_ratio: str, upscale_4k: bool) -> tuple[int, int, int, int]:
    """Return (base_w, base_h, out_w, out_h) for 9:16, 16:9, or 2.39:1 cinema aspect ratios."""
    if aspect_ratio in ("16:9", "2.39:1"):
        base_w, base_h = 1920, 1080
        out_w, out_h = (3840, 2160) if upscale_4k else (1920, 1080)
        return base_w, base_h, out_w, out_h
    base_w, base_h = 1080, 1920
    out_w, out_h = (2160, 3840) if upscale_4k else (1080, 1920)
    return base_w, base_h, out_w, out_h


def _build_hook_vfx_filters(hook_vfx: str, base_w: int = 1080, base_h: int = 1920) -> list[str]:
    """Build After Effects opening hook VFX filters (first 0.3-0.6s)."""
    if hook_vfx == "camera_shake":
        sw = int(round(base_w * 1.065 / 2.0)) * 2
        sh = int(round(base_h * 1.065 / 2.0)) * 2
        return [
            f"scale={sw}:{sh}:flags=bicubic",
            f"crop={base_w}:{base_h}:x='(iw-{base_w})/2+if(lt(t,0.45),18*sin(t*55),0)':y='(ih-{base_h})/2+if(lt(t,0.45),14*cos(t*48),0)'",
        ]
    if hook_vfx == "white_flash":
        return ["fade=t=in:st=0:d=0.22:color=white"]
    if hook_vfx == "glitch_rgb":
        return ["chromashift=cbh=6:crh=-6:enable='lt(t,0.55)'"]
    if hook_vfx == "zoom_blur":
        return ["boxblur=8:2:enable='lt(t,0.28)'"]
    return []


def _compute_speed_ramp_segments(
    base_duration: float, ramp_mode: str, base_speed: float
) -> list[tuple[float, float, float]]:
    """Return piecewise (start, end, speed) segments if speed_ramp is enabled."""
    if ramp_mode == "none" or base_duration < 2.0:
        return []
    if ramp_mode == "fast_in":
        cut1 = min(1.5, round(base_duration * 0.35, 3))
        return [(0.0, cut1, 1.75), (cut1, base_duration, base_speed)]
    if ramp_mode == "hero_slowmo":
        c1 = round(base_duration * 0.33, 3)
        c2 = round(base_duration * 0.68, 3)
        return [(0.0, c1, base_speed), (c1, c2, 0.6), (c2, base_duration, base_speed)]
    if ramp_mode == "ramp_out":
        c1 = round(base_duration * 0.65, 3)
        return [(0.0, c1, base_speed), (c1, base_duration, 1.75)]
    return []


def _remap_time_for_ramp(t: float, segs: list[tuple[float, float, float]]) -> float:
    out_t = 0.0
    for s, e, spd in segs:
        if t <= s:
            break
        if t >= e:
            out_t += (e - s) / spd
        else:
            out_t += (t - s) / spd
            break
    return round(out_t, 3)


def _build_premiere_filters(
    effects: EditEffectsSettings,
    out_duration: float,
    clip_work_dir: Path,
    *,
    base_w: int = 1080,
    base_h: int = 1920,
    skip_sharpen: bool = False,
    allow_motion_zoom: bool = True,
    skip_fades: bool = False,
) -> list[str]:
    """Build Premiere Pro / After Effects / CapCut style post-processing video filters."""
    filters: list[str] = []
    if effects.preset != "clean":
        if effects.smart_zoom:
            filters.append(
                "scale=w='trunc(iw*(1+0.11*pow(sin(PI*mod(t,4.0)/4.0),2))/2)*2':h=-2:eval=frame,"
                f"crop={base_w}:{base_h}:(iw-{base_w})/2:(ih-{base_h})/2"
            )
        elif allow_motion_zoom and effects.motion_zoom:
            dur_expr = f"{max(1.0, out_duration):.3f}"
            filters.append(
                f"scale=w='trunc(iw*(1+0.055*min(1,t/{dur_expr}))/2)*2':h=-2:eval=frame,"
                f"crop={base_w}:{base_h}:(iw-{base_w})/2:(ih-{base_h})/2"
            )
        if effects.color_grade:
            filters.append(_build_color_grade_filter(effects.preset))
        if not skip_sharpen and effects.sharpen and effects.lumetri.sharpness <= 0.02:
            filters.append("cas=strength=0.35")
        if effects.vignette and effects.lumetri.vignette_strength <= 0.02:
            filters.append("vignette=PI/10")

    filters.extend(_build_lumetri_filters(effects.lumetri, clip_work_dir))

    if (
        not skip_fades
        and effects.preset != "clean"
        and effects.fade_transitions
        and out_duration >= 0.7
        and effects.hook_vfx != "white_flash"
    ):
        fade_out_st = max(0.25, out_duration - 0.24)
        filters.append(f"fade=t=in:st=0:d=0.22,fade=t=out:st={fade_out_st:.3f}:d=0.24")

    filters.extend(_build_hook_vfx_filters(effects.hook_vfx, base_w=base_w, base_h=base_h))

    capcut_f = _build_capcut_filter(effects.capcut_filter)
    if capcut_f:
        filters.append(capcut_f)
    return filters


def render_clip(
    job_id: str,
    clip_idx: int,
    clip: ClipItem,
    video_path: str,
    meta: dict,
    req: RenderRequest,
    progress_cb: Optional[Callable[[float, str], None]] = None,
    *,
    output_override_path: Optional[Path] = None,
    skip_music: bool = False,
    skip_fades: bool = False,
) -> dict:
    """Render a single clip (9:16, 16:9, or 2.39:1) MP4 and save to output/ or override path."""
    ffmpeg = find_ffmpeg()
    clip_work_dir = WORK_DIR / job_id / f"clip_{clip_idx}"
    clip_work_dir.mkdir(parents=True, exist_ok=True)
    aspect_ratio = getattr(req.crop, "aspect_ratio", "9:16") or "9:16"
    base_w, base_h, out_w, out_h = _resolve_canvas_dims(aspect_ratio, bool(req.crop.upscale_4k))

    clip_start = max(0.0, float(clip.start))
    clip_end = min(float(meta["duration"]), float(clip.end))
    clip_dur = max(0.2, clip_end - clip_start)
    has_audio = bool(meta.get("has_audio", True))

    # 1. Jump-cut silence detection & word timestamp mapping
    kept_segments: Optional[list[tuple[float, float]]] = None
    if req.silence.enabled and has_audio:
        if progress_cb:
            progress_cb(5.0, f"{clip.title}: поиск пауз...")
        silences = detect_silences(
            video_path,
            clip_start=clip_start,
            clip_end=clip_end,
            threshold_db=req.silence.threshold_db,
            min_duration=req.silence.min_duration,
        )
        kept_segments = compute_kept_segments(clip_dur, silences)
        clip_words = remap_words_for_segments(req.words, clip_start, clip_end, kept_segments)
        out_duration = sum(e - s for s, e in kept_segments)
    else:
        clip_words = [
            w.model_copy(
                update={
                    "start": round(max(0.0, w.start - clip_start), 3),
                    "end": round(min(clip_dur, w.end - clip_start), 3),
                }
            )
            for w in req.words
            if w.end > clip_start and w.start < clip_end
        ]
        out_duration = clip_dur

    speed = float(req.effects.speed or 1.0)
    ramp_segs = _compute_speed_ramp_segments(out_duration, req.effects.speed_ramp, speed)
    if ramp_segs:
        clip_words = [
            w.model_copy(
                update={
                    "start": _remap_time_for_ramp(w.start, ramp_segs),
                    "end": _remap_time_for_ramp(w.end, ramp_segs),
                }
            )
            for w in clip_words
        ]
        out_duration = sum((e - s) / spd for s, e, spd in ramp_segs)
    elif abs(speed - 1.0) > 0.01:
        clip_words = [
            w.model_copy(
                update={
                    "start": round(w.start / speed, 3),
                    "end": round(w.end / speed, 3),
                }
            )
            for w in clip_words
        ]
        out_duration = out_duration / speed

    out_duration = max(0.2, out_duration)

    # 2. Generate .ass subtitle & banner files inside pure-ASCII clip_work_dir
    ass_path = clip_work_dir / "subs.ass"
    has_subs = bool(req.subtitles_enabled and len(clip_words) > 0)
    if has_subs:
        generate_ass_subtitles(
            clip_words,
            req.subtitle_style,
            ass_path,
            play_res_x=base_w,
            play_res_y=base_h,
        )

    banner_path = clip_work_dir / "banner.ass"
    has_banner = bool(req.effects.banner_text and req.effects.banner_text.strip())
    if has_banner:
        generate_banner_ass(
            req.effects.banner_text,
            req.effects.banner_style,
            out_duration,
            banner_path,
            play_res_x=base_w,
            play_res_y=base_h,
            font_name=getattr(req.effects, "banner_font", "Montserrat ExtraBold"),
            animation=getattr(req.effects, "banner_animation", "fade_zoom"),
            color_hex=getattr(req.effects, "banner_color", "#FFFFFF"),
            stroke_hex=getattr(req.effects, "banner_stroke_color", "#000000"),
            stroke_width=getattr(req.effects, "banner_stroke_width", 4),
            letter_spacing=getattr(req.effects, "banner_letter_spacing", 0),
            scale_pct=getattr(req.effects, "banner_scale_pct", 100),
            uppercase=getattr(req.effects, "banner_uppercase", False),
            shadow=getattr(req.effects, "banner_shadow", True),
            x_pct=req.effects.banner_x_pct,
            y_pct=req.effects.banner_y_pct,
            width_pct=req.effects.banner_width_pct,
            font_size=req.effects.banner_font_size,
            rotation=req.effects.banner_rotation,
            auto_fit=req.effects.banner_auto_fit,
        )

    # 3. Compute framing filter expression
    src_w = int(meta["width"])
    src_h = int(meta["height"])
    mode = req.crop.mode
    if aspect_ratio in ("16:9", "2.39:1") and mode == "streamer_layout":
        mode = "center"
    x_ratio = (req.crop.x_offset + 1.0) * 0.5
    y_ratio = (req.crop.y_offset + 1.0) * 0.5
    zoom = max(1.0, float(req.crop.zoom or 1.0))

    if mode == "autotrack" and base_h > base_w:
        if progress_cb:
            progress_cb(15.0, f"{clip.title}: авто-трекинг объекта...")
        crop_x_expr = compute_autotrack_crop_x(
            video_path,
            clip_start=clip_start,
            clip_end=clip_end,
            src_w=src_w,
            src_h=src_h,
            kept_segments=kept_segments,
        )
    elif mode in ("center", "zoom_pan"):
        crop_x_expr = f"(iw-{base_w})*{x_ratio:.4f}"
    else:
        crop_x_expr = f"(iw-{base_w})/2"

    # 4. Build filter_complex script (written to ASCII file to avoid Windows CMD quoting/length limits)
    filter_parts: list[str] = []
    if kept_segments is not None and len(kept_segments) > 1:
        seg_inputs: list[str] = []
        for k, (ks, ke) in enumerate(kept_segments):
            seg_dur = max(0.02, ke - ks)
            filter_parts.append(f"[0:v]trim=start={ks:.3f}:end={ke:.3f},setpts=PTS-STARTPTS[vseg{k}]")
            if seg_dur > 0.05:
                fo_st = max(0.01, seg_dur - 0.015)
                filter_parts.append(
                    f"[0:a]atrim=start={ks:.3f}:end={ke:.3f},asetpts=PTS-STARTPTS,"
                    f"afade=t=in:st=0:d=0.015,afade=t=out:st={fo_st:.3f}:d=0.015[aseg{k}]"
                )
            else:
                filter_parts.append(f"[0:a]atrim=start={ks:.3f}:end={ke:.3f},asetpts=PTS-STARTPTS[aseg{k}]")
            seg_inputs.append(f"[vseg{k}][aseg{k}]")
        filter_parts.append(
            f"{''.join(seg_inputs)}concat=n={len(kept_segments)}:v=1:a=1[vbase][abase]"
        )
        v_label = "[vbase]"
        a_label = "[abase]"
    elif kept_segments is not None and len(kept_segments) == 1:
        ks, ke = kept_segments[0]
        filter_parts.append(f"[0:v]trim=start={ks:.3f}:end={ke:.3f},setpts=PTS-STARTPTS[vbase]")
        filter_parts.append(f"[0:a]atrim=start={ks:.3f}:end={ke:.3f},asetpts=PTS-STARTPTS[abase]")
        v_label = "[vbase]"
        a_label = "[abase]"
    else:
        v_label = "[0:v]"
        a_label = "[0:a]" if has_audio else ""

    safe_4k_cas = round(float(req.crop.upscale_sharpness) * 0.45, 2)

    # Canvas Framing (9:16, 16:9, or 2.39:1)
    if mode == "blur_bg":
        filter_parts.append(f"{v_label}split=2[vbg_src][vfg_src]")
        filter_parts.append(
            f"[vbg_src]scale={base_w}:{base_h}:force_original_aspect_ratio=increase,"
            f"crop={base_w}:{base_h},boxblur=30:6,eq=brightness=-0.11:saturation=1.12,"
            "gradfun=strength=1.5:radius=16[vbg]"
        )
        fg_sharp = ""
        if req.crop.upscale_4k and safe_4k_cas > 0.02:
            fg_sharp = f",cas=strength={safe_4k_cas:.2f}"
        elif req.effects.preset != "clean" and req.effects.sharpen:
            fg_sharp = ",cas=strength=0.30"

        if req.effects.preset != "clean" and req.effects.blur_frame_border:
            inner_w = base_w - 36
            inner_h = base_h - 40
            filter_parts.append(
                f"[vfg_src]scale={inner_w}:{inner_h}:force_original_aspect_ratio=decrease{fg_sharp},"
                "pad=iw+8:ih+8:4:4:color=white@0.22[vfg]"
            )
        else:
            filter_parts.append(
                f"[vfg_src]scale={base_w}:{base_h}:force_original_aspect_ratio=decrease{fg_sharp}[vfg]"
            )
        filter_parts.append("[vbg][vfg]overlay=(W-w)/2:(H-h)/2[vframed]")
    elif mode == "fit_black":
        filter_parts.append(
            f"{v_label}scale={base_w}:{base_h}:force_original_aspect_ratio=decrease,"
            f"pad={base_w}:{base_h}:(ow-iw)/2:(oh-ih)/2:black[vframed]"
        )
    elif mode == "split_top":
        half_h = base_h // 2
        filter_parts.append(f"{v_label}split=2[vtop_src][vbot_src]")
        filter_parts.append(
            f"[vtop_src]scale={base_w}:{half_h}:force_original_aspect_ratio=increase,"
            f"crop={base_w}:{half_h}:x='(iw-{base_w})*{x_ratio:.4f}':y='(ih-{half_h})*{y_ratio:.4f}'[vtop]"
        )
        filter_parts.append(
            f"[vbot_src]scale={base_w}:{half_h}:force_original_aspect_ratio=decrease,"
            f"pad={base_w}:{half_h}:(ow-iw)/2:(oh-ih)/2:black[vbot]"
        )
        filter_parts.append("[vtop][vbot]vstack=inputs=2[vframed]")
    elif mode == "streamer_layout":
        st_cfg = req.crop.streamer

        def _crop_box(rect_obj) -> tuple[int, int, int, int]:
            rx = max(0.0, min(0.95, float(rect_obj.x)))
            ry = max(0.0, min(0.95, float(rect_obj.y)))
            rw = max(0.05, min(1.0 - rx, float(rect_obj.w)))
            rh = max(0.05, min(1.0 - ry, float(rect_obj.h)))
            px = max(0, min(src_w - 4, int(round(rx * src_w / 2.0)) * 2))
            py = max(0, min(src_h - 4, int(round(ry * src_h / 2.0)) * 2))
            pw = max(4, min(src_w - px, int(round(rw * src_w / 2.0)) * 2))
            ph = max(4, min(src_h - py, int(round(rh * src_h / 2.0)) * 2))
            return px, py, pw, ph

        wx, wy, ww, wh = _crop_box(st_cfg.webcam_rect)
        cx, cy, cw, ch = _crop_box(st_cfg.content_rect)
        top_h = max(320, min(1280, int(round(1920 * float(st_cfg.split_ratio) / 2.0)) * 2))
        bot_h = 1920 - top_h

        switch_intervals: list[tuple[float, float]] = []
        if st_cfg.smart_switch:
            if progress_cb:
                progress_cb(15.0, f"{clip.title}: поиск пауз видео (переход на вебку)...")
            switch_intervals = compute_streamer_switch_intervals(
                video_path,
                clip_start=clip_start,
                clip_end=clip_end,
                webcam_rect=st_cfg.webcam_rect,
                content_rect=st_cfg.content_rect,
                pause_sensitivity=st_cfg.pause_sensitivity,
                kept_segments=kept_segments,
            )

        if switch_intervals:
            filter_parts.append(f"{v_label}split=3[vw_src][vc_src][vw_full_src]")
        else:
            filter_parts.append(f"{v_label}split=2[vw_src][vc_src]")

        filter_parts.append(
            f"[vw_src]crop={ww}:{wh}:{wx}:{wy},"
            f"scale=1080:{top_h}:force_original_aspect_ratio=increase,"
            f"crop=1080:{top_h}[vtop_cam]"
        )
        filter_parts.append(
            f"[vc_src]crop={cw}:{ch}:{cx}:{cy},"
            f"scale=1080:{bot_h}:force_original_aspect_ratio=increase,"
            f"crop=1080:{bot_h}[vbot_vid]"
        )

        if switch_intervals:
            filter_parts.append("[vtop_cam][vbot_vid]vstack=inputs=2[vsplit]")
            filter_parts.append(
                f"[vw_full_src]crop={ww}:{wh}:{wx}:{wy},"
                f"scale=1080:1920:force_original_aspect_ratio=increase,"
                f"crop=1080:1920[vcamfull]"
            )
            trans_d = float(st_cfg.transition_duration or 0.0)
            if st_cfg.transition_mode == "cut" or trans_d <= 0.04:
                en_expr = "+".join(f"between(t,{s:.2f},{e:.2f})" for s, e in switch_intervals)
                filter_parts.append(f"[vsplit][vcamfull]overlay=0:0:enable='{en_expr}'[vframed]")
            else:
                n_sw = len(switch_intervals)
                if n_sw > 1:
                    sp_lbls = "".join(f"[vcf{i}]" for i in range(n_sw))
                    filter_parts.append(f"[vcamfull]split={n_sw}{sp_lbls}")
                    cam_srcs = [f"[vcf{i}]" for i in range(n_sw)]
                else:
                    cam_srcs = ["[vcamfull]"]

                cur_base = "[vsplit]"
                for i, (s, e) in enumerate(switch_intervals):
                    seg_len = max(0.2, e - s)
                    d_fade = min(trans_d, seg_len * 0.42)
                    fo_st = max(s, e - d_fade)
                    filter_parts.append(
                        f"{cam_srcs[i]}trim=start={s:.2f}:end={e:.2f},format=yuva420p,"
                        f"fade=t=in:st={s:.2f}:d={d_fade:.2f}:alpha=1,"
                        f"fade=t=out:st={fo_st:.2f}:d={d_fade:.2f}:alpha=1[vcov{i}]"
                    )
                    out_lbl = "[vframed]" if i == n_sw - 1 else f"[vsw_tmp{i}]"
                    filter_parts.append(
                        f"{cur_base}[vcov{i}]overlay=0:0:eof_action=pass:enable='between(t,{s:.2f},{e:.2f})'{out_lbl}"
                    )
                    cur_base = out_lbl
        else:
            filter_parts.append("[vtop_cam][vbot_vid]vstack=inputs=2[vframed]")
    else:
        scale_chain = (
            f"{v_label}scale=w='if(gte(iw/ih,{base_w}/{base_h}),-2,{base_w})':"
            f"h='if(gte(iw/ih,{base_w}/{base_h}),{base_h},-2)'"
        )
        if zoom > 1.01 and not (mode == "autotrack" and base_h > base_w):
            scale_chain += f",scale=w='trunc(iw*{zoom:.3f}/2)*2':h='trunc(ih*{zoom:.3f}/2)*2'"
        y_expr = f"(ih-{base_h})*{y_ratio:.4f}" if mode in ("center", "zoom_pan") else f"(ih-{base_h})/2"
        filter_parts.append(f"{scale_chain},crop={base_w}:{base_h}:x='{crop_x_expr}':y='{y_expr}'[vframed]")

    # Speed Ramp / Mirror / Constant Speed / FPS / Premiere+AE+Lumetri+CapCut / Banner & ASS Subtitles
    v_cur = "[vframed]"
    if ramp_segs:
        n_r = len(ramp_segs)
        splits = "".join(f"[vr_in{i}]" for i in range(n_r))
        filter_parts.append(f"{v_cur}split={n_r}{splits}")
        r_outs = []
        for i, (rs, re_, rspd) in enumerate(ramp_segs):
            filter_parts.append(
                f"[vr_in{i}]trim=start={rs:.3f}:end={re_:.3f},setpts=(PTS-STARTPTS)/{rspd:.4f}[vr_out{i}]"
            )
            r_outs.append(f"[vr_out{i}]")
        filter_parts.append(f"{''.join(r_outs)}concat=n={n_r}:v=1:a=0[vramped]")
        v_cur = "[vramped]"

    target_fps = 60 if req.crop.upscale_4k else int(req.crop.fps)
    src_fps = float(meta.get("fps") or 30.0)

    post_filters: list[str] = []
    if req.crop.mirror:
        post_filters.append("hflip")
    if not ramp_segs and abs(speed - 1.0) > 0.01:
        post_filters.append(f"setpts=PTS/{speed:.4f}")
    use_opt_flow = bool(getattr(req.effects, "optical_flow_slowmo", False)) and (
        speed < 0.95 or req.effects.speed_ramp == "hero_slowmo"
    )
    if use_opt_flow:
        post_filters.append(
            f"minterpolate=fps={target_fps}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1"
        )
    elif target_fps == 60 and src_fps < 55.0:
        post_filters.append("framerate=fps=60:interp_start=0:interp_end=255:scene=8.2")
    else:
        post_filters.append(f"fps={target_fps}:round=near")
    post_filters.extend(
        _build_premiere_filters(
            req.effects,
            out_duration,
            clip_work_dir,
            base_w=base_w,
            base_h=base_h,
            skip_sharpen=(req.crop.upscale_4k or mode == "blur_bg"),
            allow_motion_zoom=(mode not in ("blur_bg", "streamer_layout")),
            skip_fades=skip_fades,
        )
    )

    grain_val = float(getattr(req.effects, "film_grain", 0.0) or 0.0)
    if grain_val > 0.02 and req.effects.capcut_filter != "film_grain":
        grain_str = int(round(2 + grain_val * 16))
        post_filters.append(f"noise=alls={grain_str}:allf=t+u")

    chroma_val = float(getattr(req.effects, "chromatic_aberration", 0.0) or 0.0)
    if chroma_val > 0.02:
        ca_px = max(1, int(round(chroma_val * 7)))
        post_filters.append(f"chromashift=cbh={ca_px}:crh=-{ca_px}")

    bloom_val = float(getattr(req.effects, "bloom_strength", 0.0) or 0.0)
    if bloom_val > 0.02:
        post_filters.append("format=yuv420p")
        filter_parts.append(f"{v_cur}{','.join(post_filters)}[vpreb]")
        sigma = 8.0 + bloom_val * 16.0
        opacity = 0.14 + bloom_val * 0.50
        filter_parts.append("[vpreb]split=2[vb_orig][vb_hi]")
        filter_parts.append(
            f"[vb_hi]lutyuv=y='if(gt(val,185),val,0)':u=128:v=128,gblur=sigma={sigma:.1f}[vb_glow]"
        )
        filter_parts.append(
            f"[vb_orig][vb_glow]blend=all_mode=screen:all_opacity={opacity:.2f}[vbloom]"
        )
        v_cur = "[vbloom]"
        post_filters = []

    # 4K Ultra Upscale BEFORE libass subtitles/banner so text renders in crisp native 4K
    if req.crop.upscale_4k:
        post_filters.append(f"scale={out_w}:{out_h}:flags=lanczos+accurate_rnd+full_chroma_int")
        if mode != "blur_bg" and safe_4k_cas > 0.02:
            post_filters.append(f"cas=strength={safe_4k_cas:.2f}")

    # 2.39:1 Anamorphic Cinema Letterbox bars
    if aspect_ratio == "2.39:1":
        post_filters.append(
            "drawbox=x=0:y=0:w=iw:h=trunc(ih*0.128):color=black@1:t=fill,"
            "drawbox=x=0:y=ih-trunc(ih*0.128):w=iw:h=trunc(ih*0.128):color=black@1:t=fill"
        )

    if has_subs:
        post_filters.append("ass=subs.ass")
    if has_banner:
        post_filters.append("ass=banner.ass")
    post_filters.append(f"setpts=N/({target_fps}*TB)")
    post_filters.append("format=yuv420p")
    filter_parts.append(f"{v_cur}{','.join(post_filters)}[vout]")

    # Audio mixer chain (CapCut Voice Volume, Speed/Ramp, Denoise, Essential Sound + DeEsser, -14 LUFS, Ducking, SFX)
    music_path = None if skip_music else _resolve_music_path(req.audio.music_id)
    voice_vol = float(req.audio.voice_volume)
    voice_muted = (not has_audio) or (voice_vol <= 0.005)

    if voice_muted:
        filter_parts.append(f"anullsrc=channel_layout=stereo:sample_rate=44100:d={out_duration:.3f}[asilent]")
        voice_out = "[asilent]"
    else:
        voice_out = a_label
        if kept_segments is not None:
            filter_parts.append(f"{voice_out}asetpts=N/SR/TB[aclean]")
            voice_out = "[aclean]"

        if ramp_segs:
            n_r = len(ramp_segs)
            asplits = "".join(f"[ar_in{i}]" for i in range(n_r))
            filter_parts.append(f"{voice_out}asplit={n_r}{asplits}")
            ar_outs = []
            for i, (rs, re_, rspd) in enumerate(ramp_segs):
                filter_parts.append(
                    f"[ar_in{i}]atrim=start={rs:.3f}:end={re_:.3f},asetpts=PTS-STARTPTS,atempo={rspd:.4f}[ar_out{i}]"
                )
                ar_outs.append(f"[ar_out{i}]")
            filter_parts.append(f"{''.join(ar_outs)}concat=n={n_r}:v=0:a=1[aramped]")
            voice_out = "[aramped]"
        elif abs(speed - 1.0) > 0.01:
            filter_parts.append(f"{voice_out}atempo={speed:.4f}[aspeed]")
            voice_out = "[aspeed]"

        voice_master = _build_voice_mastering_filters(req.audio, req.effects)
        if voice_master:
            filter_parts.append(f"{voice_out}{','.join(voice_master)}[aenh]")
            voice_out = "[aenh]"

        if abs(voice_vol - 1.0) > 0.01:
            filter_parts.append(f"{voice_out}volume={voice_vol:.3f}[avol]")
            voice_out = "[avol]"

        if req.audio.loudnorm:
            filter_parts.append(f"{voice_out}loudnorm=I=-14:TP=-1.0:LRA=11,aresample=48000,asetpts=N/SR/TB[avoice]")
            voice_out = "[avoice]"

        if not skip_fades and req.effects.preset != "clean" and req.effects.fade_transitions and out_duration >= 0.7:
            afade_out_st = max(0.25, out_duration - 0.24)
            filter_parts.append(
                f"{voice_out}afade=t=in:st=0:d=0.18,afade=t=out:st={afade_out_st:.3f}:d=0.24[afaded]"
            )
            voice_out = "[afaded]"

    next_input_idx = 1
    if music_path is not None:
        music_idx = next_input_idx
        next_input_idx += 1
        m_filters = [f"volume={req.audio.music_volume:.3f}"]
        stereo_w = float(getattr(req.audio, "music_stereo_width", 1.0) or 1.0)
        if abs(stereo_w - 1.0) > 0.04:
            m_filters.append(f"extrastereo=m={stereo_w:.2f}")
        if req.audio.music_fade and out_duration >= 1.0:
            mf_out = max(0.3, out_duration - 0.45)
            m_filters.append(f"afade=t=in:st=0:d=0.35,afade=t=out:st={mf_out:.3f}:d=0.45")
        filter_parts.append(f"[{music_idx}:a]{','.join(m_filters)}[amusic]")

        if req.audio.ducking and not voice_muted:
            filter_parts.append(
                f"{voice_out}asplit=2[av_main][av_sc];"
                "[amusic][av_sc]sidechaincompress=threshold=0.04:ratio=4:attack=25:release=250[aducked];"
                "[av_main][aducked]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amainbus]"
            )
        else:
            filter_parts.append(
                f"{voice_out}[amusic]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amainbus]"
            )
        main_bus = "[amainbus]"
    else:
        main_bus = voice_out

    # Mix viral SFX markers placed within [clip_start, clip_end]
    active_sfx_inputs: list[tuple[Path, float, float]] = []
    for marker in req.effects.sfx_markers:
        if clip_start - 0.05 <= marker.time <= clip_end + 0.05:
            rel_t = max(0.0, marker.time - clip_start)
            if ramp_segs:
                rel_t = _remap_time_for_ramp(rel_t, ramp_segs)
            elif abs(speed - 1.0) > 0.01:
                rel_t = rel_t / speed
            try:
                sfx_wav = ensure_sfx_file(marker.name)
                active_sfx_inputs.append((sfx_wav, min(out_duration, rel_t), float(marker.volume)))
            except ValueError:
                pass

    lim_filter = None if skip_music else _build_master_limiter_filter(req.audio)
    if active_sfx_inputs:
        mix_labels = [main_bus]
        for k, (_, rel_t, s_vol) in enumerate(active_sfx_inputs):
            sfx_idx = next_input_idx
            next_input_idx += 1
            delay_ms = max(0, int(round(rel_t * 1000)))
            filter_parts.append(
                f"[{sfx_idx}:a]aresample=48000,adelay={delay_ms}:all=1,volume={s_vol:.2f}[asfx{k}]"
            )
            mix_labels.append(f"[asfx{k}]")
        lim_suffix = f",{lim_filter}" if lim_filter else ""
        filter_parts.append(
            f"{''.join(mix_labels)}amix=inputs={len(mix_labels)}:duration=first:dropout_transition=0:normalize=0{lim_suffix}[aout]"
        )
    else:
        if lim_filter:
            filter_parts.append(f"{main_bus}{lim_filter}[aout]")
        elif main_bus != "[aout]":
            filter_parts.append(f"{main_bus}acopy[aout]")

    filter_graph = ";".join(filter_parts)
    (clip_work_dir / "filter.txt").write_text(filter_graph, encoding="utf-8")

    # 5. Execute FFmpeg into temp ASCII out.mp4, then move to output/
    temp_out = clip_work_dir / "out.mp4"
    def _build_encode_cmd(use_nvenc: bool) -> list[str]:
        base = [
            ffmpeg,
            "-y",
            "-ss",
            f"{clip_start:.3f}",
            "-t",
            f"{clip_dur:.3f}",
            "-i",
            str(Path(video_path).resolve()),
        ]
        if music_path is not None:
            base.extend(["-stream_loop", "-1", "-i", str(music_path.resolve())])
        for sfx_wav, _, _ in active_sfx_inputs:
            base.extend(["-i", str(sfx_wav.resolve())])

        gop = target_fps * 2
        base.extend(
            [
                "-filter_complex",
                filter_graph,
                "-map",
                "[vout]",
                "-map",
                "[aout]",
                "-fps_mode",
                "cfr",
                "-r",
                str(target_fps),
                "-video_track_timescale",
                str(target_fps * 1000),
            ]
        )

        if req.crop.upscale_4k:
            if use_nvenc:
                base.extend(
                    [
                        "-c:v",
                        "h264_nvenc",
                        "-preset",
                        "p5",
                        "-cq",
                        "18",
                        "-b:v",
                        "18M",
                        "-maxrate",
                        "24M",
                        "-bufsize",
                        "36M",
                        "-g",
                        str(gop),
                        "-bf",
                        "2",
                        "-profile:v",
                        "high",
                        "-color_primaries",
                        "bt709",
                        "-color_trc",
                        "bt709",
                        "-colorspace",
                        "bt709",
                    ]
                )
            else:
                base.extend(
                    [
                        "-c:v",
                        "libx264",
                        "-preset",
                        "fast",
                        "-crf",
                        "17",
                        "-maxrate",
                        "24M",
                        "-bufsize",
                        "36M",
                        "-g",
                        str(gop),
                        "-keyint_min",
                        str(gop),
                        "-sc_threshold",
                        "0",
                        "-bf",
                        "2",
                        "-profile:v",
                        "high",
                        "-color_primaries",
                        "bt709",
                        "-color_trc",
                        "bt709",
                        "-colorspace",
                        "bt709",
                    ]
                )
            audio_br = "256k"
        else:
            base.extend(
                [
                    "-c:v",
                    "libx264",
                    "-preset",
                    "fast",
                    "-crf",
                    "20",
                    "-g",
                    str(gop),
                    "-bf",
                    "2",
                ]
            )
            audio_br = "192k"

        base.extend(
            [
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                audio_br,
                "-movflags",
                "+faststart",
                "-progress",
                "pipe:1",
                "-nostats",
                "out.mp4",
            ]
        )
        return base

    def _run_encode(cmd_args: list[str], mode_str: str) -> int:
        if progress_cb:
            progress_cb(25.0, f"{clip.title}: {mode_str}...")
        with ffmpeg_log_path.open("w", encoding="utf-8", errors="replace") as log_f:
            proc = subprocess.Popen(
                cmd_args,
                cwd=str(clip_work_dir),
                stdout=subprocess.PIPE,
                stderr=log_f,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
            if proc.stdout:
                for line in proc.stdout:
                    m = _OUT_TIME_US_RE.search(line.strip())
                    if m and progress_cb:
                        done_sec = int(m.group(1)) / 1_000_000.0
                        pct = min(98.0, 25.0 + (done_sec / out_duration) * 73.0)
                        progress_cb(pct, f"{clip.title}: {mode_str} ({pct:.0f}%)")
            return proc.wait()

    ffmpeg_log_path = clip_work_dir / "ffmpeg.log"
    use_gpu = bool(req.crop.upscale_4k and _nvenc_available())
    render_label = (
        f"рендер 4K Ultra {out_w}×{out_h} 60 FPS ({'GPU NVENC' if use_gpu else 'CPU'})"
        if req.crop.upscale_4k
        else f"рендер FFmpeg ({out_w}×{out_h} {target_fps} FPS)"
    )

    ret = _run_encode(_build_encode_cmd(use_gpu), render_label)
    if (ret != 0 or not temp_out.is_file()) and use_gpu:
        logger.warning("NVENC 4K encode failed (code %s); retrying with libx264 CPU fallback", ret)
        temp_out.unlink(missing_ok=True)
        ret = _run_encode(
            _build_encode_cmd(False),
            f"рендер 4K Ultra {out_w}×{out_h} 60 FPS (CPU fallback)",
        )

    if ret != 0 or not temp_out.is_file():
        stderr_text = ffmpeg_log_path.read_text(encoding="utf-8", errors="replace") if ffmpeg_log_path.is_file() else ""
        raise RuntimeError(f"FFmpeg render failed (code {ret}): {stderr_text[-1200:]}")

    if output_override_path is not None:
        output_override_path.parent.mkdir(parents=True, exist_ok=True)
        shutil.move(str(temp_out), str(output_override_path))
        final_path = output_override_path
        out_filename = output_override_path.name
    else:
        safe_title = _sanitize_filename(clip.title)
        out_filename = f"{job_id[:6]}_{clip_idx:02d}_{safe_title}.mp4"
        final_path = OUTPUT_DIR / out_filename
        shutil.move(str(temp_out), str(final_path))

    if progress_cb:
        progress_cb(100.0, f"{clip.title}: готово!")

    return {
        "clip_id": clip.id,
        "title": clip.title,
        "filename": out_filename,
        "download_url": f"/api/download/{quote(out_filename)}",
        "duration": round(out_duration, 2),
        "ass_path": str(ass_path) if has_subs else None,
    }


def _render_title_card_part(
    title_text: str,
    duration: float,
    out_path: Path,
    *,
    base_w: int,
    base_h: int,
    out_w: int,
    out_h: int,
    target_fps: int,
    font_name: str = "Georgia",
) -> Path:
    """Render a black AAA cinematic Title Card clip matching trailer resolution & fps."""
    ffmpeg = find_ffmpeg()
    work_dir = out_path.parent / f"{out_path.stem}_card"
    work_dir.mkdir(parents=True, exist_ok=True)
    ass_file = work_dir / "title.ass"
    generate_title_card_ass(
        title_text,
        duration,
        ass_file,
        play_res_x=base_w,
        play_res_y=base_h,
        font_name=font_name or "Georgia",
    )

    vf_parts = [f"scale={out_w}:{out_h}:flags=lanczos"] if (out_w != base_w or out_h != base_h) else []
    vf_parts.extend(["ass=title.ass", "format=yuv420p"])
    cmd = [
        ffmpeg,
        "-y",
        "-f",
        "lavfi",
        "-i",
        f"color=c=black:s={base_w}x{base_h}:r={target_fps}:d={duration:.3f}",
        "-f",
        "lavfi",
        "-i",
        f"anullsrc=channel_layout=stereo:sample_rate=48000:d={duration:.3f}",
        "-vf",
        ",".join(vf_parts),
        "-c:v",
        "libx264",
        "-preset",
        "fast",
        "-crf",
        "17",
        "-pix_fmt",
        "yuv420p",
        "-fps_mode",
        "cfr",
        "-r",
        str(target_fps),
        "-c:a",
        "aac",
        "-b:a",
        "192k",
        "-shortest",
        out_path.name,
    ]
    out_tmp = work_dir / out_path.name
    proc = subprocess.run(cmd, cwd=str(work_dir), capture_output=True, text=True, encoding="utf-8", errors="replace")
    if proc.returncode != 0 or not out_tmp.is_file():
        raise RuntimeError(f"Title card render failed: {proc.stderr[-800:]}")
    shutil.move(str(out_tmp), str(out_path))
    return out_path


def render_trailer(
    job_id: str,
    clips: list[ClipItem],
    video_path: str,
    meta: dict,
    req: RenderRequest,
    progress_cb: Optional[Callable[[float, str], None]] = None,
) -> dict:
    """Stage 1 AAA Trailer Engine: beat-sync clip trimming, Intro/Outro Title Cards, xfade transitions & continuous soundtrack."""
    ffmpeg = find_ffmpeg()
    trailer_dir = WORK_DIR / job_id / "trailer"
    trailer_dir.mkdir(parents=True, exist_ok=True)

    aspect_ratio = getattr(req.crop, "aspect_ratio", "9:16") or "9:16"
    base_w, base_h, out_w, out_h = _resolve_canvas_dims(aspect_ratio, bool(req.crop.upscale_4k))
    target_fps = 60 if req.crop.upscale_4k else int(req.crop.fps)
    music_path = _resolve_music_path(req.audio.music_id)

    # Optional Beat-Sync: snap clip durations to musical beat intervals from uploaded soundtrack
    working_clips = [c.model_copy() for c in clips]
    if req.trailer.beat_sync and music_path is not None:
        if progress_cb:
            progress_cb(3.0, "Beat-Sync: анализ ритма музыки для склеек...")
        beats = detect_music_beats(str(music_path))
        if len(beats) >= 4:
            intervals = [beats[i + 1] - beats[i] for i in range(len(beats) - 1) if beats[i + 1] > beats[i]]
            beat_sec = float(sorted(intervals)[len(intervals) // 2]) if intervals else 0.5
            beat_sec = max(0.3, min(1.5, beat_sec))
            bar_sec = beat_sec * 4.0
            for wc in working_clips:
                raw_d = max(1.0, wc.end - wc.start)
                snapped = round(raw_d / bar_sec) * bar_sec
                if snapped < 1.2:
                    snapped = max(1.2, round(raw_d / beat_sec) * beat_sec)
                if 1.0 <= snapped <= raw_d:
                    wc.end = round(wc.start + snapped, 2)

    part_paths: list[Path] = []
    title_font = getattr(req.effects, "banner_font", "Georgia") or "Georgia"

    # 1. Optional Intro AAA Title Card
    if req.trailer.intro_title and req.trailer.intro_title.strip():
        if progress_cb:
            progress_cb(6.0, "Рендер вступительной титр-карты (Intro)...")
        intro_mp4 = trailer_dir / "00_intro.mp4"
        _render_title_card_part(
            req.trailer.intro_title,
            2.4,
            intro_mp4,
            base_w=base_w,
            base_h=base_h,
            out_w=out_w,
            out_h=out_h,
            target_fps=target_fps,
            font_name=title_font,
        )
        part_paths.append(intro_mp4)

    # 2. Render each selected clip cleanly (continuous music mixed at trailer assembly stage)
    n_clips = len(working_clips)
    for idx, clip in enumerate(working_clips, start=1):
        base_p = 8.0 + ((idx - 1) / max(1, n_clips)) * 62.0
        span_p = 62.0 / max(1, n_clips)

        def _part_cb(pct: float, msg: str, b=base_p, s=span_p) -> None:
            if progress_cb:
                progress_cb(b + (pct / 100.0) * s, f"[Сцена {idx}/{n_clips}] {msg}")

        part_mp4 = trailer_dir / f"scene_{idx:02d}.mp4"
        render_clip(
            job_id=job_id,
            clip_idx=idx,
            clip=clip,
            video_path=video_path,
            meta=meta,
            req=req,
            progress_cb=_part_cb,
            output_override_path=part_mp4,
            skip_music=True,
            skip_fades=(req.trailer.transition != "cut"),
        )
        part_paths.append(part_mp4)

    # 3. Optional Outro AAA Title Card
    if req.trailer.outro_title and req.trailer.outro_title.strip():
        if progress_cb:
            progress_cb(72.0, "Рендер финальной титр-карты (Outro)...")
        outro_mp4 = trailer_dir / "99_outro.mp4"
        _render_title_card_part(
            req.trailer.outro_title,
            2.8,
            outro_mp4,
            base_w=base_w,
            base_h=base_h,
            out_w=out_w,
            out_h=out_h,
            target_fps=target_fps,
            font_name=title_font,
        )
        part_paths.append(outro_mp4)

    if progress_cb:
        progress_cb(75.0, "Сборка AAA-трейлера и переходов (xfade)...")

    part_durs = [max(0.5, float(probe_video(str(p))["duration"])) for p in part_paths]
    trans_map = {
        "dip_black": "fadeblack",
        "fade": "fade",
        "flash": "fadewhite",
        "zoom_in": "zoomin",
        "wipe_left": "wipeleft",
    }
    xfade_name = trans_map.get(req.trailer.transition)
    min_part = min(part_durs) if part_durs else 1.0
    trans_d = min(float(req.trailer.transition_duration or 0.35), min_part * 0.4)

    filter_parts: list[str] = []
    n_parts = len(part_paths)
    transition_offsets: list[float] = []

    if n_parts == 1:
        filter_parts.append("[0:v]setpts=PTS-STARTPTS[vtrailer]")
        filter_parts.append("[0:a]aresample=48000,asetpts=PTS-STARTPTS[atrailer]")
        total_dur = part_durs[0]
    elif xfade_name and trans_d >= 0.08:
        for i in range(n_parts):
            filter_parts.append(f"[{i}:v]setpts=PTS-STARTPTS,fps={target_fps}:round=near,format=yuv420p[vin{i}]")
            filter_parts.append(f"[{i}:a]aresample=48000,asetpts=PTS-STARTPTS[ain{i}]")

        v_prev = "[vin0]"
        a_prev = "[ain0]"
        cum_dur = part_durs[0]
        for i in range(1, n_parts):
            offset = max(0.05, cum_dur - trans_d)
            transition_offsets.append(offset)
            v_next = "[vtrailer]" if i == n_parts - 1 else f"[vx{i}]"
            a_next = "[atrailer]" if i == n_parts - 1 else f"[ax{i}]"
            filter_parts.append(
                f"{v_prev}[vin{i}]xfade=transition={xfade_name}:duration={trans_d:.3f}:offset={offset:.3f}{v_next}"
            )
            filter_parts.append(f"{a_prev}[ain{i}]acrossfade=d={trans_d:.3f}:c1=tri:c2=tri{a_next}")
            v_prev = v_next
            a_prev = a_next
            cum_dur = offset + part_durs[i]
        total_dur = max(0.5, cum_dur)
    else:
        ins = "".join(f"[{i}:v][{i}:a]" for i in range(n_parts))
        filter_parts.append(f"{ins}concat=n={n_parts}:v=1:a=1[vtrailer][atrailer]")
        run_t = 0.0
        for d in part_durs[:-1]:
            run_t += d
            transition_offsets.append(run_t)
        total_dur = sum(part_durs)

    # Mix continuous soundtrack + optional Low-Pass Intro Sweep
    next_in_idx = n_parts
    if music_path is not None:
        m_idx = next_in_idx
        next_in_idx += 1
        m_filters = [
            f"atrim=0:{total_dur:.3f}",
            "asetpts=PTS-STARTPTS",
            "aresample=48000",
            f"volume={req.audio.music_volume:.3f}",
        ]
        stereo_w = float(getattr(req.audio, "music_stereo_width", 1.0) or 1.0)
        if abs(stereo_w - 1.0) > 0.04:
            m_filters.append(f"extrastereo=m={stereo_w:.2f}")
        if req.audio.music_fade and total_dur >= 1.2:
            mf_out = max(0.3, total_dur - 0.6)
            m_filters.append(f"afade=t=in:st=0:d=0.45,afade=t=out:st={mf_out:.3f}:d=0.6")

        filter_parts.append(f"[{m_idx}:a]{','.join(m_filters)}[amusic_raw]")
        sweep_t = min(3.0, transition_offsets[0] if transition_offsets else total_dur * 0.35)
        if getattr(req.trailer, "lowpass_intro", False) and sweep_t >= 0.8 and total_dur > sweep_t + 0.6:
            lp_end = min(total_dur - 0.3, sweep_t + 0.25)
            filter_parts.append("[amusic_raw]asplit=2[amlp_a][amlp_b]")
            filter_parts.append(
                f"[amlp_a]atrim=0:{lp_end:.3f},asetpts=PTS-STARTPTS,lowpass=f=650[am_lp]"
            )
            filter_parts.append(
                f"[amlp_b]atrim={sweep_t:.3f}:{total_dur:.3f},asetpts=PTS-STARTPTS[am_full]"
            )
            filter_parts.append("[am_lp][am_full]acrossfade=d=0.25:c1=tri:c2=tri[amusic]")
        else:
            filter_parts.append("[amusic_raw]acopy[amusic]")

        if req.audio.ducking:
            filter_parts.append(
                "[atrailer]asplit=2[at_main][at_sc];"
                "[amusic][at_sc]sidechaincompress=threshold=0.04:ratio=4:attack=25:release=280[aducked];"
                "[at_main][aducked]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amix_base]"
            )
        else:
            filter_parts.append(
                "[atrailer][amusic]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amix_base]"
            )
        audio_bus = "[amix_base]"
    else:
        audio_bus = "[atrailer]"

    # Auto Trailer Sound Design (Riser, Braaam, Whoosh, Impact Hit, Sub-Drop on cuts)
    auto_sfx_inputs: list[tuple[Path, float, float]] = []
    if getattr(req.trailer, "auto_sfx", False) and transition_offsets:
        first_off = transition_offsets[0]
        if first_off >= 0.6:
            auto_sfx_inputs.append((ensure_sfx_file("riser"), max(0.0, first_off - 1.35), 0.65))
        auto_sfx_inputs.append((ensure_sfx_file("braaam"), first_off, 0.72))
        for k, off in enumerate(transition_offsets[1:-1]):
            sfx_name = "whoosh" if k % 2 == 0 else "impact_hit"
            auto_sfx_inputs.append((ensure_sfx_file(sfx_name), max(0.0, off - 0.08), 0.58))
        if len(transition_offsets) >= 2:
            auto_sfx_inputs.append((ensure_sfx_file("sub_drop"), transition_offsets[-1], 0.74))

    trailer_lim = _build_master_limiter_filter(req.audio)
    lim_suffix = f",{trailer_lim}" if trailer_lim else ""
    if auto_sfx_inputs:
        mix_labels = [audio_bus]
        for k, (_, s_time, s_vol) in enumerate(auto_sfx_inputs):
            s_idx = next_in_idx
            next_in_idx += 1
            delay_ms = max(0, int(round(s_time * 1000)))
            filter_parts.append(
                f"[{s_idx}:a]aresample=48000,adelay={delay_ms}:all=1,volume={s_vol:.2f}[atsfx{k}]"
            )
            mix_labels.append(f"[atsfx{k}]")
        filter_parts.append(
            f"{''.join(mix_labels)}amix=inputs={len(mix_labels)}:duration=first:dropout_transition=0:normalize=0,"
            f"loudnorm=I=-14:TP=-1.0:LRA=11{lim_suffix}[aout]"
        )
    elif music_path is not None:
        filter_parts.append(f"{audio_bus}loudnorm=I=-14:TP=-1.0:LRA=11{lim_suffix}[aout]")
    elif trailer_lim:
        filter_parts.append(f"{audio_bus}{trailer_lim}[aout]")
    else:
        filter_parts.append(f"{audio_bus}acopy[aout]")

    filter_parts.append(f"[vtrailer]setpts=N/({target_fps}*TB),format=yuv420p[vout]")
    filter_graph = ";".join(filter_parts)
    (trailer_dir / "trailer_filter.txt").write_text(filter_graph, encoding="utf-8")

    aspect_tag = aspect_ratio.replace(":", "x")
    out_filename = f"{job_id[:6]}_TRAILER_{aspect_tag}.mp4"
    temp_out = trailer_dir / out_filename

    cmd: list[str] = [ffmpeg, "-y"]
    for p in part_paths:
        cmd.extend(["-i", str(p.resolve())])
    if music_path is not None:
        cmd.extend(["-stream_loop", "-1", "-i", str(music_path.resolve())])
    for sfx_wav, _, _ in auto_sfx_inputs:
        cmd.extend(["-i", str(sfx_wav.resolve())])

    use_nvenc = bool(req.crop.upscale_4k and _nvenc_available())
    gop = target_fps * 2
    cmd.extend(
        [
            "-filter_complex",
            filter_graph,
            "-map",
            "[vout]",
            "-map",
            "[aout]",
            "-fps_mode",
            "cfr",
            "-r",
            str(target_fps),
            "-video_track_timescale",
            str(target_fps * 1000),
            "-c:v",
            "h264_nvenc" if use_nvenc else "libx264",
            "-preset",
            "p5" if use_nvenc else "fast",
            *(["-cq", "18", "-b:v", "18M", "-maxrate", "24M", "-bufsize", "36M"] if req.crop.upscale_4k and use_nvenc else ["-crf", "18"]),
            "-g",
            str(gop),
            "-bf",
            "2",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "256k" if req.crop.upscale_4k else "192k",
            "-movflags",
            "+faststart",
            "-progress",
            "pipe:1",
            "-nostats",
            out_filename,
        ]
    )

    log_path = trailer_dir / "trailer_ffmpeg.log"
    with log_path.open("w", encoding="utf-8", errors="replace") as log_f:
        proc = subprocess.Popen(
            cmd,
            cwd=str(trailer_dir),
            stdout=subprocess.PIPE,
            stderr=log_f,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if proc.stdout:
            for line in proc.stdout:
                m = _OUT_TIME_US_RE.search(line.strip())
                if m and progress_cb:
                    done_sec = int(m.group(1)) / 1_000_000.0
                    pct = min(98.0, 75.0 + (done_sec / max(0.5, total_dur)) * 23.0)
                    progress_cb(pct, f"Финальный экспорт трейлера ({pct:.0f}%)...")
        ret = proc.wait()

    if ret != 0 or not temp_out.is_file():
        err = log_path.read_text(encoding="utf-8", errors="replace") if log_path.is_file() else ""
        raise RuntimeError(f"Trailer assembly failed (code {ret}): {err[-1200:]}")

    final_path = OUTPUT_DIR / out_filename
    shutil.move(str(temp_out), str(final_path))
    if progress_cb:
        progress_cb(100.0, "AAA Трейлер готов!")

    return {
        "clip_id": "trailer",
        "title": f"AAA Трейлер ({aspect_ratio})",
        "filename": out_filename,
        "download_url": f"/api/download/{quote(out_filename)}",
        "duration": round(total_dur, 2),
        "ass_path": None,
    }

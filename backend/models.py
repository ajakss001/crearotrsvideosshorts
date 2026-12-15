"""Pydantic schemas for ShortCut Studio API requests and responses."""

from __future__ import annotations

from typing import Literal, Optional
from pydantic import BaseModel, Field


class WordItem(BaseModel):
    """Single transcribed word with start/end timestamps in seconds."""

    start: float
    end: float
    word: str


class ClipItem(BaseModel):
    """Candidate or user-adjusted clip interval."""

    id: str
    title: str
    start: float
    end: float
    score: float = 0.0
    reason: str = ""
    selected: bool = True


class SubtitleSegmentOverride(BaseModel):
    """Per-segment custom position/scale/rotation override for subtitles."""

    group_index: int
    x_pct: float = Field(default=0.5, ge=0.05, le=0.95)
    y_pct: float = Field(default=0.82, ge=0.05, le=0.95)
    font_size: Optional[int] = Field(default=None, ge=20, le=160)
    rotation: float = Field(default=0.0, ge=-45.0, le=45.0)


class SubtitleStyle(BaseModel):
    """Visual styling and free-position options for CapCut/Premiere-style ASS subtitles."""

    font_name: str = "Montserrat ExtraBold"
    font_size: int = Field(default=68, ge=20, le=160)
    position: Literal["bottom", "center", "top", "custom"] = "bottom"
    x_pct: float = Field(default=0.5, ge=0.05, le=0.95)
    y_pct: float = Field(default=0.82, ge=0.05, le=0.95)
    box_width_pct: float = Field(default=0.86, ge=0.35, le=0.98)
    rotation: float = Field(default=0.0, ge=-45.0, le=45.0)
    auto_fit: bool = True
    highlight_color: Literal["yellow", "red", "green", "white"] = "yellow"
    words_per_group: int = Field(default=3, ge=1, le=8)
    pop_animation: bool = True
    viral_preset: Literal["default", "hormozi", "mrbeast", "neon_glow", "pop_bounce"] = "default"
    auto_emoji: bool = False
    apply_scope: Literal["all", "segment"] = "all"
    segment_overrides: list[SubtitleSegmentOverride] = Field(default_factory=list)
    letter_spacing: int = Field(default=0, ge=-2, le=20)
    text_animation: Literal["pop", "typewriter", "fade_up", "none"] = "pop"


class NormRect(BaseModel):
    """Normalized [0..1] crop rectangle inside source 16:9 frame."""

    x: float = Field(default=0.0, ge=0.0, le=1.0)
    y: float = Field(default=0.0, ge=0.0, le=1.0)
    w: float = Field(default=1.0, ge=0.05, le=1.0)
    h: float = Field(default=1.0, ge=0.05, le=1.0)


class StreamerLayoutSettings(BaseModel):
    """Twitch-style Webcam + Video vertical layout and smart pause-to-webcam switching."""

    webcam_rect: NormRect = Field(default_factory=lambda: NormRect(x=0.02, y=0.04, w=0.30, h=0.38))
    content_rect: NormRect = Field(default_factory=lambda: NormRect(x=0.16, y=0.04, w=0.68, h=0.92))
    split_ratio: float = Field(default=0.38, ge=0.20, le=0.65)
    smart_switch: bool = True
    transition_mode: Literal["cut", "smooth"] = "smooth"
    transition_duration: float = Field(default=0.35, ge=0.0, le=1.2)
    pause_sensitivity: float = Field(default=2.4, ge=0.5, le=12.0)


class CropSettings(BaseModel):
    """Framing, aspect ratio (9:16, 16:9, 2.39:1), zoom/pan, mirror, 4K upscale, and output framerate settings."""

    aspect_ratio: Literal["9:16", "16:9", "2.39:1"] = "9:16"
    mode: Literal[
        "center", "autotrack", "blur_bg", "fit_black", "split_top", "zoom_pan", "streamer_layout"
    ] = "center"
    x_offset: float = Field(default=0.0, ge=-1.0, le=1.0)
    y_offset: float = Field(default=0.0, ge=-1.0, le=1.0)
    zoom: float = Field(default=1.0, ge=1.0, le=2.5)
    mirror: bool = False
    fps: Literal[30, 60] = 30
    upscale_4k: bool = False
    upscale_sharpness: float = Field(default=0.35, ge=0.0, le=1.0)
    streamer: StreamerLayoutSettings = Field(default_factory=StreamerLayoutSettings)


class SilenceSettings(BaseModel):
    """Jump-cut silence removal settings."""

    enabled: bool = False
    threshold_db: float = Field(default=-35.0, ge=-60.0, le=-10.0)
    min_duration: float = Field(default=0.45, ge=0.15, le=3.0)


class AudioSettings(BaseModel):
    """Full CapCut + Pro Mastering Studio audio mixer settings."""

    audio_preset: Literal["custom", "podcast_warm", "youtube_clear", "gaming_stream", "cinema_trailer"] = "youtube_clear"
    loudnorm: bool = True
    voice_volume: float = Field(default=1.0, ge=0.0, le=2.0)
    denoise: bool = False
    ducking: bool = True
    music_fade: bool = True
    music_id: Optional[str] = None
    music_volume: float = Field(default=0.12, ge=0.0, le=1.0)
    music_stereo_width: float = Field(default=1.0, ge=0.5, le=2.0)
    limiter_enabled: bool = True
    limiter_ceiling_db: float = Field(default=-1.0, ge=-6.0, le=-0.1)
    limiter_release_ms: int = Field(default=60, ge=10, le=300)
    compressor_mode: Literal["off", "soft", "punchy", "broadcast"] = "soft"
    noise_gate_enabled: bool = False
    noise_gate_db: float = Field(default=-42.0, ge=-65.0, le=-20.0)
    deesser_amount: float = Field(default=0.25, ge=0.0, le=1.0)
    eq_bass_db: float = Field(default=0.0, ge=-8.0, le=8.0)
    eq_mid_db: float = Field(default=0.0, ge=-8.0, le=8.0)
    eq_presence_db: float = Field(default=0.0, ge=-8.0, le=8.0)
    warmth: float = Field(default=0.0, ge=0.0, le=1.0)


class LLMSettings(BaseModel):
    """Optional LLM hook selection configuration."""

    provider: Literal["none", "ollama", "openai", "gemini"] = "none"
    base_url: str = "http://localhost:11434"
    model: str = "llama3.1"
    api_key: str = ""


class LumetriSettings(BaseModel):
    """Premiere Pro Lumetri-style color grading sliders and optional .cube LUT."""

    preset: Literal["none", "crisp_clean", "moody_dark", "teal_orange", "warm_film"] = "none"
    exposure: float = Field(default=0.0, ge=-0.35, le=0.35)
    contrast: float = Field(default=1.0, ge=0.65, le=1.55)
    saturation: float = Field(default=1.0, ge=0.0, le=2.0)
    temperature: float = Field(default=0.0, ge=-0.25, le=0.25)
    sharpness: float = Field(default=0.0, ge=0.0, le=1.0)
    vignette_strength: float = Field(default=0.0, ge=0.0, le=0.5)
    lut_id: Optional[str] = None


class SfxMarker(BaseModel):
    """Viral & AAA trailer sound effect placed at a clip-relative or project timestamp."""

    id: str
    name: Literal[
        "whoosh",
        "pop",
        "riser",
        "boom",
        "glitch",
        "shutter",
        "braaam",
        "sub_drop",
        "heartbeat",
        "impact_hit",
    ]
    time: float = Field(ge=0.0)
    volume: float = Field(default=0.75, ge=0.05, le=1.5)


class EditEffectsSettings(BaseModel):
    """Premiere Pro, After Effects & CapCut style post-processing presets and toggles."""

    preset: Literal["clean", "pro_reels", "gaming_punch", "cinema"] = "pro_reels"
    color_grade: bool = True
    sharpen: bool = True
    motion_zoom: bool = True
    smart_zoom: bool = False
    vignette: bool = False
    fade_transitions: bool = True
    voice_enhance: bool = True
    blur_frame_border: bool = True
    speed: float = Field(default=1.0, ge=0.5, le=2.0)
    speed_ramp: Literal["none", "fast_in", "hero_slowmo", "ramp_out"] = "none"
    hook_vfx: Literal["none", "camera_shake", "white_flash", "glitch_rgb", "zoom_blur"] = "none"
    capcut_filter: Literal["none", "warm_sunset", "cold_ice", "bw_noir", "vhs_rgb", "film_grain"] = "none"
    banner_text: str = ""
    banner_style: Literal["white_box", "yellow_box", "red_box", "clean_text", "cinema_glass", "neon_glow"] = "white_box"
    banner_font: str = "Montserrat ExtraBold"
    banner_animation: Literal[
        "none", "typewriter", "fade_zoom", "pop_in", "slide_up", "glitch_in", "cinema_tracking"
    ] = "fade_zoom"
    banner_color: str = "#FFFFFF"
    banner_stroke_color: str = "#000000"
    banner_stroke_width: int = Field(default=4, ge=0, le=14)
    banner_letter_spacing: int = Field(default=0, ge=-2, le=24)
    banner_scale_pct: int = Field(default=100, ge=50, le=200)
    banner_uppercase: bool = False
    banner_shadow: bool = True
    banner_x_pct: float = Field(default=0.5, ge=0.05, le=0.95)
    banner_y_pct: float = Field(default=0.14, ge=0.04, le=0.95)
    banner_width_pct: float = Field(default=0.86, ge=0.35, le=0.98)
    banner_font_size: int = Field(default=44, ge=20, le=120)
    banner_rotation: float = Field(default=0.0, ge=-45.0, le=45.0)
    banner_auto_fit: bool = True
    bloom_strength: float = Field(default=0.0, ge=0.0, le=1.0)
    film_grain: float = Field(default=0.0, ge=0.0, le=1.0)
    chromatic_aberration: float = Field(default=0.0, ge=0.0, le=1.0)
    optical_flow_slowmo: bool = False
    lumetri: LumetriSettings = Field(default_factory=LumetriSettings)
    sfx_markers: list[SfxMarker] = Field(default_factory=list)


class HookAnalyzeRequest(BaseModel):
    """Request payload for deep offline Hook & Retention analysis of a clip."""

    project_id: str
    clip_start: float = Field(ge=0.0)
    clip_end: float = Field(gt=0.0)
    words: list[WordItem] = Field(default_factory=list)
    banner_text: str = ""


class StreamerPreviewRequest(BaseModel):
    """Request payload for previewing smart pause-to-webcam switch intervals."""

    project_id: str
    clip_start: float = Field(ge=0.0)
    clip_end: float = Field(gt=0.0)
    streamer: StreamerLayoutSettings = Field(default_factory=StreamerLayoutSettings)


class AnalyzeRequest(BaseModel):
    """Request payload for video highlight discovery and optional Whisper transcription."""

    project_id: str
    preset: Literal["gameplay", "talking", "trailer"] = "talking"
    enable_subtitles: bool = True
    model_size: Literal["small", "medium", "large-v3"] = "small"
    language: Literal["auto", "ru", "en"] = "auto"
    llm: LLMSettings = Field(default_factory=LLMSettings)


class LocalPathRequest(BaseModel):
    """Request payload to open an existing local video file without copying it."""

    path: str


class TranscribeRequest(BaseModel):
    """Request payload for running Whisper transcription separately inside Studio."""

    project_id: str
    model_size: Literal["small", "medium", "large-v3"] = "small"
    language: Literal["auto", "ru", "en"] = "auto"


class TrailerSettings(BaseModel):
    """AAA Trailer Engine settings (merge clips, xfade transitions, beat-sync, title cards, sound design)."""

    merge_clips: bool = False
    transition: Literal["cut", "dip_black", "fade", "flash", "zoom_in", "wipe_left"] = "dip_black"
    transition_duration: float = Field(default=0.35, ge=0.1, le=1.2)
    beat_sync: bool = False
    auto_sfx: bool = False
    lowpass_intro: bool = False
    intro_title: str = ""
    outro_title: str = ""


class RenderRequest(BaseModel):
    """Request payload for rendering selected clips or stitched AAA trailer MP4."""

    project_id: str
    clips: list[ClipItem]
    words: list[WordItem] = Field(default_factory=list)
    subtitles_enabled: bool = True
    subtitle_style: SubtitleStyle = Field(default_factory=SubtitleStyle)
    crop: CropSettings = Field(default_factory=CropSettings)
    silence: SilenceSettings = Field(default_factory=SilenceSettings)
    audio: AudioSettings = Field(default_factory=AudioSettings)
    effects: EditEffectsSettings = Field(default_factory=EditEffectsSettings)
    trailer: TrailerSettings = Field(default_factory=TrailerSettings)

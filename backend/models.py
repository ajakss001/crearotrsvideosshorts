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


class SubtitleStyle(BaseModel):
    """Visual styling options for CapCut-style ASS subtitles."""

    font_name: str = "Montserrat ExtraBold"
    font_size: int = Field(default=68, ge=24, le=140)
    position: Literal["bottom", "center", "top"] = "bottom"
    highlight_color: Literal["yellow", "red", "green", "white"] = "yellow"
    words_per_group: int = Field(default=3, ge=1, le=6)
    pop_animation: bool = True


class CropSettings(BaseModel):
    """Vertical 9:16 framing, zoom/pan, mirror, and output framerate settings."""

    mode: Literal["center", "autotrack", "blur_bg", "fit_black", "split_top", "zoom_pan"] = "center"
    x_offset: float = Field(default=0.0, ge=-1.0, le=1.0)
    y_offset: float = Field(default=0.0, ge=-1.0, le=1.0)
    zoom: float = Field(default=1.0, ge=1.0, le=2.5)
    mirror: bool = False
    fps: Literal[30, 60] = 30


class SilenceSettings(BaseModel):
    """Jump-cut silence removal settings."""

    enabled: bool = False
    threshold_db: float = Field(default=-35.0, ge=-60.0, le=-10.0)
    min_duration: float = Field(default=0.45, ge=0.15, le=3.0)


class AudioSettings(BaseModel):
    """Full CapCut-style audio mixer settings."""

    loudnorm: bool = True
    voice_volume: float = Field(default=1.0, ge=0.0, le=2.0)
    denoise: bool = False
    ducking: bool = True
    music_fade: bool = True
    music_id: Optional[str] = None
    music_volume: float = Field(default=0.12, ge=0.0, le=1.0)


class LLMSettings(BaseModel):
    """Optional LLM hook selection configuration."""

    provider: Literal["none", "ollama", "openai", "gemini"] = "none"
    base_url: str = "http://localhost:11434"
    model: str = "llama3.1"
    api_key: str = ""


class EditEffectsSettings(BaseModel):
    """Premiere Pro, After Effects & CapCut style post-processing presets and toggles."""

    preset: Literal["clean", "pro_reels", "gaming_punch", "cinema"] = "pro_reels"
    color_grade: bool = True
    sharpen: bool = True
    motion_zoom: bool = True
    vignette: bool = False
    fade_transitions: bool = True
    voice_enhance: bool = True
    blur_frame_border: bool = True
    speed: float = Field(default=1.0, ge=0.5, le=2.0)
    capcut_filter: Literal["none", "warm_sunset", "cold_ice", "bw_noir", "vhs_rgb", "film_grain"] = "none"
    banner_text: str = ""
    banner_style: Literal["white_box", "yellow_box", "red_box", "clean_text"] = "white_box"


class AnalyzeRequest(BaseModel):
    """Request payload for video highlight discovery and optional Whisper transcription."""

    project_id: str
    preset: Literal["gameplay", "talking"] = "talking"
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


class RenderRequest(BaseModel):
    """Request payload for rendering selected clips to 9:16 MP4."""

    project_id: str
    clips: list[ClipItem]
    words: list[WordItem] = Field(default_factory=list)
    subtitles_enabled: bool = True
    subtitle_style: SubtitleStyle = Field(default_factory=SubtitleStyle)
    crop: CropSettings = Field(default_factory=CropSettings)
    silence: SilenceSettings = Field(default_factory=SilenceSettings)
    audio: AudioSettings = Field(default_factory=AudioSettings)
    effects: EditEffectsSettings = Field(default_factory=EditEffectsSettings)

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::models::{
    AudioSettings, BannerStyle, CapcutFilter, ClipItem, EffectsSettings, LumetriPreset,
    ProjectMeta, TextAnimation, TrailerSettings, TrailerTransition,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum EditorMode {
    SmartCuts,
    FullNle,
}

impl Default for EditorMode {
    fn default() -> Self {
        EditorMode::SmartCuts
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Image,
    Audio,
}

impl MediaKind {
    pub fn badge(&self) -> &'static str {
        match self {
            MediaKind::Video => "ВИДЕО",
            MediaKind::Image => "ФОТО",
            MediaKind::Audio => "АУДИО",
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => Some(MediaKind::Video),
            "png" | "jpg" | "jpeg" | "webp" | "bmp" => Some(MediaKind::Image),
            "mp3" | "wav" | "m4a" | "aac" | "ogg" | "flac" => Some(MediaKind::Audio),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum BlendMode {
    Normal,
    Screen,
    Overlay,
    Multiply,
    Add,
}

impl Default for BlendMode {
    fn default() -> Self {
        BlendMode::Normal
    }
}

impl BlendMode {
    pub fn label(&self) -> &'static str {
        match self {
            BlendMode::Normal => "Обычный (Normal)",
            BlendMode::Screen => "Экран (Screen)",
            BlendMode::Overlay => "Перекрытие (Overlay)",
            BlendMode::Multiply => "Умножение (Multiply)",
            BlendMode::Add => "Сложение (Add)",
        }
    }

    pub fn ffmpeg_mode(&self) -> Option<&'static str> {
        match self {
            BlendMode::Normal => None,
            BlendMode::Screen => Some("screen"),
            BlendMode::Overlay => Some("overlay"),
            BlendMode::Multiply => Some("multiply"),
            BlendMode::Add => Some("addition"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: String,
    pub path: String,
    pub filename: String,
    pub kind: MediaKind,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NleTransform {
    pub scale: f32,
    pub pos_x: f32,
    pub pos_y: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Default for NleTransform {
    fn default() -> Self {
        Self {
            scale: 1.0,
            pos_x: 0.0,
            pos_y: 0.0,
            rotation_deg: 0.0,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            flip_h: false,
            flip_v: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NleClipColor {
    pub preset: LumetriPreset,
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub sharpness: f32,
    pub vignette: f32,
    pub capcut_filter: CapcutFilter,
}

impl Default for NleClipColor {
    fn default() -> Self {
        Self {
            preset: LumetriPreset::None,
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            temperature: 0.0,
            sharpness: 0.0,
            vignette: 0.0,
            capcut_filter: CapcutFilter::None,
        }
    }
}

impl NleClipColor {
    pub fn from_effects(fx: &EffectsSettings) -> Self {
        Self {
            preset: fx.lumetri.preset.clone(),
            exposure: fx.lumetri.exposure,
            contrast: fx.lumetri.contrast,
            saturation: fx.lumetri.saturation,
            temperature: fx.lumetri.temperature,
            sharpness: fx.lumetri.sharpness,
            vignette: fx.lumetri.vignette_strength,
            capcut_filter: fx.capcut_filter.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NleVideoClip {
    pub id: String,
    pub asset_id: String,
    pub name: String,
    /// 0 = V1 (main track), 1 = V2 (overlay / B-roll / stickers)
    pub track: u8,
    pub timeline_start: f64,
    pub source_start: f64,
    pub source_end: f64,
    pub speed: f32,
    pub volume: f32,
    pub muted: bool,
    pub fade_in: f32,
    pub fade_out: f32,
    pub transition_in: TrailerTransition,
    pub transition_dur: f32,
    pub transform: NleTransform,
    pub color: NleClipColor,
    pub color_tag: [u8; 3],
}

impl NleVideoClip {
    pub fn timeline_duration(&self) -> f64 {
        let src_len = (self.source_end - self.source_start).max(0.1);
        (src_len / self.speed.clamp(0.25, 4.0) as f64).max(0.1)
    }

    pub fn timeline_end(&self) -> f64 {
        self.timeline_start + self.timeline_duration()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NleAudioClip {
    pub id: String,
    pub asset_id: String,
    pub name: String,
    /// 0 = A1 (voice / dialog), 1 = A2 (music / SFX)
    pub track: u8,
    pub timeline_start: f64,
    pub source_start: f64,
    pub source_end: f64,
    pub volume: f32,
    pub muted: bool,
    pub fade_in: f32,
    pub fade_out: f32,
    pub speed: f32,
}

impl NleAudioClip {
    pub fn timeline_duration(&self) -> f64 {
        let src_len = (self.source_end - self.source_start).max(0.1);
        (src_len / self.speed.clamp(0.25, 4.0) as f64).max(0.1)
    }

    pub fn timeline_end(&self) -> f64 {
        self.timeline_start + self.timeline_duration()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NleTextClip {
    pub id: String,
    pub text: String,
    pub timeline_start: f64,
    pub timeline_end: f64,
    pub font: String,
    pub font_size: i32,
    pub color: [u8; 3],
    pub stroke_color: [u8; 3],
    pub stroke_width: i32,
    pub style: BannerStyle,
    pub animation: TextAnimation,
    pub x_pct: f32,
    pub y_pct: f32,
    pub scale_pct: i32,
    pub opacity: f32,
    pub rotation_deg: f32,
    pub uppercase: bool,
}

impl NleTextClip {
    pub fn default_at(id: String, text: String, start: f64, dur: f64) -> Self {
        Self {
            id,
            text,
            timeline_start: start.max(0.0),
            timeline_end: (start + dur.max(0.5)).max(0.5),
            font: "Montserrat ExtraBold".to_string(),
            font_size: 56,
            color: [255, 255, 255],
            stroke_color: [0, 0, 0],
            stroke_width: 4,
            style: BannerStyle::CinemaGlass,
            animation: TextAnimation::FadeZoom,
            x_pct: 0.5,
            y_pct: 0.80,
            scale_pct: 100,
            opacity: 1.0,
            rotation_deg: 0.0,
            uppercase: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleSelection {
    None,
    Video(usize),
    Audio(usize),
    Text(usize),
}

impl Default for NleSelection {
    fn default() -> Self {
        NleSelection::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetTrack {
    V1,
    V2,
    A1,
    A2,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NleSequence {
    pub assets: Vec<MediaAsset>,
    pub video_clips: Vec<NleVideoClip>,
    pub audio_clips: Vec<NleAudioClip>,
    pub text_clips: Vec<NleTextClip>,
    #[serde(default = "default_true")]
    pub track_v1_visible: bool,
    #[serde(default = "default_true")]
    pub track_v2_visible: bool,
    #[serde(default = "default_true")]
    pub track_t1_visible: bool,
    #[serde(default)]
    pub track_a1_muted: bool,
    #[serde(default)]
    pub track_a2_muted: bool,
    #[serde(default = "default_true")]
    pub master_apply_global_grade: bool,
    #[serde(default)]
    seq_counter: u64,
}

impl Default for NleSequence {
    fn default() -> Self {
        Self {
            assets: Vec::new(),
            video_clips: Vec::new(),
            audio_clips: Vec::new(),
            text_clips: Vec::new(),
            track_v1_visible: true,
            track_v2_visible: true,
            track_t1_visible: true,
            track_a1_muted: false,
            track_a2_muted: false,
            master_apply_global_grade: true,
            seq_counter: 1,
        }
    }
}

impl NleSequence {
    pub fn next_id(&mut self, prefix: &str) -> String {
        let n = self.seq_counter.max(1);
        self.seq_counter = n + 1;
        format!("{prefix}_{n}")
    }

    pub fn find_asset(&self, asset_id: &str) -> Option<&MediaAsset> {
        self.assets.iter().find(|a| a.id == asset_id)
    }

    pub fn total_duration(&self) -> f64 {
        let mut max_end = 0.0_f64;
        for c in &self.video_clips {
            max_end = max_end.max(c.timeline_end());
        }
        for c in &self.audio_clips {
            max_end = max_end.max(c.timeline_end());
        }
        for c in &self.text_clips {
            max_end = max_end.max(c.timeline_end);
        }
        max_end
    }

    pub fn track_end(&self, track: TargetTrack) -> f64 {
        match track {
            TargetTrack::V1 => self
                .video_clips
                .iter()
                .filter(|c| c.track == 0)
                .map(|c| c.timeline_end())
                .fold(0.0_f64, f64::max),
            TargetTrack::V2 => self
                .video_clips
                .iter()
                .filter(|c| c.track == 1)
                .map(|c| c.timeline_end())
                .fold(0.0_f64, f64::max),
            TargetTrack::A1 => self
                .audio_clips
                .iter()
                .filter(|c| c.track == 0)
                .map(|c| c.timeline_end())
                .fold(0.0_f64, f64::max),
            TargetTrack::A2 => self
                .audio_clips
                .iter()
                .filter(|c| c.track == 1)
                .map(|c| c.timeline_end())
                .fold(0.0_f64, f64::max),
        }
    }

    pub fn add_asset_to_track(
        &mut self,
        asset_id: &str,
        track: TargetTrack,
        at_time: Option<f64>,
    ) -> Option<NleSelection> {
        let asset = self.find_asset(asset_id)?.clone();
        let start_t = at_time
            .unwrap_or_else(|| self.track_end(track))
            .max(0.0);

        match track {
            TargetTrack::V1 | TargetTrack::V2 => {
                if asset.kind == MediaKind::Audio {
                    return None;
                }
                let tr_idx = if track == TargetTrack::V1 { 0_u8 } else { 1_u8 };
                let src_dur = if asset.kind == MediaKind::Image {
                    5.0
                } else {
                    asset.duration.max(0.5)
                };
                let mut transform = NleTransform::default();
                if asset.kind == MediaKind::Image || tr_idx == 1 {
                    transform.scale = if asset.kind == MediaKind::Image { 0.55 } else { 0.65 };
                }
                let color_tag = match (asset.kind, tr_idx) {
                    (MediaKind::Image, _) => [191, 90, 242],
                    (_, 1) => [48, 209, 88],
                    _ => [10, 132, 255],
                };
                let id = self.next_id("vc");
                self.video_clips.push(NleVideoClip {
                    id,
                    asset_id: asset.id,
                    name: asset.filename,
                    track: tr_idx,
                    timeline_start: (start_t * 100.0).round() / 100.0,
                    source_start: 0.0,
                    source_end: (src_dur * 100.0).round() / 100.0,
                    speed: 1.0,
                    volume: if asset.has_audio { 1.0 } else { 0.0 },
                    muted: false,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    transition_in: TrailerTransition::Cut,
                    transition_dur: 0.3,
                    transform,
                    color: NleClipColor::default(),
                    color_tag,
                });
                Some(NleSelection::Video(self.video_clips.len() - 1))
            }
            TargetTrack::A1 | TargetTrack::A2 => {
                if asset.kind == MediaKind::Image {
                    return None;
                }
                let tr_idx = if track == TargetTrack::A1 { 0_u8 } else { 1_u8 };
                let id = self.next_id("ac");
                self.audio_clips.push(NleAudioClip {
                    id,
                    asset_id: asset.id,
                    name: asset.filename,
                    track: tr_idx,
                    timeline_start: (start_t * 100.0).round() / 100.0,
                    source_start: 0.0,
                    source_end: asset.duration.max(0.5),
                    volume: if tr_idx == 1 { 0.25 } else { 1.0 },
                    muted: false,
                    fade_in: 0.2,
                    fade_out: 0.4,
                    speed: 1.0,
                });
                Some(NleSelection::Audio(self.audio_clips.len() - 1))
            }
        }
    }

    pub fn split_at(&mut self, sel: NleSelection, t: f64) -> Option<NleSelection> {
        match sel {
            NleSelection::Video(idx) => {
                let c = self.video_clips.get(idx)?.clone();
                if t <= c.timeline_start + 0.15 || t >= c.timeline_end() - 0.15 {
                    return None;
                }
                let dt_tl = t - c.timeline_start;
                let src_split = c.source_start + dt_tl * c.speed.clamp(0.25, 4.0) as f64;
                self.video_clips[idx].source_end = (src_split * 1000.0).round() / 1000.0;
                self.video_clips[idx].fade_out = 0.0;

                let mut right = c;
                right.id = self.next_id("vc");
                right.timeline_start = (t * 1000.0).round() / 1000.0;
                right.source_start = (src_split * 1000.0).round() / 1000.0;
                right.fade_in = 0.0;
                self.video_clips.push(right);
                Some(NleSelection::Video(self.video_clips.len() - 1))
            }
            NleSelection::Audio(idx) => {
                let c = self.audio_clips.get(idx)?.clone();
                if t <= c.timeline_start + 0.15 || t >= c.timeline_end() - 0.15 {
                    return None;
                }
                let dt_tl = t - c.timeline_start;
                let src_split = c.source_start + dt_tl * c.speed.clamp(0.25, 4.0) as f64;
                self.audio_clips[idx].source_end = (src_split * 1000.0).round() / 1000.0;

                let mut right = c;
                right.id = self.next_id("ac");
                right.timeline_start = (t * 1000.0).round() / 1000.0;
                right.source_start = (src_split * 1000.0).round() / 1000.0;
                self.audio_clips.push(right);
                Some(NleSelection::Audio(self.audio_clips.len() - 1))
            }
            NleSelection::Text(idx) => {
                let c = self.text_clips.get(idx)?.clone();
                if t <= c.timeline_start + 0.15 || t >= c.timeline_end - 0.15 {
                    return None;
                }
                self.text_clips[idx].timeline_end = (t * 1000.0).round() / 1000.0;
                let mut right = c;
                right.id = self.next_id("tx");
                right.timeline_start = (t * 1000.0).round() / 1000.0;
                self.text_clips.push(right);
                Some(NleSelection::Text(self.text_clips.len() - 1))
            }
            NleSelection::None => None,
        }
    }

    pub fn ripple_delete_video(&mut self, idx: usize) {
        if idx >= self.video_clips.len() {
            return;
        }
        let removed = self.video_clips.remove(idx);
        let gap = removed.timeline_duration();
        let tr = removed.track;
        let start = removed.timeline_start;
        for c in &mut self.video_clips {
            if c.track == tr && c.timeline_start >= start + gap - 0.05 {
                c.timeline_start = (c.timeline_start - gap).max(0.0);
            }
        }
    }

    pub fn delete_selection(&mut self, sel: NleSelection, ripple_video: bool) {
        match sel {
            NleSelection::Video(i) if i < self.video_clips.len() => {
                if ripple_video {
                    self.ripple_delete_video(i);
                } else {
                    self.video_clips.remove(i);
                }
            }
            NleSelection::Audio(i) if i < self.audio_clips.len() => {
                self.audio_clips.remove(i);
            }
            NleSelection::Text(i) if i < self.text_clips.len() => {
                self.text_clips.remove(i);
            }
            _ => {}
        }
    }

    pub fn apply_color_to_all_video_clips(&mut self, color: &NleClipColor) {
        for c in &mut self.video_clips {
            c.color = color.clone();
        }
    }

    pub fn upsert_asset(&mut self, mut asset: MediaAsset) -> String {
        if let Some(existing) = self.assets.iter().find(|a| a.path == asset.path) {
            return existing.id.clone();
        }
        if asset.id.is_empty() {
            asset.id = self.next_id("ast");
        }
        let id = asset.id.clone();
        self.assets.push(asset);
        id
    }

    pub fn import_from_smart_cuts(
        &mut self,
        meta: &ProjectMeta,
        clips: &[ClipItem],
        effects: &EffectsSettings,
        audio: &AudioSettings,
        trailer: &TrailerSettings,
    ) {
        let asset_id = self.upsert_asset(MediaAsset {
            id: String::new(),
            path: meta.path.clone(),
            filename: meta.filename.clone(),
            kind: MediaKind::Video,
            duration: meta.duration.max(0.5),
            width: meta.width,
            height: meta.height,
            fps: meta.fps,
            has_audio: meta.has_audio,
        });

        self.video_clips.clear();
        self.audio_clips.clear();
        self.text_clips.clear();

        let selected: Vec<&ClipItem> = if clips.iter().any(|c| c.selected) {
            clips.iter().filter(|c| c.selected).collect()
        } else if !clips.is_empty() {
            vec![&clips[0]]
        } else {
            Vec::new()
        };

        let base_color = NleClipColor::from_effects(effects);
        let speed = effects.speed.clamp(0.5, 2.0);
        let mut cursor = 0.0_f64;

        for (i, c) in selected.iter().enumerate() {
            let id = self.next_id("vc");
            let clip_end = c.end.min(meta.duration).max(c.start + 0.2);
            let vc = NleVideoClip {
                id,
                asset_id: asset_id.clone(),
                name: c.title.clone(),
                track: 0,
                timeline_start: (cursor * 100.0).round() / 100.0,
                source_start: c.start.max(0.0),
                source_end: clip_end,
                speed,
                volume: audio.voice_volume,
                muted: false,
                fade_in: if i == 0 && effects.fade_transitions { 0.22 } else { 0.0 },
                fade_out: if i + 1 == selected.len() && effects.fade_transitions { 0.24 } else { 0.0 },
                transition_in: if i > 0 && trailer.merge_clips {
                    trailer.transition.clone()
                } else {
                    TrailerTransition::Cut
                },
                transition_dur: trailer.transition_duration,
                transform: NleTransform::default(),
                color: base_color.clone(),
                color_tag: [10, 132, 255],
            };
            cursor += vc.timeline_duration();
            self.video_clips.push(vc);
        }

        if self.video_clips.is_empty() {
            let _ = self.add_asset_to_track(&asset_id, TargetTrack::V1, Some(0.0));
            cursor = self.total_duration();
        }

        if let Some(ref mp) = audio.music_path {
            let p = Path::new(mp);
            if p.is_file() {
                let m_id = self.upsert_asset(MediaAsset {
                    id: String::new(),
                    path: mp.clone(),
                    filename: p
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "music.mp3".to_string()),
                    kind: MediaKind::Audio,
                    duration: cursor.max(5.0),
                    width: 0,
                    height: 0,
                    fps: 0.0,
                    has_audio: true,
                });
                let aid = self.next_id("ac");
                self.audio_clips.push(NleAudioClip {
                    id: aid,
                    asset_id: m_id,
                    name: p
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "Музыка".to_string()),
                    track: 1,
                    timeline_start: 0.0,
                    source_start: 0.0,
                    source_end: cursor.max(5.0),
                    volume: audio.music_volume,
                    muted: false,
                    fade_in: if audio.music_fade { 0.35 } else { 0.0 },
                    fade_out: if audio.music_fade { 0.55 } else { 0.0 },
                    speed: 1.0,
                });
            }
        }

        if !effects.banner_text.trim().is_empty() {
            let tid = self.next_id("tx");
            self.text_clips.push(NleTextClip {
                id: tid,
                text: effects.banner_text.clone(),
                timeline_start: 0.0,
                timeline_end: cursor.clamp(1.0, 600.0),
                font: effects.banner_font.clone(),
                font_size: effects.banner_font_size,
                color: effects.banner_color,
                stroke_color: effects.banner_stroke_color,
                stroke_width: effects.banner_stroke_width,
                style: effects.banner_style.clone(),
                animation: effects.banner_animation.clone(),
                x_pct: effects.banner_x_pct,
                y_pct: effects.banner_y_pct,
                scale_pct: effects.banner_scale_pct,
                opacity: 1.0,
                rotation_deg: effects.banner_rotation,
                uppercase: effects.banner_uppercase,
            });
        }
    }
}

pub struct NleHistory {
    undo_stack: Vec<NleSequence>,
    redo_stack: Vec<NleSequence>,
}

impl Default for NleHistory {
    fn default() -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl NleHistory {
    pub fn record(&mut self, state: &NleSequence) {
        self.undo_stack.push(state.clone());
        if self.undo_stack.len() > 40 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self, current: &NleSequence) -> Option<NleSequence> {
        let prev = self.undo_stack.pop()?;
        self.redo_stack.push(current.clone());
        Some(prev)
    }

    pub fn redo(&mut self, current: &NleSequence) -> Option<NleSequence> {
        let next = self.redo_stack.pop()?;
        self.undo_stack.push(current.clone());
        Some(next)
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

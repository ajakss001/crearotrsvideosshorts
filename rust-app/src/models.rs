use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum AspectRatio {
    Vertical9x16,
    Horizontal16x9,
    Square1x1,
    Cinema239,
}

impl AspectRatio {
    pub fn label(&self) -> &'static str {
        match self {
            AspectRatio::Vertical9x16 => "9:16 Shorts",
            AspectRatio::Horizontal16x9 => "16:9 YouTube",
            AspectRatio::Square1x1 => "1:1 Квадрат",
            AspectRatio::Cinema239 => "2.39:1 Кино",
        }
    }

    pub fn dims(&self, upscale_4k: bool) -> (u32, u32, u32, u32) {
        match self {
            AspectRatio::Vertical9x16 => {
                if upscale_4k {
                    (1080, 1920, 2160, 3840)
                } else {
                    (1080, 1920, 1080, 1920)
                }
            }
            AspectRatio::Square1x1 => {
                if upscale_4k {
                    (1080, 1080, 2160, 2160)
                } else {
                    (1080, 1080, 1080, 1080)
                }
            }
            AspectRatio::Horizontal16x9 | AspectRatio::Cinema239 => {
                if upscale_4k {
                    (1920, 1080, 3840, 2160)
                } else {
                    (1920, 1080, 1920, 1080)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CropMode {
    Center,
    StreamerLayout,
    ZoomPan,
    BlurBg,
    FitBlack,
    SplitTop,
}

impl CropMode {
    pub fn label(&self) -> &'static str {
        match self {
            CropMode::Center => "Центр / X",
            CropMode::StreamerLayout => "Вебка + Видео",
            CropMode::ZoomPan => "Zoom & Pan",
            CropMode::BlurBg => "Размытый фон",
            CropMode::FitBlack => "Вписать (чёрный)",
            CropMode::SplitTop => "Split (верх+низ)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Default for NormRect {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReactionShot {
    Split,
    WebcamFocus,
    GameplayFocus,
}

impl ReactionShot {
    pub fn label(&self) -> &'static str {
        match self {
            ReactionShot::Split => "Сплит (Вебка+Игра)",
            ReactionShot::WebcamFocus => "Крупно Вебка",
            ReactionShot::GameplayFocus => "Фулл Игра",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraCue {
    pub start: f64,
    pub end: f64,
    pub shot: ReactionShot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamerSettings {
    pub webcam_rect: NormRect,
    pub content_rect: NormRect,
    pub split_ratio: f32,
    pub smart_switch: bool,
    pub transition_cut: bool,
    pub transition_duration: f32,
    pub pause_sensitivity: f32,
    #[serde(default)]
    pub camera_cues: Vec<CameraCue>,
}

impl Default for StreamerSettings {
    fn default() -> Self {
        Self {
            webcam_rect: NormRect {
                x: 0.02,
                y: 0.04,
                w: 0.30,
                h: 0.38,
            },
            content_rect: NormRect {
                x: 0.16,
                y: 0.04,
                w: 0.68,
                h: 0.92,
            },
            split_ratio: 0.38,
            smart_switch: true,
            transition_cut: false,
            transition_duration: 0.35,
            pause_sensitivity: 2.4,
            camera_cues: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CropSettings {
    pub aspect_ratio: AspectRatio,
    pub mode: CropMode,
    pub x_offset: f32,
    pub y_offset: f32,
    pub zoom: f32,
    pub mirror: bool,
    pub fps: u32,
    pub upscale_4k: bool,
    pub upscale_sharpness: f32,
    pub streamer: StreamerSettings,
}

impl Default for CropSettings {
    fn default() -> Self {
        Self {
            aspect_ratio: AspectRatio::Vertical9x16,
            mode: CropMode::Center,
            x_offset: 0.0,
            y_offset: 0.0,
            zoom: 1.0,
            mirror: false,
            fps: 30,
            upscale_4k: false,
            upscale_sharpness: 0.35,
            streamer: StreamerSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum AnalyzePreset {
    Talking,
    Gameplay,
    Streamer,
    Trailer,
}

impl AnalyzePreset {
    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            AnalyzePreset::Talking => "Разговорное",
            AnalyzePreset::Gameplay => "Геймплей",
            AnalyzePreset::Streamer => "Стрим",
            AnalyzePreset::Trailer => "AAA Трейлер",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TextAnimation {
    None,
    Typewriter,
    FadeZoom,
    PopIn,
    SlideUp,
    GlitchIn,
    CinemaTracking,
}

impl TextAnimation {
    pub fn label(&self) -> &'static str {
        match self {
            TextAnimation::FadeZoom => "Кино Fade + Zoom",
            TextAnimation::Typewriter => "Буква за буквой (Typewriter)",
            TextAnimation::PopIn => "Pop / Пружина (CapCut)",
            TextAnimation::SlideUp => "Выезд снизу (Slide Up)",
            TextAnimation::GlitchIn => "Glitch Появление",
            TextAnimation::CinemaTracking => "Разлёт букв (Cinema)",
            TextAnimation::None => "Без анимации",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum BannerStyle {
    WhiteBox,
    YellowBox,
    RedBox,
    CinemaGlass,
    NeonGlow,
    CleanText,
}

impl BannerStyle {
    pub fn label(&self) -> &'static str {
        match self {
            BannerStyle::WhiteBox => "Белая плашка",
            BannerStyle::YellowBox => "Жёлтая плашка",
            BannerStyle::RedBox => "Красная плашка",
            BannerStyle::CinemaGlass => "Тёмное стекло (Apple)",
            BannerStyle::NeonGlow => "Неоновое свечение",
            BannerStyle::CleanText => "Прозрачный + обводка",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum LumetriPreset {
    None,
    CrispClean,
    MoodyDark,
    TealOrange,
    WarmFilm,
}

impl LumetriPreset {
    pub fn label(&self) -> &'static str {
        match self {
            LumetriPreset::None => "По умолчанию",
            LumetriPreset::CrispClean => "Crisp Clean",
            LumetriPreset::MoodyDark => "Moody Dark",
            LumetriPreset::TealOrange => "Teal & Orange",
            LumetriPreset::WarmFilm => "Warm Film",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SpeedRampMode {
    None,
    FastIn,
    HeroSlowmo,
    RampOut,
}

impl SpeedRampMode {
    pub fn label(&self) -> &'static str {
        match self {
            SpeedRampMode::None => "Ровная скорость",
            SpeedRampMode::FastIn => "Быстрый влёт (1.75x -> 1x)",
            SpeedRampMode::HeroSlowmo => "Слоумо акцент (0.6x)",
            SpeedRampMode::RampOut => "Ускорение финала",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum HookVfx {
    None,
    CameraShake,
    WhiteFlash,
    GlitchRgb,
    ZoomBlur,
}

impl HookVfx {
    pub fn label(&self) -> &'static str {
        match self {
            HookVfx::None => "Без эффекта",
            HookVfx::CameraShake => "Camera Shake",
            HookVfx::WhiteFlash => "White Flash",
            HookVfx::GlitchRgb => "RGB Glitch",
            HookVfx::ZoomBlur => "Zoom Blur",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CapcutFilter {
    None,
    WarmSunset,
    ColdIce,
    BwNoir,
    VhsRgb,
    FilmGrain,
}

impl CapcutFilter {
    pub fn label(&self) -> &'static str {
        match self {
            CapcutFilter::None => "Без фильтра",
            CapcutFilter::WarmSunset => "Warm Sunset",
            CapcutFilter::ColdIce => "Cold Ice",
            CapcutFilter::BwNoir => "B&W Noir",
            CapcutFilter::VhsRgb => "VHS / RGB Split",
            CapcutFilter::FilmGrain => "Film Grain",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LumetriSettings {
    pub preset: LumetriPreset,
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub sharpness: f32,
    pub vignette_strength: f32,
    pub lut_path: Option<String>,
}

impl Default for LumetriSettings {
    fn default() -> Self {
        Self {
            preset: LumetriPreset::None,
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            temperature: 0.0,
            sharpness: 0.0,
            vignette_strength: 0.0,
            lut_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectsSettings {
    pub color_grade: bool,
    pub sharpen: bool,
    pub motion_zoom: bool,
    pub smart_zoom: bool,
    pub vignette: bool,
    pub fade_transitions: bool,
    pub blur_frame_border: bool,
    pub speed: f32,
    pub speed_ramp: SpeedRampMode,
    pub hook_vfx: HookVfx,
    pub capcut_filter: CapcutFilter,
    pub bloom_strength: f32,
    pub film_grain: f32,
    pub chromatic_aberration: f32,
    pub optical_flow_slowmo: bool,
    #[serde(default)]
    pub anti_compression: bool,
    pub lumetri: LumetriSettings,
    pub banner_text: String,
    pub banner_font: String,
    pub banner_animation: TextAnimation,
    pub banner_style: BannerStyle,
    pub banner_color: [u8; 3],
    pub banner_stroke_color: [u8; 3],
    pub banner_stroke_width: i32,
    pub banner_font_size: i32,
    pub banner_scale_pct: i32,
    pub banner_letter_spacing: i32,
    pub banner_width_pct: f32,
    pub banner_rotation: f32,
    pub banner_uppercase: bool,
    pub banner_shadow: bool,
    pub banner_auto_fit: bool,
    pub banner_x_pct: f32,
    pub banner_y_pct: f32,
}

impl Default for EffectsSettings {
    fn default() -> Self {
        Self {
            color_grade: true,
            sharpen: true,
            motion_zoom: true,
            smart_zoom: false,
            vignette: false,
            fade_transitions: true,
            blur_frame_border: true,
            speed: 1.0,
            speed_ramp: SpeedRampMode::None,
            hook_vfx: HookVfx::None,
            capcut_filter: CapcutFilter::None,
            bloom_strength: 0.0,
            film_grain: 0.0,
            chromatic_aberration: 0.0,
            optical_flow_slowmo: false,
            anti_compression: false,
            lumetri: LumetriSettings::default(),
            banner_text: String::new(),
            banner_font: "Montserrat ExtraBold".to_string(),
            banner_animation: TextAnimation::FadeZoom,
            banner_style: BannerStyle::WhiteBox,
            banner_color: [255, 255, 255],
            banner_stroke_color: [0, 0, 0],
            banner_stroke_width: 4,
            banner_font_size: 46,
            banner_scale_pct: 100,
            banner_letter_spacing: 0,
            banner_width_pct: 0.86,
            banner_rotation: 0.0,
            banner_uppercase: false,
            banner_shadow: true,
            banner_auto_fit: true,
            banner_x_pct: 0.5,
            banner_y_pct: 0.14,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum AudioPreset {
    YoutubeClear,
    PodcastWarm,
    GamingStream,
    CinemaTrailer,
    Custom,
}

impl AudioPreset {
    pub fn label(&self) -> &'static str {
        match self {
            AudioPreset::YoutubeClear => "Чёткий YouTube / TikTok",
            AudioPreset::PodcastWarm => "Подкаст / Бархат",
            AudioPreset::GamingStream => "Стрим / Гейминг",
            AudioPreset::CinemaTrailer => "Кино-трейлер",
            AudioPreset::Custom => "Ручная настройка",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CompressorMode {
    Off,
    Soft,
    Punchy,
    Broadcast,
}

impl CompressorMode {
    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            CompressorMode::Off => "Выкл",
            CompressorMode::Soft => "Мягкий",
            CompressorMode::Punchy => "Плотный",
            CompressorMode::Broadcast => "Радио",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SfxMarker {
    pub id: String,
    pub name: String,
    pub time: f64,
    pub volume: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSettings {
    pub audio_preset: AudioPreset,
    pub voice_volume: f32,
    pub highpass_80: bool,
    pub loudnorm: bool,
    pub denoise: bool,
    pub ducking: bool,
    pub music_fade: bool,
    pub music_path: Option<String>,
    pub music_volume: f32,
    pub music_stereo_width: f32,
    pub limiter_enabled: bool,
    pub limiter_ceiling_db: f32,
    pub limiter_release_ms: u32,
    pub compressor_mode: CompressorMode,
    pub noise_gate_enabled: bool,
    pub noise_gate_db: f32,
    pub deesser_amount: f32,
    pub eq_bass_db: f32,
    pub eq_mid_db: f32,
    pub eq_presence_db: f32,
    pub warmth: f32,
    pub sfx_markers: Vec<SfxMarker>,
    #[serde(default)]
    pub tuned_sfx_root_hz: f32,
    #[serde(default)]
    pub tuned_sfx_bpm: f32,
    #[serde(default)]
    pub tuned_sfx_key_label: String,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            audio_preset: AudioPreset::YoutubeClear,
            voice_volume: 1.0,
            highpass_80: true,
            loudnorm: true,
            denoise: false,
            ducking: true,
            music_fade: true,
            music_path: None,
            music_volume: 0.14,
            music_stereo_width: 1.0,
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
            limiter_release_ms: 60,
            compressor_mode: CompressorMode::Soft,
            noise_gate_enabled: false,
            noise_gate_db: -42.0,
            deesser_amount: 0.25,
            eq_bass_db: 0.0,
            eq_mid_db: 0.0,
            eq_presence_db: 0.0,
            warmth: 0.0,
            sfx_markers: Vec::new(),
            tuned_sfx_root_hz: 0.0,
            tuned_sfx_bpm: 0.0,
            tuned_sfx_key_label: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SilenceSettings {
    pub enabled: bool,
    pub threshold_db: f32,
    pub min_duration: f32,
}

impl Default for SilenceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_db: -35.0,
            min_duration: 0.45,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TrailerTransition {
    DipBlack,
    Fade,
    Flash,
    ZoomIn,
    WipeLeft,
    Cut,
}

impl TrailerTransition {
    pub fn label(&self) -> &'static str {
        match self {
            TrailerTransition::DipBlack => "Dip to Black (Кино)",
            TrailerTransition::Fade => "Crossfade",
            TrailerTransition::Flash => "White Flash",
            TrailerTransition::ZoomIn => "Zoom In",
            TrailerTransition::WipeLeft => "Wipe Left",
            TrailerTransition::Cut => "Hard Cut",
        }
    }

    pub fn ffmpeg_xfade(&self) -> Option<&'static str> {
        match self {
            TrailerTransition::DipBlack => Some("fadeblack"),
            TrailerTransition::Fade => Some("fade"),
            TrailerTransition::Flash => Some("fadewhite"),
            TrailerTransition::ZoomIn => Some("zoomin"),
            TrailerTransition::WipeLeft => Some("wipeleft"),
            TrailerTransition::Cut => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrailerSettings {
    pub merge_clips: bool,
    pub transition: TrailerTransition,
    pub transition_duration: f32,
    pub beat_sync: bool,
    pub auto_sfx: bool,
    pub lowpass_intro: bool,
    pub intro_title: String,
    pub outro_title: String,
}

impl Default for TrailerSettings {
    fn default() -> Self {
        Self {
            merge_clips: false,
            transition: TrailerTransition::DipBlack,
            transition_duration: 0.35,
            beat_sync: false,
            auto_sfx: false,
            lowpass_intro: false,
            intro_title: String::new(),
            outro_title: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipItem {
    pub id: String,
    pub title: String,
    pub start: f64,
    pub end: f64,
    pub score: f32,
    pub reason: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub path: String,
    pub filename: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleWord {
    pub start: f64,
    pub end: f64,
    pub word: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleStyle {
    pub enabled: bool,
    pub font_name: String,
    pub font_size: i32,
    pub letter_spacing: i32,
    pub words_per_group: usize,
    pub highlight_color: [u8; 3],
    pub pop_animation: bool,
    pub uppercase: bool,
    pub x_pct: f32,
    pub y_pct: f32,
    pub width_pct: f32,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            enabled: false,
            font_name: "Montserrat ExtraBold".to_string(),
            font_size: 64,
            letter_spacing: 0,
            words_per_group: 3,
            highlight_color: [255, 230, 0],
            pop_animation: true,
            uppercase: false,
            x_pct: 0.5,
            y_pct: 0.82,
            width_pct: 0.86,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HookReport {
    pub total_score: u32,
    pub audio_score: u32,
    pub visual_score: u32,
    pub speech_score: u32,
    pub leading_silence_sec: f64,
    pub suggestions: Vec<HookSuggestion>,
}

#[derive(Debug, Clone)]
pub struct HookSuggestion {
    pub title: String,
    pub action_kind: &'static str,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPreset {
    pub name: String,
    pub crop: CropSettings,
    pub effects: EffectsSettings,
    pub audio: AudioSettings,
    pub trailer: TrailerSettings,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum FeedPreviewMode {
    Off,
    TikTok,
    Shorts,
    Reels,
}

impl FeedPreviewMode {
    pub fn label(&self) -> &'static str {
        match self {
            FeedPreviewMode::Off => "Симулятор: Выкл",
            FeedPreviewMode::TikTok => "TikTok UI",
            FeedPreviewMode::Shorts => "YT Shorts UI",
            FeedPreviewMode::Reels => "Reels UI",
        }
    }

    pub fn next(&self) -> Self {
        match self {
            FeedPreviewMode::Off => FeedPreviewMode::TikTok,
            FeedPreviewMode::TikTok => FeedPreviewMode::Shorts,
            FeedPreviewMode::Shorts => FeedPreviewMode::Reels,
            FeedPreviewMode::Reels => FeedPreviewMode::Off,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookVariant {
    pub label: String,
    pub banner_text: String,
    pub hook_vfx: HookVfx,
    pub banner_style: BannerStyle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookMatrixSettings {
    pub variants: Vec<HookVariant>,
    pub micro_uniquify: bool,
}

impl Default for HookMatrixSettings {
    fn default() -> Self {
        Self {
            variants: vec![
                HookVariant {
                    label: "A — Интрига".to_string(),
                    banner_text: "НИКОГДА ТАК НЕ ДЕЛАЙ".to_string(),
                    hook_vfx: HookVfx::ZoomBlur,
                    banner_style: BannerStyle::YellowBox,
                },
                HookVariant {
                    label: "B — Спорный тезис".to_string(),
                    banner_text: "ВСЕ ОШИБАЛИСЬ В ЭТОМ".to_string(),
                    hook_vfx: HookVfx::WhiteFlash,
                    banner_style: BannerStyle::RedBox,
                },
                HookVariant {
                    label: "C — Результат".to_string(),
                    banner_text: "СМОТРИ ДО КОНЦА".to_string(),
                    hook_vfx: HookVfx::CameraShake,
                    banner_style: BannerStyle::WhiteBox,
                },
            ],
            micro_uniquify: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishPackOptions {
    pub export_9x16: bool,
    pub export_16x9: bool,
    pub export_1x1: bool,
    pub export_thumbnails: bool,
    pub burn_banner_on_thumbs: bool,
}

impl Default for PublishPackOptions {
    fn default() -> Self {
        Self {
            export_9x16: true,
            export_16x9: true,
            export_1x1: true,
            export_thumbnails: true,
            burn_banner_on_thumbs: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditVersionSlot {
    pub name: String,
    pub crop: CropSettings,
    pub effects: EffectsSettings,
    pub audio: AudioSettings,
    pub silence: SilenceSettings,
    pub trailer: TrailerSettings,
    pub subtitles: SubtitleStyle,
}

impl EditVersionSlot {
    pub fn default_named(name: &str) -> Self {
        Self {
            name: name.to_string(),
            crop: CropSettings::default(),
            effects: EffectsSettings::default(),
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditDnaProfile {
    pub source_name: String,
    pub avg_shot_len_sec: f32,
    pub cuts_per_min: f32,
    pub opening_cuts_3s: usize,
    pub avg_luma: f32,
    pub contrast_spread: f32,
    pub avg_saturation: f32,
    pub warmth_bias: f32,
    pub motion_energy: f32,
    pub speech_density: f32,
    pub estimated_bpm: f32,
    pub recommended_exposure: f32,
    pub recommended_contrast: f32,
    pub recommended_saturation: f32,
    pub recommended_temperature: f32,
    pub recommend_smart_zoom: bool,
    pub recommend_jumpcut: bool,
    pub recommend_hook_vfx: HookVfx,
    pub recommend_speed_ramp: SpeedRampMode,
    pub recommend_compressor: CompressorMode,
}

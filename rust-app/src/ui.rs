use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use egui::{Color32, Key, RichText, Rounding, Stroke, Vec2};

use crate::audio_sfx::{
    detect_music_key_and_bpm, generate_auto_foley_markers, play_sfx_preview, MusicalAnalysis,
    SFX_CATALOG,
};
use crate::edit_dna::{analyze_edit_dna, apply_edit_dna};
use crate::ffmpeg::{
    cleanup_temp_work_dirs, detect_music_beats, find_ffmpeg, no_window, nvenc_available,
    output_dir, probe_video,
};
use crate::highlights::{analyze_hook_native, analyze_video_streaming};
use crate::license::{self, LicenseState};
use crate::models::{
    AnalyzePreset, AspectRatio, AudioPreset, AudioSettings, BannerStyle, CameraCue, CapcutFilter,
    ClipItem, CompressorMode, CropMode, CropSettings, EditDnaProfile, EditVersionSlot,
    EffectsSettings, FeedPreviewMode, HookMatrixSettings, HookReport, HookVariant, HookVfx,
    LumetriPreset, ProjectMeta, PublishPackOptions, ReactionShot, SfxMarker, SilenceSettings,
    SpeedRampMode, SubtitleStyle, SubtitleWord, TextAnimation, TrailerSettings,
    TrailerTransition, UserPreset,
};
use crate::nle_models::{
    BlendMode, EditorMode, MediaAsset, MediaKind, NleClipColor, NleHistory, NleSelection,
    NleSequence, NleTextClip, TargetTrack,
};
use crate::nle_preview::NlePreviewEngine;
use crate::nle_renderer::spawn_nle_render_job;
use crate::nle_timeline::NleTimelineWidget;
use crate::player::NativePlayer;
use crate::projects::{
    self, generate_thumbnail_async, load_project, new_project_id, projects_dir,
    relink_project_video, save_project, thumb_path_in, ProjectRecord, ProjectSummary,
};
use crate::reaction_cam::analyze_reaction_camera;
use crate::recovery::{
    self, format_relative_age, load_snapshot, reason_badge, recovery_dir, unix_now,
    update_panic_mirror, BackupEntry, ProjectSnapshot,
};
use crate::renderer::{
    spawn_hook_matrix_job, spawn_publish_pack_job, spawn_render_job, RenderConfig, RenderControl,
    RenderJobState,
};
use crate::storage::{
    clear_cache, clear_exports, format_bytes, scan_storage_stats, StorageStats,
};
use crate::style_pack::{
    export_style_pack, import_style_pack, StylePackMetadata, StylePackPayload,
};
use crate::theme::{
    accent_cta_button, apply_pro_theme, collapsible_card, format_timecode, ghost_button,
    ghost_button_tinted, ghost_toggle, grid_selector, grid_selector_tips, install_pro_fonts,
    pro_slider_f32, pro_slider_f32_tip, pro_slider_i32, pro_slider_i32_tip, pro_slider_u32,
    secondary_button, section_card, segmented_control_tips, with_tip, ACCENT, BG_ACTIVE_TILE,
    BG_CARD, BG_INPUT, BG_PANEL, BG_STAGE, BORDER_DIVIDER, BORDER_SUBTLE, RADIUS_CARD,
    RADIUS_CTRL, STATUS_AMBER, STATUS_GREEN, STATUS_RED, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::timeline::TimelineWidget;
use crate::updater::{
    check_for_updates_async, download_and_apply_update_async, UpdateProgress, APP_VERSION,
};
use crate::watcher::{
    detect_default_replay_dirs, CapturedReplay, ReplayWatcher, WatcherConfig,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    Home,
    Editor,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Frame,
    ColorFx,
    Text,
    Audio,
    HookAi,
    ProAi,
}

pub struct ShortCutApp {
    project: Option<ProjectMeta>,
    analyze_preset: AnalyzePreset,
    clips: Vec<ClipItem>,
    active_clip_idx: Option<usize>,
    crop: CropSettings,
    effects: EffectsSettings,
    audio: AudioSettings,
    silence: SilenceSettings,
    trailer: TrailerSettings,
    subtitles: SubtitleStyle,
    words: Vec<SubtitleWord>,

    player: NativePlayer,
    timeline: TimelineWidget,
    waveform_peaks: Vec<f32>,
    music_beats: Vec<f64>,

    tab: InspectorTab,
    loop_clip: bool,
    bypass: bool,
    show_safe_zone: bool,
    show_hotkeys: bool,
    show_presets: bool,
    new_preset_name: String,
    user_presets: Vec<UserPreset>,

    hook_report: Option<HookReport>,
    toast: Option<(String, bool, Instant)>,

    ffmpeg_ok: bool,
    nvenc_ok: bool,
    analyze_pending: Arc<Mutex<Option<(Vec<ClipItem>, Vec<f32>)>>>,
    analyze_cancel: Arc<AtomicBool>,
    analyzing: bool,
    beats_pending: Arc<Mutex<Option<(String, Vec<f64>)>>>,
    hook_pending: Arc<Mutex<Option<HookReport>>>,
    hook_analyzing: bool,
    render_state: Arc<Mutex<RenderJobState>>,
    render_ctrl: Option<RenderControl>,

    autosave_enabled: bool,
    autosave_interval_sec: u64,
    last_autosave_at: Instant,
    last_rolling_backup_at: Instant,
    last_saved_unix: Option<u64>,
    autosave_in_flight: Arc<AtomicBool>,
    show_backups: bool,
    backup_list: Vec<BackupEntry>,
    crash_recovered_banner: Option<String>,

    view: AppView,
    current_project_id: Option<String>,
    current_project_name: String,
    projects_list: Vec<ProjectSummary>,
    project_thumbs: HashMap<String, egui::TextureHandle>,
    project_search: String,

    storage_stats_pending: Arc<Mutex<Option<StorageStats>>>,
    cached_storage: Option<StorageStats>,
    show_storage: bool,
    confirm_clear_exports: bool,

    update_state: Arc<Mutex<UpdateProgress>>,
    show_updater: bool,
    startup_update_checked: bool,

    license_state: LicenseState,
    show_license: bool,
    license_key_input: String,
    license_error: Option<String>,

    version_slots: Vec<EditVersionSlot>,
    active_version_slot: usize,
    feed_preview_mode: FeedPreviewMode,
    compression_sim: bool,
    mute_test_until: Option<Instant>,
    hook_matrix: HookMatrixSettings,
    publish_pack: PublishPackOptions,
    edit_dna: Option<EditDnaProfile>,
    dna_analyzing: bool,
    dna_pending: Arc<Mutex<Option<Result<EditDnaProfile, String>>>>,
    dna_match_rhythm: bool,
    cam_analyzing: bool,
    cam_pending: Arc<Mutex<Option<Result<Vec<CameraCue>, String>>>>,
    key_analyzing: bool,
    key_pending: Arc<Mutex<Option<Result<MusicalAnalysis, String>>>>,
    replay_watcher: ReplayWatcher,
    watcher_cfg: WatcherConfig,
    captured_replays: Vec<CapturedReplay>,
    show_hunter: bool,
    pending_auto_export: bool,
    pack_name: String,
    pack_author: String,
    pack_desc: String,

    editor_mode: EditorMode,
    nle: NleSequence,
    nle_selection: NleSelection,
    nle_history: NleHistory,
    nle_timeline: NleTimelineWidget,
    nle_preview: NlePreviewEngine,
}

impl ShortCutApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_pro_fonts(&cc.egui_ctx);
        apply_pro_theme(&cc.egui_ctx);
        cleanup_temp_work_dirs();

        let rec = recovery::check_crash_recovery();
        recovery::mark_session_started();

        let ffmpeg_ok = find_ffmpeg().is_ok();
        let nvenc_ok = if ffmpeg_ok { nvenc_available() } else { false };
        let now = Instant::now();
        let license_state = license::load_current_license();
        let projects_list = projects::list_projects();
        let watcher_cfg = WatcherConfig::default();
        let replay_watcher = ReplayWatcher::new(watcher_cfg.clone());
        let version_slots = vec![
            EditVersionSlot::default_named("A"),
            EditVersionSlot::default_named("B"),
            EditVersionSlot::default_named("C"),
        ];

        let mut app = Self {
            project: None,
            analyze_preset: AnalyzePreset::Talking,
            clips: Vec::new(),
            active_clip_idx: None,
            crop: CropSettings::default(),
            effects: EffectsSettings::default(),
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
            words: Vec::new(),
            player: NativePlayer::new(),
            timeline: TimelineWidget::new(),
            waveform_peaks: Vec::new(),
            music_beats: Vec::new(),
            tab: InspectorTab::Frame,
            loop_clip: true,
            bypass: false,
            show_safe_zone: false,
            show_hotkeys: false,
            show_presets: false,
            new_preset_name: String::new(),
            user_presets: load_user_presets(),
            hook_report: None,
            toast: None,
            ffmpeg_ok,
            nvenc_ok,
            analyze_pending: Arc::new(Mutex::new(None)),
            analyze_cancel: Arc::new(AtomicBool::new(false)),
            analyzing: false,
            beats_pending: Arc::new(Mutex::new(None)),
            hook_pending: Arc::new(Mutex::new(None)),
            hook_analyzing: false,
            render_state: Arc::new(Mutex::new(RenderJobState::default())),
            render_ctrl: None,
            autosave_enabled: true,
            autosave_interval_sec: 15,
            last_autosave_at: now,
            last_rolling_backup_at: now,
            last_saved_unix: None,
            autosave_in_flight: Arc::new(AtomicBool::new(false)),
            show_backups: false,
            backup_list: Vec::new(),
            crash_recovered_banner: None,
            view: AppView::Home,
            current_project_id: None,
            current_project_name: String::new(),
            projects_list,
            project_thumbs: HashMap::new(),
            project_search: String::new(),
            storage_stats_pending: Arc::new(Mutex::new(None)),
            cached_storage: None,
            show_storage: false,
            confirm_clear_exports: false,
            update_state: Arc::new(Mutex::new(UpdateProgress::default())),
            show_updater: false,
            startup_update_checked: false,
            license_state,
            show_license: false,
            license_key_input: String::new(),
            license_error: None,
            version_slots,
            active_version_slot: 0,
            feed_preview_mode: FeedPreviewMode::Off,
            compression_sim: false,
            mute_test_until: None,
            hook_matrix: HookMatrixSettings::default(),
            publish_pack: PublishPackOptions::default(),
            edit_dna: None,
            dna_analyzing: false,
            dna_pending: Arc::new(Mutex::new(None)),
            dna_match_rhythm: false,
            cam_analyzing: false,
            cam_pending: Arc::new(Mutex::new(None)),
            key_analyzing: false,
            key_pending: Arc::new(Mutex::new(None)),
            replay_watcher,
            watcher_cfg,
            captured_replays: Vec::new(),
            show_hunter: false,
            pending_auto_export: false,
            pack_name: "My Morozov Pack".to_string(),
            pack_author: "Morozov Creator".to_string(),
            pack_desc: "Фирменный стиль (цвет + звук + титры)".to_string(),
            editor_mode: EditorMode::SmartCuts,
            nle: NleSequence::default(),
            nle_selection: NleSelection::None,
            nle_history: NleHistory::default(),
            nle_timeline: NleTimelineWidget::new(),
            nle_preview: NlePreviewEngine::new(),
        };

        if rec.crashed {
            if let Some(snap) = rec.snapshot {
                let fname = snap.project.filename.clone();
                let n_clips = snap.clips.len();
                match app.restore_snapshot(snap, &cc.egui_ctx) {
                    Ok(()) => {
                        app.view = AppView::Editor;
                        app.crash_recovered_banner = Some(format!(
                            "Аварийное восстановление: проект «{fname}» ({n_clips} сцен) автоматически открыт после вылета"
                        ));
                        app.show_toast(format!("Проект «{fname}» восстановлен после вылета"), false);
                    }
                    Err(err) => {
                        app.crash_recovered_banner =
                            Some(format!("После вылета найден бэкап, но {err}"));
                    }
                }
            }
        }
        app.backup_list = recovery::list_backups();
        app.refresh_storage_stats(&cc.egui_ctx);
        app
    }

    fn refresh_storage_stats(&self, ctx: &egui::Context) {
        let pend = Arc::clone(&self.storage_stats_pending);
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            let st = scan_storage_stats();
            if let Ok(mut g) = pend.lock() {
                *g = Some(st);
            }
            ctx_c.request_repaint();
        });
    }

    fn sync_current_project_record(&mut self, ctx: Option<&egui::Context>) {
        let Some(snap) = self.build_snapshot("autosave") else {
            return;
        };
        let pid = self
            .current_project_id
            .get_or_insert_with(|| new_project_id(snap.saved_at_unix))
            .clone();
        if self.current_project_name.trim().is_empty() {
            self.current_project_name = snap.project.filename.clone();
        }
        let rec = ProjectRecord {
            id: pid.clone(),
            name: self.current_project_name.clone(),
            created_at: snap.saved_at_unix,
            updated_at: snap.saved_at_unix,
            snapshot: snap.clone(),
        };
        let _ = save_project(&rec);
        if let Some(c) = ctx {
            let tpath = thumb_path_in(&projects_dir(), &pid);
            generate_thumbnail_async(snap.project.path.clone(), tpath, c.clone());
        }
        self.projects_list = projects::list_projects();
    }

    fn open_saved_project(&mut self, id: &str, ctx: &egui::Context) {
        match load_project(id) {
            Ok(rec) => {
                let rname = rec.name.clone();
                let rid = rec.id.clone();
                match self.restore_snapshot(rec.snapshot, ctx) {
                    Ok(()) => {
                        self.current_project_id = Some(rid);
                        self.current_project_name = rname.clone();
                        self.view = AppView::Editor;
                        self.show_toast(format!("Открыт проект «{rname}»"), false);
                    }
                    Err(e) => self.show_toast(format!("Не удалось открыть проект: {e}"), true),
                }
            }
            Err(e) => self.show_toast(e, true),
        }
    }

    fn sync_active_slot_from_ui(&mut self) {
        if self.version_slots.len() < 3 {
            self.version_slots = vec![
                EditVersionSlot::default_named("A"),
                EditVersionSlot::default_named("B"),
                EditVersionSlot::default_named("C"),
            ];
            self.active_version_slot = 0;
        }
        let idx = self.active_version_slot.min(self.version_slots.len() - 1);
        let slot = &mut self.version_slots[idx];
        slot.crop = self.crop.clone();
        slot.effects = self.effects.clone();
        slot.audio = self.audio.clone();
        slot.silence = self.silence.clone();
        slot.trailer = self.trailer.clone();
        slot.subtitles = self.subtitles.clone();
    }

    fn switch_version_slot(&mut self, next_idx: usize) {
        self.sync_active_slot_from_ui();
        if next_idx >= self.version_slots.len() || next_idx == self.active_version_slot {
            return;
        }
        self.active_version_slot = next_idx;
        let slot = self.version_slots[next_idx].clone();
        self.crop = slot.crop;
        self.effects = slot.effects;
        self.audio = slot.audio;
        self.silence = slot.silence;
        self.trailer = slot.trailer;
        self.subtitles = slot.subtitles;
        self.show_toast(format!("Переключено на версию {}", slot.name), false);
    }

    fn apply_style_pack_payload(&mut self, p: StylePackPayload) {
        self.crop = p.crop;
        self.effects = p.effects;
        self.audio = p.audio;
        self.silence = p.silence;
        self.trailer = p.trailer;
        self.subtitles = p.subtitles;
        self.sync_active_slot_from_ui();
    }

    fn build_snapshot(&mut self, reason: &str) -> Option<ProjectSnapshot> {
        self.sync_active_slot_from_ui();
        let project = self.project.as_ref()?.clone();
        Some(ProjectSnapshot {
            version: 2,
            saved_at_unix: unix_now(),
            reason: reason.to_string(),
            project,
            analyze_preset: self.analyze_preset.clone(),
            clips: self.clips.clone(),
            active_clip_idx: self.active_clip_idx,
            current_time: self.player.current_time,
            crop: self.crop.clone(),
            effects: self.effects.clone(),
            audio: self.audio.clone(),
            silence: self.silence.clone(),
            trailer: self.trailer.clone(),
            subtitles: self.subtitles.clone(),
            words: self.words.clone(),
            waveform_peaks: self.waveform_peaks.clone(),
            music_beats: self.music_beats.clone(),
            loop_clip: self.loop_clip,
            show_safe_zone: self.show_safe_zone,
            version_slots: self.version_slots.clone(),
            active_version_slot: self.active_version_slot,
            editor_mode: self.editor_mode,
            nle: self.nle.clone(),
        })
    }

    fn restore_snapshot(&mut self, snap: ProjectSnapshot, ctx: &egui::Context) -> Result<(), String> {
        if !Path::new(&snap.project.path).is_file() {
            return Err(format!("исходный файл не найден: {}", snap.project.path));
        }
        self.player.stop();
        self.analyze_cancel.store(true, Ordering::SeqCst);
        self.analyzing = false;

        let saved_ts = snap.saved_at_unix;
        let mirror_snap = snap.clone();

        self.project = Some(snap.project.clone());
        self.analyze_preset = snap.analyze_preset;
        self.clips = snap.clips;
        self.active_clip_idx = snap.active_clip_idx.filter(|&i| i < self.clips.len()).or_else(|| {
            if self.clips.is_empty() { None } else { Some(0) }
        });
        self.crop = snap.crop;
        self.effects = snap.effects;
        self.audio = snap.audio;
        self.silence = snap.silence;
        self.trailer = snap.trailer;
        self.subtitles = snap.subtitles;
        self.words = snap.words;
        self.waveform_peaks = snap.waveform_peaks;
        self.music_beats = snap.music_beats;
        self.loop_clip = snap.loop_clip;
        self.show_safe_zone = snap.show_safe_zone;
        if snap.version_slots.len() >= 3 {
            self.version_slots = snap.version_slots;
            self.active_version_slot = snap.active_version_slot.min(self.version_slots.len() - 1);
        } else {
            self.version_slots = vec![
                EditVersionSlot {
                    name: "A".to_string(),
                    crop: self.crop.clone(),
                    effects: self.effects.clone(),
                    audio: self.audio.clone(),
                    silence: self.silence.clone(),
                    trailer: self.trailer.clone(),
                    subtitles: self.subtitles.clone(),
                },
                EditVersionSlot::default_named("B"),
                EditVersionSlot::default_named("C"),
            ];
            self.active_version_slot = 0;
        }
        self.hook_report = None;
        self.editor_mode = snap.editor_mode;
        self.nle = snap.nle;
        self.nle_selection = NleSelection::None;
        self.nle_history.clear();
        self.last_saved_unix = Some(saved_ts);
        self.last_autosave_at = Instant::now();

        self.player.seek_single_frame(&snap.project, snap.current_time, ctx);
        update_panic_mirror(Some(mirror_snap));

        if self.waveform_peaks.is_empty() || self.clips.is_empty() {
            self.run_analysis(ctx);
        }
        Ok(())
    }

    fn trigger_autosave(&mut self, reason: &str, also_rolling: bool) {
        let Some(snap) = self.build_snapshot(reason) else {
            return;
        };
        self.last_autosave_at = Instant::now();
        self.last_saved_unix = Some(snap.saved_at_unix);
        update_panic_mirror(Some(snap.clone()));

        if self
            .autosave_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let pid_opt = self.current_project_id.clone();
        let pname = self.current_project_name.clone();
        let flag = Arc::clone(&self.autosave_in_flight);
        std::thread::spawn(move || {
            let _ = recovery::write_autosave(&snap);
            if let Some(pid) = pid_opt {
                let rec = ProjectRecord {
                    id: pid,
                    name: if pname.trim().is_empty() { snap.project.filename.clone() } else { pname },
                    created_at: snap.saved_at_unix,
                    updated_at: snap.saved_at_unix,
                    snapshot: snap.clone(),
                };
                let _ = save_project(&rec);
            }
            if also_rolling {
                let mut rsnap = snap;
                if rsnap.reason == "autosave" {
                    rsnap.reason = "rolling".to_string();
                }
                let _ = recovery::write_rolling_backup(&rsnap);
            }
            flag.store(false, Ordering::SeqCst);
        });
    }

    fn save_manual_backup(&mut self) {
        let Some(snap) = self.build_snapshot("manual") else {
            self.show_toast("Откройте видео, чтобы сохранить бэкап.", true);
            return;
        };
        update_panic_mirror(Some(snap.clone()));
        let r1 = recovery::write_autosave(&snap);
        let r2 = recovery::write_rolling_backup(&snap);
        self.last_autosave_at = Instant::now();
        self.last_rolling_backup_at = Instant::now();
        self.last_saved_unix = Some(snap.saved_at_unix);
        self.backup_list = recovery::list_backups();
        if r1.is_ok() && r2.is_ok() {
            self.show_toast("Бэкап проекта сохранён", false);
        } else {
            self.show_toast("Не удалось записать бэкап проекта", true);
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.toast = Some((msg.into(), is_err, Instant::now()));
    }

    fn open_video_path(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.player.stop();
        let path_str = path.to_string_lossy().to_string();
        match probe_video(&path_str) {
            Ok(meta) => {
                self.project = Some(meta.clone());
                self.clips.clear();
                self.active_clip_idx = None;
                self.waveform_peaks.clear();
                self.hook_report = None;
                self.current_project_id = Some(new_project_id(unix_now()));
                self.current_project_name = meta.filename.clone();
                self.view = AppView::Editor;
                self.player.seek_single_frame(&meta, 0.0, ctx);
                self.run_analysis(ctx);
                self.sync_current_project_record(Some(ctx));
                self.trigger_autosave("autosave", false);
                self.show_toast(format!("Открыто: {}", meta.filename), false);
            }
            Err(err) => {
                self.show_toast(format!("Ошибка открытия: {err}"), true);
            }
        }
    }

    fn run_analysis(&mut self, ctx: &egui::Context) {
        let Some(ref meta) = self.project else {
            return;
        };
        // Cancel any previous in-flight analysis cleanly before starting a new pass
        self.analyze_cancel.store(true, Ordering::SeqCst);
        let cancel = Arc::new(AtomicBool::new(false));
        self.analyze_cancel = Arc::clone(&cancel);
        if let Ok(mut g) = self.analyze_pending.lock() {
            *g = None;
        }
        self.analyzing = true;
        let path = meta.path.clone();
        let dur = meta.duration;
        let preset = self.analyze_preset.clone();
        let out_arc = Arc::clone(&self.analyze_pending);
        let ctx_c = ctx.clone();

        std::thread::spawn(move || {
            let (clips, peaks) = analyze_video_streaming(&path, dur, &preset, 500, &cancel);
            if !cancel.load(Ordering::Relaxed) {
                if let Ok(mut g) = out_arc.lock() {
                    *g = Some((clips, peaks));
                }
                ctx_c.request_repaint();
            }
        });
    }

    fn apply_preset_defaults(&mut self, preset: AnalyzePreset, ctx: &egui::Context) {
        self.analyze_preset = preset.clone();
        match preset {
            AnalyzePreset::Talking => {
                self.crop.aspect_ratio = AspectRatio::Vertical9x16;
                self.crop.mode = CropMode::Center;
                self.silence.enabled = true;
                self.trailer.merge_clips = false;
            }
            AnalyzePreset::Gameplay => {
                self.crop.aspect_ratio = AspectRatio::Vertical9x16;
                self.crop.mode = CropMode::Center;
                self.silence.enabled = false;
                self.trailer.merge_clips = false;
            }
            AnalyzePreset::Streamer => {
                self.crop.aspect_ratio = AspectRatio::Vertical9x16;
                self.crop.mode = CropMode::StreamerLayout;
                self.silence.enabled = false;
                self.trailer.merge_clips = false;
            }
            AnalyzePreset::Trailer => {
                self.crop.aspect_ratio = AspectRatio::Cinema239;
                self.crop.mode = CropMode::Center;
                self.silence.enabled = false;
                self.trailer.merge_clips = true;
                self.trailer.transition = TrailerTransition::DipBlack;
                self.trailer.auto_sfx = true;
                self.trailer.lowpass_intro = true;
                self.effects.bloom_strength = 0.35;
                self.effects.film_grain = 0.22;
                self.effects.lumetri.preset = LumetriPreset::TealOrange;
            }
        }
        if self.project.is_some() {
            self.run_analysis(ctx);
        }
    }

    fn select_clip(&mut self, idx: usize, ctx: &egui::Context) {
        if idx < self.clips.len() {
            self.active_clip_idx = Some(idx);
            let st = self.clips[idx].start;
            if let Some(ref meta) = self.project {
                self.player.stop();
                self.player.seek_single_frame(meta, st, ctx);
            }
        }
    }

    fn razor_split(&mut self, ctx: &egui::Context) {
        let Some(idx) = self.active_clip_idx else {
            return;
        };
        if idx >= self.clips.len() {
            return;
        }
        let t = self.player.current_time;
        let orig = self.clips[idx].clone();
        if t <= orig.start + 0.6 || t >= orig.end - 0.6 {
            self.show_toast("Поставьте ползунок внутри клипа для разреза.", true);
            return;
        }
        self.clips[idx].end = (t * 100.0).round() / 100.0;
        let right = ClipItem {
            id: format!("clip_{}", self.clips.len() + 1),
            title: format!("{} (ч.2)", orig.title),
            start: (t * 100.0).round() / 100.0,
            end: orig.end,
            score: orig.score,
            reason: "Разрез по таймлайну".to_string(),
            selected: orig.selected,
        };
        self.clips.insert(idx + 1, right);
        self.select_clip(idx + 1, ctx);
        self.trigger_autosave("autosave", false);
        self.show_toast(format!("Разрезано на {:.1}с", t), false);
    }

    fn start_export(&mut self, ctx: &egui::Context) {
        if !self.license_state.is_active() {
            self.show_license = true;
            self.show_toast("Активируйте Morozov Studio Pro для экспорта видео", true);
            return;
        }
        let Some(ref meta) = self.project else {
            self.show_toast("Сначала откройте видеофайл.", true);
            return;
        };
        if let Ok(st) = self.render_state.lock() {
            if st.running {
                return;
            }
        }
        if !self.clips.iter().any(|c| c.selected) {
            self.show_toast("Отметьте хотя бы одну сцену для экспорта.", true);
            return;
        }

        if let Ok(mut st) = self.render_state.lock() {
            st.running = true;
            st.progress = 1.0;
            st.message = "Запуск нативного FFmpeg рендера...".to_string();
            st.outputs.clear();
            st.error = None;
        }

        let cfg = RenderConfig {
            project: meta.clone(),
            clips: self.clips.clone(),
            crop: self.crop.clone(),
            effects: self.effects.clone(),
            audio: self.audio.clone(),
            silence: self.silence.clone(),
            trailer: self.trailer.clone(),
            subtitles: self.subtitles.clone(),
            words: self.words.clone(),
            metadata_comment: None,
        };
        let ctrl = RenderControl::new(Some(ctx.clone()));
        self.render_ctrl = Some(ctrl.clone());
        self.trigger_autosave("autosave", true);
        spawn_render_job(cfg, Arc::clone(&self.render_state), ctrl);
    }

    fn active_or_first_clip(&self, meta: &ProjectMeta) -> ClipItem {
        self.active_clip_idx
            .and_then(|i| self.clips.get(i).cloned())
            .or_else(|| self.clips.first().cloned())
            .unwrap_or_else(|| ClipItem {
                id: "clip_1".to_string(),
                title: "Клип #1".to_string(),
                start: 0.0,
                end: meta.duration.min(30.0).max(1.0),
                score: 90.0,
                reason: "Выделенный клип".to_string(),
                selected: true,
            })
    }

    fn start_publish_pack(&mut self, ctx: &egui::Context) {
        if !self.license_state.is_active() {
            self.show_license = true;
            self.show_toast("Активируйте Morozov Studio Pro для экспорта пакета", true);
            return;
        }
        let Some(meta) = self.project.clone() else {
            self.show_toast("Сначала откройте видеофайл.", true);
            return;
        };
        if self.render_state.lock().map(|s| s.running).unwrap_or(false) {
            return;
        }
        let clip = self.active_or_first_clip(&meta);
        if let Ok(mut st) = self.render_state.lock() {
            st.running = true;
            st.progress = 1.0;
            st.message = "Запуск 1-проходного пакета публикации...".to_string();
            st.outputs.clear();
            st.error = None;
        }
        let cfg = RenderConfig {
            project: meta,
            clips: self.clips.clone(),
            crop: self.crop.clone(),
            effects: self.effects.clone(),
            audio: self.audio.clone(),
            silence: self.silence.clone(),
            trailer: self.trailer.clone(),
            subtitles: self.subtitles.clone(),
            words: self.words.clone(),
            metadata_comment: None,
        };
        let ctrl = RenderControl::new(Some(ctx.clone()));
        self.render_ctrl = Some(ctrl.clone());
        spawn_publish_pack_job(
            cfg,
            clip,
            self.publish_pack.clone(),
            Arc::clone(&self.render_state),
            ctrl,
        );
    }

    fn start_hook_matrix(&mut self, ctx: &egui::Context) {
        if !self.license_state.is_active() {
            self.show_license = true;
            self.show_toast("Активируйте Morozov Studio Pro для экспорта Хук-Матрицы", true);
            return;
        }
        let Some(meta) = self.project.clone() else {
            self.show_toast("Сначала откройте видеофайл.", true);
            return;
        };
        if self.render_state.lock().map(|s| s.running).unwrap_or(false) {
            return;
        }
        let clip = self.active_or_first_clip(&meta);
        if let Ok(mut st) = self.render_state.lock() {
            st.running = true;
            st.progress = 1.0;
            st.message = "Запуск A/B Хук-Матрицы...".to_string();
            st.outputs.clear();
            st.error = None;
        }
        let cfg = RenderConfig {
            project: meta,
            clips: self.clips.clone(),
            crop: self.crop.clone(),
            effects: self.effects.clone(),
            audio: self.audio.clone(),
            silence: self.silence.clone(),
            trailer: self.trailer.clone(),
            subtitles: self.subtitles.clone(),
            words: self.words.clone(),
            metadata_comment: None,
        };
        let ctrl = RenderControl::new(Some(ctx.clone()));
        self.render_ctrl = Some(ctrl.clone());
        spawn_hook_matrix_job(
            cfg,
            clip,
            self.hook_matrix.clone(),
            Arc::clone(&self.render_state),
            ctrl,
        );
    }

    fn create_new_nle_project(&mut self, ctx: &egui::Context) {
        self.player.stop();
        self.nle_preview.stop();
        self.project = None;
        self.clips.clear();
        self.active_clip_idx = None;
        self.nle = NleSequence::default();
        self.nle_selection = NleSelection::None;
        self.nle_history.clear();
        self.nle_preview.current_time = 0.0;
        self.editor_mode = EditorMode::FullNle;
        self.current_project_id = Some(new_project_id(unix_now()));
        self.current_project_name = "Новый монтаж".to_string();
        self.crop.aspect_ratio = AspectRatio::Horizontal16x9;
        self.view = AppView::Editor;
        let _ = ctx;
        self.show_toast("Создан пустой проект полного монтажа", false);
    }

    fn import_nle_paths(&mut self, paths: Vec<PathBuf>, place_first: bool, ctx: &egui::Context) {
        let mut added = 0_usize;
        let mut first_sel: Option<NleSelection> = None;
        for path in paths {
            let Some(kind) = MediaKind::from_path(&path) else {
                continue;
            };
            let pstr = path.to_string_lossy().to_string();
            let fname = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "media".to_string());

            let asset = match kind {
                MediaKind::Video => {
                    if let Ok(m) = probe_video(&pstr) {
                        MediaAsset {
                            id: String::new(),
                            path: pstr,
                            filename: fname,
                            kind,
                            duration: m.duration.max(0.5),
                            width: m.width,
                            height: m.height,
                            fps: m.fps,
                            has_audio: m.has_audio,
                        }
                    } else {
                        continue;
                    }
                }
                MediaKind::Image => {
                    let (w, h) = image::image_dimensions(&path).unwrap_or((1280, 720));
                    MediaAsset {
                        id: String::new(),
                        path: pstr,
                        filename: fname,
                        kind,
                        duration: 5.0,
                        width: w,
                        height: h,
                        fps: 0.0,
                        has_audio: false,
                    }
                }
                MediaKind::Audio => {
                    let dur = probe_video(&pstr).map(|m| m.duration).unwrap_or(30.0).max(0.5);
                    MediaAsset {
                        id: String::new(),
                        path: pstr,
                        filename: fname,
                        kind,
                        duration: dur,
                        width: 0,
                        height: 0,
                        fps: 0.0,
                        has_audio: true,
                    }
                }
            };

            let id = self.nle.upsert_asset(asset);
            added += 1;
            if place_first && first_sel.is_none() {
                let target = match kind {
                    MediaKind::Video => TargetTrack::V1,
                    MediaKind::Image => TargetTrack::V2,
                    MediaKind::Audio => TargetTrack::A2,
                };
                self.nle_history.record(&self.nle);
                first_sel = self.nle.add_asset_to_track(&id, target, None);
            }
        }
        if let Some(sel) = first_sel {
            self.nle_selection = sel;
            self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
        }
        if added > 0 {
            self.show_toast(format!("Добавлено исходников: {added}"), false);
        } else {
            self.show_toast("Не найдены поддерживаемые видео/фото/аудио файлы", true);
        }
    }

    fn import_nle_files_dialog(&mut self, ctx: &egui::Context) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter(
                "Медиафайлы (Видео / Фото / Аудио)",
                &["mp4", "mov", "mkv", "webm", "avi", "m4v", "png", "jpg", "jpeg", "webp", "mp3", "wav", "m4a", "aac", "ogg"],
            )
            .pick_files()
        {
            self.import_nle_paths(paths, self.nle.video_clips.is_empty(), ctx);
        }
    }

    fn nle_add_text_at_playhead(&mut self) {
        self.nle_history.record(&self.nle);
        let id = self.nle.next_id("tx");
        let st = self.nle_preview.current_time.max(0.0);
        self.nle.text_clips.push(NleTextClip::default_at(id, "Новый титр".to_string(), st, 4.0));
        self.nle_selection = NleSelection::Text(self.nle.text_clips.len() - 1);
        self.show_toast("Добавлен текстовый титр на T1", false);
    }

    fn nle_split_selected(&mut self, ctx: &egui::Context) {
        if let Some(right) = self.nle.split_at(self.nle_selection, self.nle_preview.current_time) {
            self.nle_selection = right;
            self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
            self.show_toast("Клип разрезан по плейхеду", false);
        } else {
            self.show_toast("Выберите клип и поставьте ползунок внутри него", true);
        }
    }

    fn nle_delete_selected(&mut self, ripple: bool) {
        if self.nle_selection == NleSelection::None {
            return;
        }
        self.nle_history.record(&self.nle);
        self.nle.delete_selection(self.nle_selection, ripple);
        self.nle_selection = NleSelection::None;
        self.show_toast(if ripple { "Удалено со сдвигом" } else { "Клип удалён" }, false);
    }

    fn nle_undo(&mut self, ctx: &egui::Context) {
        if let Some(prev) = self.nle_history.undo(&self.nle) {
            self.nle = prev;
            self.nle_selection = NleSelection::None;
            self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
            self.show_toast("Отмена (Ctrl+Z)", false);
        }
    }

    fn nle_redo(&mut self, ctx: &egui::Context) {
        if let Some(next) = self.nle_history.redo(&self.nle) {
            self.nle = next;
            self.nle_selection = NleSelection::None;
            self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
            self.show_toast("Повтор (Ctrl+Y)", false);
        }
    }

    fn start_nle_export(&mut self, ctx: &egui::Context) {
        if !self.license_state.is_active() {
            self.show_license = true;
            self.show_toast("Активируйте Morozov Studio Pro для экспорта ролика", true);
            return;
        }
        if self.nle.total_duration() < 0.2 {
            self.show_toast("Таймлайн монтажа пуст — добавьте исходники", true);
            return;
        }
        if self.render_state.lock().map(|s| s.running).unwrap_or(false) {
            return;
        }
        if let Ok(mut st) = self.render_state.lock() {
            st.running = true;
            st.progress = 1.0;
            st.message = "Запуск многодорожечного рендера монтажа...".to_string();
            st.outputs.clear();
            st.error = None;
        }
        let ctrl = RenderControl::new(Some(ctx.clone()));
        self.render_ctrl = Some(ctrl.clone());
        spawn_nle_render_job(
            self.nle.clone(),
            self.crop.clone(),
            self.effects.clone(),
            self.audio.clone(),
            Arc::clone(&self.render_state),
            ctrl,
        );
    }

    fn send_smart_cuts_to_nle(&mut self, ctx: &egui::Context) {
        let Some(meta) = self.project.clone() else {
            self.editor_mode = EditorMode::FullNle;
            return;
        };
        self.player.stop();
        self.nle_history.record(&self.nle);
        self.nle.import_from_smart_cuts(&meta, &self.clips, &self.effects, &self.audio, &self.trailer);
        self.nle_selection = if !self.nle.video_clips.is_empty() {
            NleSelection::Video(0)
        } else {
            NleSelection::None
        };
        self.nle_preview.current_time = 0.0;
        self.editor_mode = EditorMode::FullNle;
        self.nle_preview.request_at(&self.nle, 0.0, false, ctx);
        self.show_toast("Сцены, цвет, музыка и титры перенесены в Полный монтаж!", false);
    }

    fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        if self.editor_mode == EditorMode::FullNle && self.view == AppView::Editor {
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Z)) {
                self.nle_undo(ctx);
                return;
            }
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Y)) {
                self.nle_redo(ctx);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Delete)) {
                let shift = ctx.input(|i| i.modifiers.shift);
                self.nle_delete_selected(shift);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::C)) {
                self.nle_history.record(&self.nle);
                self.nle_split_selected(ctx);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Space)) {
                self.nle_preview.toggle_play(&self.nle, self.loop_clip, ctx);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                let step = if ctx.input(|i| i.modifiers.shift) { 1.0 } else { 1.0 / 30.0 };
                self.nle_preview.stop();
                self.nle_preview.request_at(&self.nle, (self.nle_preview.current_time - step).max(0.0), false, ctx);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                let step = if ctx.input(|i| i.modifiers.shift) { 1.0 } else { 1.0 / 30.0 };
                self.nle_preview.stop();
                self.nle_preview.request_at(&self.nle, self.nle_preview.current_time + step, false, ctx);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::B)) {
                self.bypass = !self.bypass;
                return;
            }
        }
        let meta_opt = self.project.clone();
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::O)) {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Видео", &["mp4", "mov", "mkv", "webm", "avi"])
                .pick_file()
            {
                self.open_video_path(path, ctx);
            }
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S)) {
            self.save_manual_backup();
        }
        if ctx.input(|i| i.key_pressed(Key::B)) {
            self.bypass = !self.bypass;
            self.show_toast(if self.bypass { "Оригинал (До эффектов)" } else { "Студия (С эффектами)" }, false);
        }
        if ctx.input(|i| i.key_pressed(Key::C)) {
            self.razor_split(ctx);
        }
        if let Some(ref meta) = meta_opt {
            if ctx.input(|i| i.key_pressed(Key::Space)) {
                let (cs, ce) = self
                    .active_clip_idx
                    .and_then(|ix| self.clips.get(ix))
                    .map(|c| (c.start, c.end))
                    .unwrap_or((0.0, meta.duration));
                let st = if self.player.current_time >= ce || self.player.current_time < cs {
                    cs
                } else {
                    self.player.current_time
                };
                self.player.toggle_play(meta, st, ce, self.loop_clip, cs, self.effects.speed, self.audio.voice_volume, ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                let step = if ctx.input(|i| i.modifiers.shift) { 1.0 } else { 1.0 / meta.fps.max(24.0) };
                self.player.stop();
                self.player.seek_single_frame(meta, self.player.current_time - step, ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                let step = if ctx.input(|i| i.modifiers.shift) { 1.0 } else { 1.0 / meta.fps.max(24.0) };
                self.player.stop();
                self.player.seek_single_frame(meta, self.player.current_time + step, ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::J)) {
                self.player.stop();
                self.player.seek_single_frame(meta, self.player.current_time - 2.0, ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::K)) {
                self.player.stop();
            }
            if ctx.input(|i| i.key_pressed(Key::L)) {
                self.player.stop();
                self.player.seek_single_frame(meta, self.player.current_time + 2.0, ctx);
            }
        }
    }
}

impl eframe::App for ShortCutApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.analyze_cancel.store(true, Ordering::SeqCst);
        if let Some(ref c) = self.render_ctrl {
            c.cancel();
        }
        self.player.stop();
        self.nle_preview.stop();
        self.sync_current_project_record(None);
        if let Some(snap) = self.build_snapshot("exit") {
            let _ = recovery::write_autosave(&snap);
        }
        update_panic_mirror(None);
        recovery::mark_session_clean_exit();
        cleanup_temp_work_dirs();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.startup_update_checked {
            self.startup_update_checked = true;
            check_for_updates_async(Arc::clone(&self.update_state), ctx.clone());
        }
        if self
            .update_state
            .lock()
            .map(|u| u.ready_to_restart)
            .unwrap_or(false)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if let Some(st) = self.storage_stats_pending.lock().ok().and_then(|mut g| g.take()) {
            self.cached_storage = Some(st);
        }
        // Poll Replay Hunter captured files
        let new_replays = self.replay_watcher.take_new_events();
        if !new_replays.is_empty() {
            let mut last_path: Option<PathBuf> = None;
            let mut last_name = String::new();
            for ev in new_replays {
                last_path = Some(ev.path.clone());
                last_name = ev.filename.clone();
                self.captured_replays.insert(0, ev);
            }
            self.captured_replays.truncate(50);
            self.show_toast(format!("Пойман откат: {last_name}"), false);
            if self.watcher_cfg.auto_open {
                if let Some(p) = last_path {
                    self.pending_auto_export = self.watcher_cfg.auto_export;
                    self.open_video_path(p, ctx);
                }
            }
        }
        // Poll Edit DNA, Reaction Camera AI, Musical Key/BPM
        if let Some(res) = self.dna_pending.lock().ok().and_then(|mut g| g.take()) {
            self.dna_analyzing = false;
            match res {
                Ok(dna) => {
                    self.edit_dna = Some(dna);
                    self.show_toast("Edit DNA референса извлечён", false);
                }
                Err(e) => self.show_toast(format!("Edit DNA: {e}"), true),
            }
        }
        if let Some(res) = self.cam_pending.lock().ok().and_then(|mut g| g.take()) {
            self.cam_analyzing = false;
            match res {
                Ok(cues) => {
                    let n = cues.len();
                    self.crop.streamer.camera_cues = cues;
                    self.show_toast(format!("Авто-Режиссёр: найдено {n} сцен смены ракурса"), false);
                }
                Err(e) => self.show_toast(format!("Авто-Режиссёр: {e}"), true),
            }
        }
        if let Some(res) = self.key_pending.lock().ok().and_then(|mut g| g.take()) {
            self.key_analyzing = false;
            match res {
                Ok(ma) => {
                    self.audio.tuned_sfx_root_hz = ma.root_hz;
                    self.audio.tuned_sfx_bpm = ma.bpm;
                    self.audio.tuned_sfx_key_label = format!("{} • {:.0} BPM", ma.key_label, ma.bpm);
                    self.show_toast(format!("Тональность: {} ({:.0} BPM)", ma.key_label, ma.bpm), false);
                }
                Err(e) => self.show_toast(format!("Анализ тональности: {e}"), true),
            }
        }
        // Expire 1.5s Mute-Scroll Test smoothly
        if let Some(until) = self.mute_test_until {
            if Instant::now() >= until {
                self.mute_test_until = None;
                self.player.stop();
                self.show_toast("Mute-Scroll тест 1.5с завершён", false);
            } else {
                ctx.request_repaint();
            }
        }
        // 1. Poll background analysis, music beats & hook audit results
        if self.analyzing {
            let taken = self.analyze_pending.lock().ok().and_then(|mut g| g.take());
            if let Some((clips, peaks)) = taken {
                self.analyzing = false;
                self.clips = clips;
                self.waveform_peaks = peaks;
                if !self.clips.is_empty() {
                    self.select_clip(0, ctx);
                }
                self.sync_current_project_record(Some(ctx));
                self.trigger_autosave("autosave", false);
                if self.pending_auto_export {
                    self.pending_auto_export = false;
                    if self.license_state.is_active() {
                        self.start_export(ctx);
                    }
                }
            }
        }

        // Periodic autosave + rolling backup
        if self.autosave_enabled
            && self.project.is_some()
            && self.last_autosave_at.elapsed() >= Duration::from_secs(self.autosave_interval_sec)
        {
            let do_rolling = self.last_rolling_backup_at.elapsed() >= Duration::from_secs(120);
            if do_rolling {
                self.last_rolling_backup_at = Instant::now();
            }
            self.trigger_autosave("autosave", do_rolling);
        }
        if let Some((music_path, beats)) = self.beats_pending.lock().ok().and_then(|mut g| g.take()) {
            let n_beats = beats.len();
            self.music_beats = beats;
            self.audio.music_path = Some(music_path);
            self.show_toast(format!("Музыка загружена ({n_beats} битов)"), false);
        }
        if let Some(rep) = self.hook_pending.lock().ok().and_then(|mut g| g.take()) {
            self.hook_analyzing = false;
            self.hook_report = Some(rep);
        }

        // 2. Poll player frames & drag-and-drop video/image/audio files
        self.player.poll_frame(ctx);
        if self.editor_mode == EditorMode::FullNle && self.view == AppView::Editor {
            self.nle_preview.tick(&self.nle, self.loop_clip, ctx);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            if self.editor_mode == EditorMode::FullNle && self.view == AppView::Editor {
                self.import_nle_paths(dropped, self.nle.video_clips.is_empty(), ctx);
            } else if let Some(p) = dropped.into_iter().next() {
                self.open_video_path(p, ctx);
            }
        }
        self.handle_hotkeys(ctx);

        // Expire toast
        if let Some((_, _, at)) = self.toast {
            if at.elapsed() > Duration::from_secs(3) {
                self.toast = None;
            }
        }

        // --- TOP BAR (Morozov Studio Pro Toolbar) ---
        egui::TopBottomPanel::top("topbar")
            .exact_height(50.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(16.0, 9.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_DIVIDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand Monogram "M" + Morozov Studio
                    let (mr, _) = ui.allocate_exact_size(Vec2::new(24.0, 24.0), egui::Sense::hover());
                    let mp = ui.painter_at(mr);
                    mp.rect_filled(mr, Rounding::same(6.0), ACCENT);
                    mp.text(
                        mr.center(),
                        egui::Align2::CENTER_CENTER,
                        "M",
                        egui::FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Morozov Studio")
                            .strong()
                            .size(15.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);

                    if self.view == AppView::Editor {
                        if with_tip(ghost_button(ui, "← Проекты"), "Главный экран", "Вернуться к списку проектов (текущий проект сохранится автоматически).").clicked() {
                            self.player.stop();
                            self.nle_preview.stop();
                            self.sync_current_project_record(Some(ctx));
                            self.view = AppView::Home;
                        }
                    }

                    if with_tip(ghost_button(ui, "Открыть видео"), "Открыть видеофайл (Ctrl+O)", "Загрузить ролик напрямую с диска без копирования для быстрой нарезки.").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Видео", &["mp4", "mov", "mkv", "webm", "avi"])
                            .pick_file()
                        {
                            self.open_video_path(path, ctx);
                        }
                    }

                    if self.view == AppView::Editor {
                        ui.add_space(6.0);
                        if with_tip(
                            ghost_toggle(ui, self.editor_mode == EditorMode::SmartCuts, "Нарезки"),
                            "Режим AI-нарезок",
                            "Автоматический поиск лучших моментов, Shorts/TikTok/Reels, Edit DNA и Хук-Матрица.",
                        )
                        .clicked()
                        {
                            self.nle_preview.stop();
                            self.editor_mode = EditorMode::SmartCuts;
                        }
                        if with_tip(
                            ghost_toggle(ui, self.editor_mode == EditorMode::FullNle, "Монтаж"),
                            "Режим полного монтажа (Premiere / CapCut)",
                            "Много исходников, дорожки V1/V2/A1/A2/T1, масштаб, прозрачность, цвет и режимы наложения.",
                        )
                        .clicked()
                        {
                            self.player.stop();
                            if self.nle.video_clips.is_empty() && self.project.is_some() {
                                self.send_smart_cuts_to_nle(ctx);
                            } else {
                                self.editor_mode = EditorMode::FullNle;
                                self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
                            }
                        }

                        ui.add_space(6.0);
                        for slot_idx in 0..3 {
                            let lbl = self.version_slots.get(slot_idx).map(|s| s.name.as_str()).unwrap_or("A");
                            if with_tip(
                                ghost_toggle(ui, self.active_version_slot == slot_idx, lbl),
                                &format!("Версия монтажа {lbl}"),
                                "Переключайтесь между 3 независимыми вариантами стиля (A / B / C) внутри одного проекта.",
                            )
                            .clicked()
                            {
                                self.switch_version_slot(slot_idx);
                            }
                        }
                        if self.editor_mode == EditorMode::SmartCuts {
                            if let Some(ref meta) = self.project {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "{}  •  {}×{}  •  {:.0} FPS",
                                        meta.filename, meta.width, meta.height, meta.fps
                                    ))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                                );
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.view == AppView::Editor {
                            let is_rendering =
                                self.render_state.lock().map(|s| s.running).unwrap_or(false);
                            if self.editor_mode == EditorMode::FullNle {
                                if with_tip(
                                    accent_cta_button(ui, "Экспорт ролика", self.nle.total_duration() > 0.2 && !is_rendering),
                                    "Экспорт готового ролика",
                                    "Склеить все дорожки V1/V2/A1/A2/T1 с цветом, прозрачностью и мастерингом звука в итоговый MP4.",
                                )
                                .clicked()
                                {
                                    self.start_nle_export(ctx);
                                }
                            } else {
                                let exp_lbl = if self.trailer.merge_clips {
                                    "Собрать Трейлер"
                                } else {
                                    "Экспорт"
                                };
                                if with_tip(
                                    accent_cta_button(ui, exp_lbl, self.project.is_some() && !is_rendering),
                                    "Экспорт отмеченных сцен",
                                    "Отрендерить выбранные клипы (или склеить AAA-трейлер) в папку output/.",
                                )
                                .clicked()
                                {
                                    self.start_export(ctx);
                                }
                            }
                            ui.add_space(4.0);
                        }

                        if with_tip(ghost_button(ui, "?"), "Горячие клавиши", "Открыть шпаргалку по всем клавишам быстрого монтажа (Space, C, Ctrl+Z, Delete, J/K/L).").clicked() {
                            self.show_hotkeys = !self.show_hotkeys;
                        }
                        if self.view == AppView::Editor && with_tip(ghost_button(ui, "Пакеты"), "Пресеты и стиль-паки (.mrzpack)", "Сохраняйте, применяйте и делитесь зашифрованными наборами цвета, звука и титров.").clicked() {
                            self.show_presets = !self.show_presets;
                        }
                        if with_tip(ghost_button(ui, "Бэкапы"), "Автосейвы и бэкапы", "Просмотреть и восстановить историю автосохранений и аварийных снимков проекта.").clicked() {
                            self.show_backups = !self.show_backups;
                            if self.show_backups {
                                self.backup_list = recovery::list_backups();
                            }
                        }

                        // Replay Hunter Button
                        let hunt_cnt = self.captured_replays.len();
                        let hunt_lbl = if hunt_cnt > 0 {
                            format!("● Охотник ({hunt_cnt})")
                        } else if self.watcher_cfg.enabled {
                            "● Охотник".to_string()
                        } else {
                            "Охотник".to_string()
                        };
                        let hunt_col = if hunt_cnt > 0 {
                            STATUS_AMBER
                        } else if self.watcher_cfg.enabled {
                            STATUS_GREEN
                        } else {
                            TEXT_SECONDARY
                        };
                        if with_tip(
                            ghost_button_tinted(ui, &hunt_lbl, hunt_col),
                            "Охотник за клипами (OBS / ShadowPlay)",
                            "Автоматически подхватывает новые откаты из папки записи в фоне (0% нагрузки).",
                        )
                        .clicked()
                        {
                            self.show_hunter = !self.show_hunter;
                        }

                        // License Pill
                        let lic_lbl = if self.license_state.is_active() {
                            "● PRO"
                        } else {
                            "● Активация"
                        };
                        let lic_col = if self.license_state.is_active() {
                            STATUS_GREEN
                        } else {
                            STATUS_AMBER
                        };
                        if with_tip(
                            ghost_button_tinted(ui, lic_lbl, lic_col),
                            "Лицензия Morozov Studio Pro",
                            "Статус лицензии, HWID устройства и активация персонального ключа Ed25519.",
                        )
                        .clicked()
                        {
                            self.show_license = !self.show_license;
                        }

                        // In-App Updater Button with blue badge dot when newer release exists
                        let has_update = self
                            .update_state
                            .lock()
                            .ok()
                            .and_then(|u| u.info.as_ref().map(|i| i.is_newer))
                            .unwrap_or(false);
                        let upd_text = if has_update { "• Обновления" } else { "Обновления" };
                        let upd_col = if has_update { ACCENT } else { TEXT_SECONDARY };
                        if with_tip(
                            ghost_button_tinted(ui, upd_text, upd_col),
                            "Центр обновлений",
                            "Проверить и установить свежую версию Morozov Studio прямо из программы.",
                        )
                        .clicked()
                        {
                            self.show_updater = !self.show_updater;
                            if self.show_updater {
                                check_for_updates_async(Arc::clone(&self.update_state), ctx.clone());
                            }
                        }

                        if with_tip(
                            ghost_button(ui, "Хранилище"),
                            "Хранилище и очистка диска",
                            "Показать сколько занимают экспорты и временный кэш, безопасно освободить место.",
                        )
                        .clicked()
                        {
                            self.show_storage = !self.show_storage;
                            self.confirm_clear_exports = false;
                            if self.show_storage {
                                self.refresh_storage_stats(ctx);
                            }
                        }
                    });
                });
            });

        // --- BOTTOM STATUS & EXPORT FOOTER ---
        egui::TopBottomPanel::bottom("export_bar")
            .exact_height(38.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(16.0, 6.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_DIVIDER)),
            )
            .show(ctx, |ui| {
                let st = self.render_state.lock().map(|s| s.clone()).unwrap_or_default();
                let was_running = st.running;
                ui.horizontal_centered(|ui| {
                    if st.running || st.progress > 0.0 {
                        ui.add(
                            egui::ProgressBar::new((st.progress / 100.0).clamp(0.0, 1.0))
                                .desired_width(210.0)
                                .show_percentage(),
                        );
                        if st.running {
                            let cancel_btn = egui::Button::new(
                                RichText::new("Отмена").size(11.5).color(Color32::WHITE),
                            )
                            .fill(STATUS_RED)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(RADIUS_CTRL));
                            if ui.add(cancel_btn).clicked() {
                                if let Some(ref c) = self.render_ctrl {
                                    c.cancel();
                                }
                            }
                        }
                        ui.label(RichText::new(&st.message).size(11.5).color(TEXT_SECONDARY));
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "Morozov Studio v{APP_VERSION}  •  100% Офлайн  •  Видео не копируются"
                            ))
                            .size(11.5)
                            .color(TEXT_MUTED),
                        );
                    }
                    if !st.outputs.is_empty() {
                        ui.add_space(6.0);
                        for fname in st.outputs.iter().take(4) {
                            if ghost_button(ui, &format!("Открыть {fname}")).clicked() {
                                let fp = output_dir().join(fname);
                                let mut cmd = Command::new("cmd.exe");
                                no_window(&mut cmd);
                                let _ = cmd.args(["/c", "start", "", &fp.to_string_lossy()]).spawn();
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (dot_col, engine_lbl) = if self.ffmpeg_ok {
                            if self.nvenc_ok {
                                (STATUS_GREEN, "NVENC")
                            } else {
                                (STATUS_AMBER, "CPU")
                            }
                        } else {
                            (STATUS_RED, "Нет FFmpeg")
                        };
                        ui.label(RichText::new(engine_lbl).size(11.0).color(TEXT_SECONDARY));
                        let (dot_r, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                        ui.painter_at(dot_r).circle_filled(dot_r.center(), 3.5, dot_col);

                        if let Some(ref disk) = self.cached_storage {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!("Диск: {}", format_bytes(disk.total_bytes())))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        }

                        if let Some(ts) = self.last_saved_unix {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!("Автосейв: {}", format_relative_age(ts)))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
                });
                let _ = was_running;
            });

        if self.view == AppView::Home {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(BG_STAGE).inner_margin(egui::Margin::same(22.0)))
                .show(ctx, |ui| {
                    self.ui_home_hub(ui, ctx);
                });
        } else {

        // --- LEFT SIDEBAR: ANALYSIS MODE (SmartCuts) OR MEDIA POOL (FullNle) ---
        egui::SidePanel::left("clips_panel")
            .default_width(282.0)
            .width_range(248.0..=370.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::same(12.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_DIVIDER)),
            )
            .show(ctx, |ui| {
                if self.editor_mode == EditorMode::FullNle {
                    self.ui_left_media_pool(ui, ctx);
                } else {
                    if self.project.is_some() {
                        if with_tip(
                            secondary_button(ui, "→ В Полный монтаж (NLE)"),
                            "Перенести всё в многодорожечный монтаж",
                            "Отправляет отмеченные сцены, цвет, музыку и заголовки на дорожки V1/V2/A1/A2/T1.",
                        )
                        .clicked()
                        {
                            self.send_smart_cuts_to_nle(ctx);
                        }
                        ui.add_space(6.0);
                    }
                    section_card(ui, "РЕЖИМ АНАЛИЗА", |ui| {
                    let mut chosen = self.analyze_preset.clone();
                    let changed = grid_selector(
                        ui,
                        2,
                        &mut chosen,
                        &[
                            (AnalyzePreset::Talking, "Разговорное"),
                            (AnalyzePreset::Gameplay, "Геймплей"),
                            (AnalyzePreset::Streamer, "Вебка + Видео"),
                            (AnalyzePreset::Trailer, "AAA Трейлер"),
                        ],
                    );
                    if changed {
                        self.apply_preset_defaults(chosen, ctx);
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Сцены и клипы")
                            .strong()
                            .size(12.5)
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_button(ui, "+ Вручную").clicked() {
                            let dur = self.project.as_ref().map(|m| m.duration).unwrap_or(15.0);
                            let st = self.player.current_time.min((dur - 1.0).max(0.0));
                            let en = (st + 15.0).min(dur);
                            self.clips.push(ClipItem {
                                id: format!("manual_{}", self.clips.len() + 1),
                                title: format!("Клип #{}", self.clips.len() + 1),
                                start: (st * 100.0).round() / 100.0,
                                end: (en * 100.0).round() / 100.0,
                                score: 90.0,
                                reason: "Добавлено вручную".to_string(),
                                selected: true,
                            });
                            self.select_clip(self.clips.len() - 1, ctx);
                            self.trigger_autosave("autosave", false);
                        }
                        if ghost_button(ui, "Все").clicked() {
                            let all_on = !self.clips.is_empty() && self.clips.iter().all(|c| c.selected);
                            for c in &mut self.clips {
                                c.selected = !all_on;
                            }
                        }
                    });
                });
                if self.analyzing {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Потоковый анализ видео...").size(12.0).color(TEXT_SECONDARY));
                    });
                }
                ui.add_space(6.0);

                let mut click_idx = None;
                let mut move_up = None;
                let mut move_dn = None;
                let mut del_idx = None;

                egui::ScrollArea::vertical().id_salt("clips_scroll").show(ui, |ui| {
                    for (idx, clip) in self.clips.iter_mut().enumerate() {
                        let is_act = self.active_clip_idx == Some(idx);
                        let bg = if is_act { BG_ACTIVE_TILE } else { BG_CARD };
                        let brd = if is_act { ACCENT } else { BORDER_SUBTLE };
                        egui::Frame::none()
                            .fill(bg)
                            .stroke(Stroke::new(1.0_f32, brd))
                            .rounding(Rounding::same(RADIUS_CARD))
                            .inner_margin(egui::Margin::symmetric(10.0, 9.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut clip.selected, "");
                                    let ttl_col = if is_act { TEXT_PRIMARY } else { TEXT_SECONDARY };
                                    if ui
                                        .add(egui::Label::new(RichText::new(&clip.title).strong().size(12.5).color(ttl_col)).sense(egui::Sense::click()))
                                        .clicked()
                                    {
                                        click_idx = Some(idx);
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("✕").clicked() {
                                            del_idx = Some(idx);
                                        }
                                        if idx > 0 && ui.small_button("↑").clicked() {
                                            move_up = Some(idx);
                                        }
                                        if ui.small_button("↓").clicked() {
                                            move_dn = Some(idx);
                                        }
                                    });
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{:.1}s — {:.1}s  ({:.1}с)",
                                            clip.start,
                                            clip.end,
                                            clip.end - clip.start
                                        ))
                                        .monospace()
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(format!("★ {:.0}", clip.score))
                                            .size(11.0)
                                            .color(STATUS_AMBER),
                                    );
                                });
                                if !clip.reason.is_empty() {
                                    ui.label(RichText::new(&clip.reason).size(11.0).color(TEXT_MUTED));
                                }
                            });
                        ui.add_space(6.0);
                    }
                });

                if let Some(i) = click_idx {
                    self.select_clip(i, ctx);
                }
                let mut mutated_clips = false;
                if let Some(i) = move_up {
                    self.clips.swap(i, i - 1);
                    if self.active_clip_idx == Some(i) { self.active_clip_idx = Some(i - 1); }
                    mutated_clips = true;
                }
                if let Some(i) = move_dn {
                    if i + 1 < self.clips.len() {
                        self.clips.swap(i, i + 1);
                        if self.active_clip_idx == Some(i) { self.active_clip_idx = Some(i + 1); }
                        mutated_clips = true;
                    }
                }
                if let Some(i) = del_idx {
                    self.clips.remove(i);
                    self.active_clip_idx = if self.clips.is_empty() { None } else { Some(0) };
                    mutated_clips = true;
                }
                if mutated_clips {
                    self.trigger_autosave("autosave", false);
                }
                } // end SmartCuts sidebar
            });

        // --- RIGHT INSPECTOR: SEGMENTED CONTROL WITH TOOLTIPS + PRO CARDS ---
        egui::SidePanel::right("inspector_panel")
            .default_width(384.0)
            .width_range(340.0..=480.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::same(14.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_DIVIDER)),
            )
            .show(ctx, |ui| {
                segmented_control_tips(
                    ui,
                    &mut self.tab,
                    &[
                        (InspectorTab::Frame, "Кадр", "Формат, масштаб, позиция, прозрачность, поворот, наложение и частота кадров."),
                        (InspectorTab::ColorFx, "Цвет", "Цветокоррекция Lumetri, 3D LUT, фильтры CapCut, резкость, виньетка и Анти-мыло."),
                        (InspectorTab::Text, "Текст", "Добавление и стиль текстовых титров, шрифты, анимации появления и обводка."),
                        (InspectorTab::Audio, "Звук", "Громкость клипа, лимитер, эквалайзер, компрессор, шумодав и фоновая музыка."),
                        (InspectorTab::HookAi, "Хук", "Офлайн-аудит первых 5 секунд ролика с оценкой удержания (0–100)."),
                        (InspectorTab::ProAi, "Pro AI", "Edit DNA, Хук-Матрица A/B, 1-проходной пакет публикации и стиль-паки .mrzpack."),
                    ],
                );
                ui.add_space(8.0);

                egui::ScrollArea::vertical().id_salt("inspector_scroll").show(ui, |ui| match self.tab {
                    InspectorTab::Frame => self.ui_tab_frame(ui, ctx),
                    InspectorTab::ColorFx => self.ui_tab_color(ui),
                    InspectorTab::Text => self.ui_tab_text(ui),
                    InspectorTab::Audio => self.ui_tab_audio(ui, ctx),
                    InspectorTab::HookAi => self.ui_tab_hook(ui, ctx),
                    InspectorTab::ProAi => self.ui_tab_pro_ai(ui, ctx),
                });
            });

        // --- CENTER STAGE (#0A0A0C): MONITOR + PRO TRANSPORT + NLE TIMELINE ---
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_STAGE).inner_margin(egui::Margin::same(12.0)))
            .show(ctx, |ui| {
                if let Some(banner_msg) = self.crash_recovered_banner.clone() {
                    let mut dismiss = false;
                    egui::Frame::none()
                        .fill(Color32::from_rgb(38, 30, 16))
                        .stroke(Stroke::new(1.0_f32, STATUS_AMBER))
                        .rounding(Rounding::same(RADIUS_CTRL))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(banner_msg).size(12.0).color(Color32::from_rgb(255, 224, 150)));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ghost_button(ui, "✕").clicked() {
                                        dismiss = true;
                                    }
                                    if ghost_button(ui, "Бэкапы").clicked() {
                                        self.backup_list = recovery::list_backups();
                                        self.show_backups = true;
                                    }
                                });
                            });
                        });
                    ui.add_space(6.0);
                    if dismiss {
                        self.crash_recovered_banner = None;
                    }
                }

                if self.editor_mode == EditorMode::FullNle {
                    // --- FULL NLE MONITOR SUB-HEADER ---
                    ui.horizontal(|ui| {
                        let sel_lbl = match self.nle_selection {
                            NleSelection::Video(i) => self
                                .nle
                                .video_clips
                                .get(i)
                                .map(|c| format!("{} ({:.1}с)", c.name, c.timeline_duration()))
                                .unwrap_or_else(|| "Монтаж (NLE)".to_string()),
                            NleSelection::Audio(i) => self
                                .nle
                                .audio_clips
                                .get(i)
                                .map(|c| format!("♪ {} ({:.1}с)", c.name, c.timeline_duration()))
                                .unwrap_or_else(|| "Монтаж (NLE)".to_string()),
                            NleSelection::Text(i) => self
                                .nle
                                .text_clips
                                .get(i)
                                .map(|c| format!("T «{}»", c.text.lines().next().unwrap_or("Титр")))
                                .unwrap_or_else(|| "Монтаж (NLE)".to_string()),
                            NleSelection::None => "Полный монтаж (NLE)".to_string(),
                        };
                        ui.label(RichText::new(sel_lbl).strong().size(13.0).color(TEXT_PRIMARY));
                        ui.label(
                            RichText::new(format!(
                                "• {} • {:.1}с",
                                self.crop.aspect_ratio.label(),
                                self.nle.total_duration()
                            ))
                            .size(11.5)
                            .color(TEXT_MUTED),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if with_tip(
                                ghost_toggle(ui, self.bypass, "До / После (B)"),
                                "Сравнение до и после (B)",
                                "Временно отключает цветокоррекцию и эффекты на мониторе.",
                            )
                            .clicked()
                            {
                                self.bypass = !self.bypass;
                            }
                            if with_tip(
                                ghost_toggle(ui, self.show_safe_zone, "Сетка 9:16"),
                                "Безопасная зона",
                                "Показывает область, не перекрываемую интерфейсом TikTok / Reels / Shorts.",
                            )
                            .clicked()
                            {
                                self.show_safe_zone = !self.show_safe_zone;
                            }
                            if with_tip(
                                ghost_toggle(ui, self.compression_sim, "Сжатие"),
                                "Превью сжатия соцсетей",
                                "Симулирует артефакты TikTok / Reels и помогает оценить анти-мыло.",
                            )
                            .clicked()
                            {
                                self.compression_sim = !self.compression_sim;
                            }
                            if with_tip(
                                ghost_toggle(
                                    ui,
                                    self.feed_preview_mode != FeedPreviewMode::Off,
                                    self.feed_preview_mode.label(),
                                ),
                                "Симулятор ленты",
                                "Накладывает макет кнопок и подписи TikTok / Shorts / Reels поверх кадра.",
                            )
                            .clicked()
                            {
                                self.feed_preview_mode = self.feed_preview_mode.next();
                            }
                        });
                    });
                    ui.add_space(6.0);

                    // --- FULL NLE MONITOR CANVAS ---
                    let mon_h = (ui.available_height() - 238.0).max(220.0);
                    let mut import_clicked = false;
                    let hist = &mut self.nle_history;
                    let mut on_before = |seq: &NleSequence| hist.record(seq);
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), mon_h),
                        egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            import_clicked = self.nle_preview.draw_nle_monitor(
                                ui,
                                &mut self.nle,
                                &mut self.nle_selection,
                                &self.crop.aspect_ratio,
                                self.bypass,
                                self.show_safe_zone,
                                self.feed_preview_mode,
                                self.compression_sim,
                                self.effects.anti_compression,
                                &mut on_before,
                            );
                        },
                    );
                    if import_clicked {
                        self.import_nle_files_dialog(ctx);
                    }

                    // --- FULL NLE TRANSPORT BAR ---
                    ui.add_space(6.0);
                    let total_dur = self.nle.total_duration();
                    let has_media = !self.nle.video_clips.is_empty() || !self.nle.audio_clips.is_empty();
                    egui::Frame::none()
                        .fill(BG_PANEL)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(RADIUS_CARD))
                        .inner_margin(egui::Margin::symmetric(12.0, 5.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if with_tip(
                                    ghost_toggle(ui, self.loop_clip, "Цикл"),
                                    "Зацикливание",
                                    "Повторяет таймлайн сначала по достижении конца ролика.",
                                )
                                .clicked()
                                {
                                    self.loop_clip = !self.loop_clip;
                                }
                                if with_tip(
                                    ghost_toggle(ui, self.nle_timeline.snap_enabled, "Магнит"),
                                    "Примагничивание",
                                    "Склеивает клипы к краям других клипов и к ползунку времени.",
                                )
                                .clicked()
                                {
                                    self.nle_timeline.snap_enabled = !self.nle_timeline.snap_enabled;
                                }

                                ui.separator();

                                if with_tip(
                                    ui.add_enabled(
                                        has_media,
                                        egui::Button::new(RichText::new("⏮").size(13.0).color(TEXT_SECONDARY))
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(RADIUS_CTRL)),
                                    ),
                                    "Шаг назад (-1 кадр)",
                                    "Сдвигает ползунок на 1 кадр назад (стрелка ←).",
                                )
                                .clicked()
                                {
                                    self.nle_preview.stop();
                                    let t = (self.nle_preview.current_time - 1.0 / self.crop.fps.max(24) as f64).max(0.0);
                                    self.nle_preview.request_at(&self.nle, t, false, ctx);
                                }

                                let play_fill = if self.nle_preview.is_playing { ACCENT } else { BG_ACTIVE_TILE };
                                let play_lbl = if self.nle_preview.is_playing { "⏸" } else { "▶" };
                                if with_tip(
                                    ui.add_enabled(
                                        has_media,
                                        egui::Button::new(
                                            RichText::new(play_lbl)
                                                .size(13.5)
                                                .color(if has_media { TEXT_PRIMARY } else { TEXT_MUTED }),
                                        )
                                        .fill(play_fill)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(RADIUS_CTRL))
                                        .min_size(Vec2::new(36.0, 26.0)),
                                    ),
                                    "Воспроизведение / Пауза (Space)",
                                    "Запускает или ставит на паузу предпросмотр всех дорожек.",
                                )
                                .clicked()
                                {
                                    self.nle_preview.toggle_play(&self.nle, self.loop_clip, ctx);
                                }

                                if with_tip(
                                    ui.add_enabled(
                                        has_media,
                                        egui::Button::new(RichText::new("⏭").size(13.0).color(TEXT_SECONDARY))
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(RADIUS_CTRL)),
                                    ),
                                    "Шаг вперёд (+1 кадр)",
                                    "Сдвигает ползунок на 1 кадр вперёд (стрелка →).",
                                )
                                .clicked()
                                {
                                    self.nle_preview.stop();
                                    let t = (self.nle_preview.current_time + 1.0 / self.crop.fps.max(24) as f64).min(total_dur);
                                    self.nle_preview.request_at(&self.nle, t, false, ctx);
                                }

                                if with_tip(
                                    ui.add_enabled(
                                        self.nle_selection != NleSelection::None,
                                        egui::Button::new(RichText::new("✂ Разрез (C)").size(11.5).color(TEXT_SECONDARY))
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(RADIUS_CTRL)),
                                    ),
                                    "Разрезать клип (C)",
                                    "Делит выбранный видео/аудио/текстовый клип ровно по положению ползунка.",
                                )
                                .clicked()
                                {
                                    self.nle_split_selected(ctx);
                                }

                                if with_tip(
                                    ui.add_enabled(
                                        self.nle_history.can_undo(),
                                        egui::Button::new(RichText::new("↶").size(13.0).color(TEXT_SECONDARY))
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(RADIUS_CTRL)),
                                    ),
                                    "Отменить (Ctrl+Z)",
                                    "Откатывает последнее действие на таймлайне или в инспекторе.",
                                )
                                .clicked()
                                {
                                    self.nle_undo(ctx);
                                }

                                if with_tip(
                                    ui.add_enabled(
                                        self.nle_history.can_redo(),
                                        egui::Button::new(RichText::new("↷").size(13.0).color(TEXT_SECONDARY))
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(RADIUS_CTRL)),
                                    ),
                                    "Повторить (Ctrl+Y)",
                                    "Возвращает отменённое действие.",
                                )
                                .clicked()
                                {
                                    self.nle_redo(ctx);
                                }

                                if with_tip(
                                    ui.add_enabled(
                                        self.nle_selection != NleSelection::None,
                                        egui::Button::new(RichText::new("🗑").size(12.5).color(STATUS_RED))
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(RADIUS_CTRL)),
                                    ),
                                    "Удалить клип (Delete)",
                                    "Удаляет выбранный клип. Shift+Delete — удалить со сдвигом (Ripple).",
                                )
                                .clicked()
                                {
                                    self.nle_delete_selected(false);
                                }

                                ui.separator();
                                ui.label(
                                    RichText::new(format_timecode(self.nle_preview.current_time))
                                        .monospace()
                                        .strong()
                                        .size(14.5)
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(format!("/ {}", format_timecode(total_dur)))
                                        .monospace()
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );

                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    with_tip(
                                        ui.add(
                                            egui::Slider::new(&mut self.nle_timeline.zoom, 1.0..=20.0)
                                                .show_value(false),
                                        ),
                                        "Масштаб таймлайна",
                                        "Также можно менять колёсиком мыши с зажатым Ctrl.",
                                    );
                                    ui.label(
                                        RichText::new(format!("{:.1}×", self.nle_timeline.zoom))
                                            .monospace()
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                });
                            });
                        });

                    ui.add_space(6.0);

                    // --- FULL NLE MULTI-TRACK TIMELINE ---
                    let hist_tl = &mut self.nle_history;
                    let mut on_before_tl = |seq: &NleSequence| hist_tl.record(seq);
                    let tl_act = self.nle_timeline.show(
                        ui,
                        &mut self.nle,
                        &mut self.nle_preview.current_time,
                        &mut self.nle_selection,
                        &mut on_before_tl,
                    );
                    if tl_act.seeked {
                        if self.nle_preview.is_playing {
                            self.nle_preview.stop();
                        }
                        self.nle_preview.request_at(
                            &self.nle,
                            self.nle_preview.current_time,
                            tl_act.fast_scrub,
                            ctx,
                        );
                    } else if tl_act.mutated && !self.nle_preview.is_playing {
                        self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
                    }
                } else {
                // Monitor Sub-Header
                ui.horizontal(|ui| {
                    let title = self
                        .active_clip_idx
                        .and_then(|i| self.clips.get(i))
                        .map(|c| format!("{}  ({:.1}с)", c.title, c.end - c.start))
                        .unwrap_or_else(|| "Монитор".to_string());
                    ui.label(RichText::new(title).strong().size(13.0).color(TEXT_PRIMARY));
                    ui.label(
                        RichText::new(format!(
                            "• {} • {}",
                            self.crop.aspect_ratio.label(),
                            self.crop.mode.label()
                        ))
                        .size(11.5)
                        .color(TEXT_MUTED),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if with_tip(
                            ghost_toggle(ui, self.bypass, "До / После (B)"),
                            "Сравнение до и после (B)",
                            "Временно отключает цветокоррекцию и эффекты, чтобы сравнить с оригиналом.",
                        )
                        .clicked()
                        {
                            self.bypass = !self.bypass;
                        }
                        if with_tip(
                            ghost_toggle(ui, self.show_safe_zone, "Сетка 9:16"),
                            "Безопасная зона 9:16",
                            "Показывает границы, где текст не перекроется интерфейсом TikTok / Shorts.",
                        )
                        .clicked()
                        {
                            self.show_safe_zone = !self.show_safe_zone;
                        }
                        if with_tip(
                            ghost_toggle(ui, self.compression_sim, "Сжатие"),
                            "Превью сжатия TikTok",
                            "Симулирует пережатие соцсети и помогает подобрать анти-мыло.",
                        )
                        .clicked()
                        {
                            self.compression_sim = !self.compression_sim;
                        }
                        if with_tip(
                            ghost_toggle(ui, self.feed_preview_mode != FeedPreviewMode::Off, self.feed_preview_mode.label()),
                            "Симулятор интерфейса",
                            "Накладывает кнопки лайков, описание и нижнюю панель TikTok / Shorts / Reels.",
                        )
                        .clicked()
                        {
                            self.feed_preview_mode = self.feed_preview_mode.next();
                        }
                        let mute_active = self.mute_test_until.is_some();
                        if with_tip(
                            ghost_toggle(ui, mute_active, "🔇 1.5с"),
                            "Mute-Scroll тест",
                            "Проигрывает первые 1.8 сек без звука, чтобы проверить визуальный хук.",
                        )
                        .clicked()
                        {
                            if mute_active {
                                self.mute_test_until = None;
                                self.player.stop();
                            } else if let Some(ref meta) = self.project.clone() {
                                let (cs, ce) = self
                                    .active_clip_idx
                                    .and_then(|ix| self.clips.get(ix))
                                    .map(|c| (c.start, c.end))
                                    .unwrap_or((0.0, meta.duration));
                                self.mute_test_until = Some(Instant::now() + Duration::from_millis(1800));
                                self.player.toggle_play(meta, cs, ce, false, cs, self.effects.speed, 0.0, ctx);
                            }
                        }
                    });
                });
                ui.add_space(6.0);

                // Monitor Canvas / Drop-Zone
                let tl_reserve = if self.active_clip_idx.is_some() { 216.0_f32 } else { 186.0_f32 };
                let mon_h = (ui.available_height() - tl_reserve).max(220.0);
                let mute_rem = self
                    .mute_test_until
                    .map(|u| u.saturating_duration_since(Instant::now()).as_secs_f32());
                let mut mon_open_clicked = false;
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), mon_h),
                    egui::Layout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        mon_open_clicked = self.player.draw_monitor(
                            ui,
                            &mut self.crop,
                            &mut self.effects,
                            self.bypass,
                            self.show_safe_zone,
                            self.feed_preview_mode,
                            mute_rem,
                            self.compression_sim,
                        );
                    },
                );
                if mon_open_clicked {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Видео", &["mp4", "mov", "mkv", "webm", "avi"])
                        .pick_file()
                    {
                        self.open_video_path(path, ctx);
                    }
                }

                // Always-Visible Pro Transport Bar
                ui.add_space(6.0);
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(RADIUS_CARD))
                    .inner_margin(egui::Margin::symmetric(12.0, 5.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let has_proj = self.project.is_some();
                            let meta_opt = self.project.clone();

                            // Left: Loop & Beat Snap
                            if with_tip(
                                ghost_toggle(ui, self.loop_clip, "Цикл"),
                                "Зацикливание клипа",
                                "Автоматически повторяет текущий момент с начала до конца.",
                            )
                            .clicked()
                            {
                                self.loop_clip = !self.loop_clip;
                            }
                            if with_tip(
                                ghost_toggle(ui, self.timeline.snap_to_beat, "Beat"),
                                "Привязка к битам",
                                "Примагничивает границы клипа и ползунок к битам фоновой музыки.",
                            )
                            .clicked()
                            {
                                self.timeline.snap_to_beat = !self.timeline.snap_to_beat;
                            }

                            ui.separator();

                            // Center: Step Back, Play/Pause, Step Forward, Razor, Large Timecode
                            if with_tip(
                                ui.add_enabled(
                                    has_proj,
                                    egui::Button::new(RichText::new("⏮").size(13.0).color(TEXT_SECONDARY))
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(RADIUS_CTRL)),
                                ),
                                "Шаг назад (-1 кадр)",
                                "Сдвигает кадр ровно на 1 назад (стрелка ←).",
                            )
                            .clicked()
                            {
                                if let Some(ref meta) = meta_opt {
                                    self.player.stop();
                                    self.player.seek_single_frame(meta, self.player.current_time - 1.0 / meta.fps.max(24.0), ctx);
                                }
                            }

                            let play_fill = if self.player.is_playing { ACCENT } else { BG_ACTIVE_TILE };
                            let play_lbl = if self.player.is_playing { "⏸" } else { "▶" };
                            let play_btn = egui::Button::new(
                                RichText::new(play_lbl)
                                    .size(13.5)
                                    .color(if has_proj { TEXT_PRIMARY } else { TEXT_MUTED }),
                            )
                            .fill(play_fill)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(RADIUS_CTRL))
                            .min_size(Vec2::new(36.0, 26.0));
                            if with_tip(
                                ui.add_enabled(has_proj, play_btn),
                                "Пуск / Пауза (Space)",
                                "Запускает или останавливает предпросмотр текущего клипа.",
                            )
                            .clicked()
                            {
                                if let Some(ref meta) = meta_opt {
                                    let (cs, ce) = self
                                        .active_clip_idx
                                        .and_then(|ix| self.clips.get(ix))
                                        .map(|c| (c.start, c.end))
                                        .unwrap_or((0.0, meta.duration));
                                    let st = if self.player.current_time >= ce || self.player.current_time < cs {
                                        cs
                                    } else {
                                        self.player.current_time
                                    };
                                    self.player.toggle_play(
                                        meta,
                                        st,
                                        ce,
                                        self.loop_clip,
                                        cs,
                                        self.effects.speed,
                                        self.audio.voice_volume,
                                        ctx,
                                    );
                                }
                            }

                            if with_tip(
                                ui.add_enabled(
                                    has_proj,
                                    egui::Button::new(RichText::new("⏭").size(13.0).color(TEXT_SECONDARY))
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(RADIUS_CTRL)),
                                ),
                                "Шаг вперёд (+1 кадр)",
                                "Сдвигает кадр ровно на 1 вперёд (стрелка →).",
                            )
                            .clicked()
                            {
                                if let Some(ref meta) = meta_opt {
                                    self.player.stop();
                                    self.player.seek_single_frame(meta, self.player.current_time + 1.0 / meta.fps.max(24.0), ctx);
                                }
                            }

                            if with_tip(
                                ui.add_enabled(
                                    has_proj,
                                    egui::Button::new(RichText::new("✂ Разрез (C)").size(11.5).color(TEXT_SECONDARY))
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .rounding(Rounding::same(RADIUS_CTRL)),
                                ),
                                "Бритва / Разрез (C)",
                                "Разрезает активный клип на две части в точке ползунка.",
                            )
                            .clicked()
                            {
                                self.razor_split(ctx);
                            }

                            ui.separator();
                            let total = meta_opt.as_ref().map(|m| m.duration).unwrap_or(0.0);
                            ui.label(
                                RichText::new(format_timecode(self.player.current_time))
                                    .monospace()
                                    .strong()
                                    .size(14.5)
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(format!("/ {}", format_timecode(total)))
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );

                            // Right: Zoom Slider & Live VU Meter
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                with_tip(
                                    ui.add(
                                        egui::Slider::new(&mut self.timeline.zoom, 1.0..=16.0)
                                            .show_value(false),
                                    ),
                                    "Масштаб таймлайна",
                                    "Приближает или отдаляет шкалу времени (также Ctrl + колёсико).",
                                );
                                ui.label(
                                    RichText::new(format!("{:.1}×", self.timeline.zoom))
                                        .monospace()
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                );

                                let db = self.player.peak_db;
                                let frac = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
                                let lbl = if db <= -58.0 {
                                    "-∞ dB".to_string()
                                } else {
                                    format!("{db:.0} dB")
                                };
                                ui.label(RichText::new(lbl).monospace().size(10.5).color(TEXT_MUTED));
                                let (vr, _) = ui.allocate_exact_size(Vec2::new(58.0, 6.0), egui::Sense::hover());
                                let vp = ui.painter_at(vr);
                                vp.rect_filled(vr, 3.0, BG_INPUT);
                                let col = if frac > 0.85 {
                                    STATUS_RED
                                } else if frac > 0.65 {
                                    STATUS_AMBER
                                } else {
                                    STATUS_GREEN
                                };
                                vp.rect_filled(
                                    egui::Rect::from_min_size(vr.min, Vec2::new(vr.width() * frac, vr.height())),
                                    3.0,
                                    col,
                                );
                            });
                        });
                    });

                ui.add_space(6.0);

                // GPU Multi-Track Timeline (Always displays ruler + V1/A1/T1 tracks)
                let dur = self.project.as_ref().map(|m| m.duration).unwrap_or(0.0);
                let (seeked, is_fast_scrub, _) = self.timeline.show(
                    ui,
                    dur,
                    &mut self.player.current_time,
                    &mut self.clips,
                    self.active_clip_idx,
                    &self.waveform_peaks,
                    &self.music_beats,
                    &self.audio.sfx_markers,
                    &self.crop.streamer.camera_cues,
                );
                if seeked {
                    if let Some(ref meta) = self.project {
                        if self.player.is_playing {
                            self.player.stop();
                        }
                        self.player.seek_frame(meta, self.player.current_time, is_fast_scrub, ctx);
                    }
                }

                // Direct numeric Trim In/Out row
                if let Some(aidx) = self.active_clip_idx {
                    if let Some(ac) = self.clips.get_mut(aidx) {
                        let max_d = self.project.as_ref().map(|m| m.duration).unwrap_or(60.0).max(1.0);
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Начало (In):").size(11.5).color(TEXT_MUTED));
                            ui.add(egui::DragValue::new(&mut ac.start).speed(0.1).range(0.0..=(ac.end - 0.5).max(0.0)));
                            if ghost_button(ui, "Сюда").clicked() {
                                ac.start = self.player.current_time.clamp(0.0, (ac.end - 0.5).max(0.0));
                            }
                            ui.add_space(12.0);
                            ui.label(RichText::new("Конец (Out):").size(11.5).color(TEXT_MUTED));
                            ui.add(egui::DragValue::new(&mut ac.end).speed(0.1).range((ac.start + 0.5)..=max_d));
                            if ghost_button(ui, "Сюда ").clicked() {
                                ac.end = self.player.current_time.clamp(ac.start + 0.5, max_d);
                            }
                        });
                    }
                }
                }
            });
        } // end Editor view

        // --- MODALS & TOASTS ---
        if self.show_presets {
            let mut open = self.show_presets;
            egui::Window::new("Пресеты и Стиль-паки (.mrzpack)")
                .collapsible(false)
                .default_width(450.0)
                .open(&mut open)
                .show(ctx, |ui| {
                    section_card(ui, "ЛОКАЛЬНЫЕ ПРЕСЕТЫ", |ui| {
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut self.new_preset_name);
                            if secondary_button(ui, "Сохранить").clicked() && !self.new_preset_name.trim().is_empty() {
                                self.user_presets.insert(0, UserPreset {
                                    name: self.new_preset_name.trim().to_string(),
                                    crop: self.crop.clone(),
                                    effects: self.effects.clone(),
                                    audio: self.audio.clone(),
                                    trailer: self.trailer.clone(),
                                });
                                save_user_presets(&self.user_presets);
                                self.new_preset_name.clear();
                            }
                        });
                        ui.add_space(4.0);
                        let mut apply_p = None;
                        let mut del_p = None;
                        for (i, up) in self.user_presets.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(&up.name);
                                if ui.small_button("Применить").clicked() { apply_p = Some(i); }
                                if ui.small_button("✕").clicked() { del_p = Some(i); }
                            });
                        }
                        if let Some(i) = apply_p {
                            let p = self.user_presets[i].clone();
                            self.crop = p.crop;
                            self.effects = p.effects;
                            self.audio = p.audio;
                            self.trailer = p.trailer;
                            self.sync_active_slot_from_ui();
                            self.show_toast(format!("Применён пресет «{}»", p.name), false);
                        }
                        if let Some(i) = del_p {
                            self.user_presets.remove(i);
                            save_user_presets(&self.user_presets);
                        }
                    });

                    section_card(ui, "ПРОДАВАЕМЫЕ СТИЛЬ-ПАКИ .MRZPACK (AEAD)", |ui| {
                        ui.label(RichText::new("Упакуйте цвет + звук + шрифты + титры в 1 зашифрованный файл.").size(11.5).color(TEXT_MUTED));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Название:");
                            ui.text_edit_singleline(&mut self.pack_name);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Автор:");
                            ui.text_edit_singleline(&mut self.pack_author);
                        });
                        ui.horizontal(|ui| {
                            if accent_cta_button(ui, "Экспорт .mrzpack", true).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_file_name(&format!("{}.mrzpack", self.pack_name.trim().replace(' ', "_")))
                                    .add_filter("Morozov Style Pack", &["mrzpack"])
                                    .save_file()
                                {
                                    let meta = StylePackMetadata {
                                        name: self.pack_name.trim().to_string(),
                                        author: self.pack_author.trim().to_string(),
                                        description: self.pack_desc.trim().to_string(),
                                        created_unix: unix_now(),
                                        app_version: APP_VERSION.to_string(),
                                    };
                                    let payload = StylePackPayload {
                                        crop: self.crop.clone(),
                                        effects: self.effects.clone(),
                                        audio: self.audio.clone(),
                                        silence: self.silence.clone(),
                                        trailer: self.trailer.clone(),
                                        subtitles: self.subtitles.clone(),
                                    };
                                    match export_style_pack(&path, meta, &payload) {
                                        Ok(()) => self.show_toast("Стиль-пак .mrzpack сохранён", false),
                                        Err(e) => self.show_toast(e, true),
                                    }
                                }
                            }
                            if secondary_button(ui, "Импорт .mrzpack").clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Morozov Style Pack", &["mrzpack"])
                                    .pick_file()
                                {
                                    match import_style_pack(&path) {
                                        Ok((meta, payload)) => {
                                            self.apply_style_pack_payload(payload);
                                            self.show_toast(format!("Загружен пак «{}» (автор: {})", meta.name, meta.author), false);
                                        }
                                        Err(e) => self.show_toast(e, true),
                                    }
                                }
                            }
                        });
                    });
                });
            self.show_presets = open;
        }

        if self.show_hunter {
            let mut open = self.show_hunter;
            let mut cfg_dirty = false;
            let mut open_replay: Option<PathBuf> = None;
            egui::Window::new("Охотник за клипами (OBS / ShadowPlay)")
                .collapsible(false)
                .default_width(500.0)
                .open(&mut open)
                .show(ctx, |ui| {
                    section_card(ui, "СЛЕЖЕНИЕ ЗА ОТКАТАМИ (0% CPU)", |ui| {
                        if ui.checkbox(&mut self.watcher_cfg.enabled, "Включить автоматический перехват новых откатов").changed() {
                            cfg_dirty = true;
                        }
                        if ui.checkbox(&mut self.watcher_cfg.auto_open, "Мгновенно открывать новый откат в редакторе").changed() {
                            cfg_dirty = true;
                        }
                        if ui.checkbox(&mut self.watcher_cfg.auto_export, "Авто-экспорт после анализа (если активирован PRO)").changed() {
                            cfg_dirty = true;
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new("Папка мониторинга:").size(11.5).color(TEXT_MUTED));
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(self.watcher_cfg.watch_dir.to_string_lossy().as_ref())
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_PRIMARY),
                            );
                            if secondary_button(ui, "Выбрать папку...").clicked() {
                                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                    self.watcher_cfg.watch_dir = d;
                                    cfg_dirty = true;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for (lbl, p) in detect_default_replay_dirs() {
                                if ghost_button(ui, &lbl).clicked() {
                                    self.watcher_cfg.watch_dir = p;
                                    cfg_dirty = true;
                                }
                            }
                        });
                    });

                    section_card(ui, "ПОЙМАННЫЕ ОТКАТЫ", |ui| {
                        if self.captured_replays.is_empty() {
                            ui.label(RichText::new("Пока нет новых откатов. Нажмите хоткей записи в OBS или ShadowPlay.").size(12.0).color(TEXT_MUTED));
                        } else {
                            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                for rep in &self.captured_replays {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&rep.filename).strong().size(12.0));
                                        ui.label(RichText::new(format_bytes(rep.size_bytes)).monospace().size(11.0).color(TEXT_MUTED));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if secondary_button(ui, "Открыть").clicked() {
                                                open_replay = Some(rep.path.clone());
                                            }
                                        });
                                    });
                                }
                            });
                            ui.add_space(4.0);
                            if ghost_button(ui, "Очистить список").clicked() {
                                self.captured_replays.clear();
                            }
                        }
                    });
                });
            self.show_hunter = open;
            if cfg_dirty {
                self.replay_watcher.set_config(self.watcher_cfg.clone(), ctx);
            }
            if let Some(rp) = open_replay {
                self.open_video_path(rp, ctx);
                self.show_hunter = false;
            }
        }

        if self.show_hotkeys {
            egui::Window::new("Горячие клавиши")
                .collapsible(false)
                .resizable(false)
                .open(&mut self.show_hotkeys)
                .show(ctx, |ui| {
                    egui::Grid::new("hk_grid").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                        for (k, d) in [
                            ("Ctrl + O", "Открыть видеофайл с диска"),
                            ("Ctrl + S", "Сохранить бэкап проекта вручную"),
                            ("Space", "Пауза / Воспроизведение"),
                            ("← / →", "Покадрово (±1 кадр)"),
                            ("Shift + ← / →", "Перемотка ±1 сек"),
                            ("J / K / L", "Premiere перемотка (-2с / стоп / +2с)"),
                            ("C", "Разрезать клип по ползунку"),
                            ("B", "До / После (Bypass эффектов)"),
                            ("Ctrl + Колесо", "Зум таймлайна"),
                        ] {
                            ui.label(RichText::new(k).monospace().strong());
                            ui.label(d);
                            ui.end_row();
                        }
                    });
                });
        }

        if self.show_backups {
            let mut open = self.show_backups;
            let mut save_now = false;
            let mut restore_path: Option<PathBuf> = None;
            egui::Window::new("Автосейвы и Бэкапы проекта")
                .collapsible(false)
                .default_width(470.0)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.autosave_enabled, "Автосейв каждые 15 сек");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Папка бэкапов").clicked() {
                                let rd = recovery_dir();
                                let mut cmd = Command::new("explorer.exe");
                                no_window(&mut cmd);
                                let _ = cmd.arg(rd).spawn();
                            }
                            if ui.add_enabled(self.project.is_some(), egui::Button::new("Сохранить бэкап (Ctrl+S)")).clicked() {
                                save_now = true;
                            }
                        });
                    });
                    ui.separator();
                    if self.backup_list.is_empty() {
                        ui.label(RichText::new("Пока нет сохранённых бэкапов. Откройте видео, и автосейв создастся автоматически.").color(Color32::from_rgb(142, 142, 147)));
                    } else {
                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            for b in &self.backup_list {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(reason_badge(&b.reason)).monospace().size(11.0).color(Color32::from_rgb(255, 214, 10)));
                                    ui.label(RichText::new(&b.video_name).strong());
                                    ui.label(RichText::new(format!("{} сцен • {}", b.clips_count, format_relative_age(b.saved_at_unix))).size(11.0).color(Color32::from_rgb(142, 142, 147)));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Восстановить").clicked() {
                                            restore_path = Some(b.path.clone());
                                        }
                                    });
                                });
                            }
                        });
                    }
                });
            self.show_backups = open;
            if save_now {
                self.save_manual_backup();
            }
            if let Some(rp) = restore_path {
                match load_snapshot(&rp) {
                    Ok(snap) => {
                        let nm = snap.project.filename.clone();
                        match self.restore_snapshot(snap, ctx) {
                            Ok(()) => {
                                self.show_backups = false;
                                self.crash_recovered_banner = None;
                                self.show_toast(format!("Восстановлен бэкап «{nm}»"), false);
                            }
                            Err(e) => self.show_toast(format!("Не удалось восстановить: {e}"), true),
                        }
                    }
                    Err(e) => self.show_toast(e, true),
                }
            }
        }

        if self.show_storage {
            let mut open = self.show_storage;
            egui::Window::new("Хранилище и очистка диска")
                .collapsible(false)
                .default_width(440.0)
                .open(&mut open)
                .show(ctx, |ui| {
                    let st = self.cached_storage.clone().unwrap_or_default();
                    section_card(ui, "ЗАНЯТО ПРОГРАММОЙ", |ui| {
                        egui::Grid::new("storage_grid").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
                            ui.label(RichText::new("Готовые видео (output/)").color(TEXT_SECONDARY));
                            ui.label(
                                RichText::new(format!("{}  ({} файлов)", format_bytes(st.output_bytes), st.output_files))
                                    .monospace()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.end_row();
                            ui.label(RichText::new("Временный кэш (work/ + uploads/)").color(TEXT_SECONDARY));
                            ui.label(
                                RichText::new(format!("{}  ({} файлов)", format_bytes(st.cache_bytes), st.cache_files))
                                    .monospace()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.end_row();
                            ui.label(RichText::new("Проекты и бэкапы (защищены)").color(TEXT_SECONDARY));
                            ui.label(
                                RichText::new(format!("{}  ({} проектов)", format_bytes(st.projects_bytes), st.projects_count))
                                    .monospace()
                                    .color(STATUS_GREEN),
                            );
                            ui.end_row();
                        });
                    });

                    ui.horizontal(|ui| {
                        if ui.button("Очистить кэш").clicked() {
                            let (cnt, freed) = clear_cache();
                            self.refresh_storage_stats(ctx);
                            self.show_toast(
                                format!("Кэш очищен: удалено {cnt} файлов ({})", format_bytes(freed)),
                                false,
                            );
                        }
                        if ui.button("Экспорты старше 7 дн").clicked() {
                            let (cnt, freed) = clear_exports(Some(7));
                            self.refresh_storage_stats(ctx);
                            self.show_toast(
                                format!("Удалено {cnt} старых видео ({})", format_bytes(freed)),
                                false,
                            );
                        }
                        if !self.confirm_clear_exports {
                            let btn = egui::Button::new(RichText::new("Очистить все экспорты").color(STATUS_RED))
                                .fill(BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, STATUS_RED));
                            if ui.add_enabled(st.output_files > 0, btn).clicked() {
                                self.confirm_clear_exports = true;
                            }
                        } else {
                            let btn = egui::Button::new(RichText::new("Подтвердить удаление?").color(Color32::WHITE))
                                .fill(STATUS_RED)
                                .stroke(Stroke::NONE);
                            if ui.add(btn).clicked() {
                                let (cnt, freed) = clear_exports(None);
                                self.confirm_clear_exports = false;
                                self.refresh_storage_stats(ctx);
                                self.show_toast(
                                    format!("Удалено {cnt} экспортов ({})", format_bytes(freed)),
                                    false,
                                );
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ghost_button(ui, "Открыть output").clicked() {
                            let od = output_dir();
                            let mut cmd = Command::new("explorer.exe");
                            no_window(&mut cmd);
                            let _ = cmd.arg(od).spawn();
                        }
                        if ghost_button(ui, "Обновить подсчёт").clicked() {
                            self.refresh_storage_stats(ctx);
                        }
                    });
                });
            self.show_storage = open;
        }

        if self.show_updater {
            let mut open = self.show_updater;
            let upd = self.update_state.lock().map(|u| u.clone()).unwrap_or_default();
            egui::Window::new("Обновление Morozov Studio")
                .collapsible(false)
                .default_width(430.0)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!("Установлена версия: v{APP_VERSION}"))
                            .strong()
                            .size(13.5)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(&upd.status_msg).size(12.0).color(if upd.error.is_some() { STATUS_RED } else { TEXT_SECONDARY }));
                    if upd.downloading {
                        ui.add_space(6.0);
                        ui.spinner();
                        ui.label(
                            RichText::new(format!("Скачано: {}", format_bytes(upd.downloaded_bytes)))
                                .monospace()
                                .size(11.5),
                        );
                    }
                    if let Some(ref info) = upd.info {
                        ui.add_space(8.0);
                        if !info.notes.trim().is_empty() {
                            section_card(ui, &format!("ЧТО НОВОГО В {}", info.latest_version), |ui| {
                                egui::ScrollArea::vertical().max_height(130.0).show(ui, |ui| {
                                    ui.label(RichText::new(&info.notes).size(11.5).color(TEXT_SECONDARY));
                                });
                            });
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!upd.checking && !upd.downloading, egui::Button::new("Проверить сейчас")).clicked() {
                            check_for_updates_async(Arc::clone(&self.update_state), ctx.clone());
                        }
                        if let Some(ref info) = upd.info {
                            if info.is_newer
                                && accent_cta_button(ui, "Скачать и установить", !upd.downloading).clicked()
                            {
                                download_and_apply_update_async(
                                    info.download_url.clone(),
                                    info.expected_sha256.clone(),
                                    Arc::clone(&self.update_state),
                                    ctx.clone(),
                                );
                            }
                        }
                    });
                });
            self.show_updater = open;
        }

        if self.show_license {
            let mut open = self.show_license;
            egui::Window::new("Активация Morozov Studio Pro")
                .collapsible(false)
                .default_width(470.0)
                .open(&mut open)
                .show(ctx, |ui| {
                    section_card(ui, "ПРИВЯЗКА К ОБОРУДОВАНИЮ (HWID)", |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&self.license_state.hwid)
                                    .monospace()
                                    .strong()
                                    .size(13.5)
                                    .color(ACCENT),
                            );
                            if ghost_button(ui, "Копировать ID").clicked() {
                                ctx.copy_text(self.license_state.hwid.clone());
                                self.show_toast("ID устройства скопирован", false);
                            }
                        });
                        ui.label(
                            RichText::new("Ключ защищён подписью Ed25519 и шифрованием XChaCha20-Poly1305. Перенос на другой ПК невозможен.")
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    });

                    if let Some(ref pay) = self.license_state.active {
                        section_card(ui, "СТАТУС ЛИЦЕНЗИИ", |ui| {
                            ui.label(RichText::new("● Лицензия активна").strong().color(STATUS_GREEN));
                            ui.label(format!("Владелец: {}", pay.holder));
                            ui.label(format!("Тариф: {}", pay.tier));
                            ui.label(format!("ID лицензии: {}", pay.license_id));
                        });
                    } else {
                        section_card(ui, "ВВЕДИТЕ ЛИЦЕНЗИОННЫЙ КЛЮЧ", |ui| {
                            ui.text_edit_multiline(&mut self.license_key_input);
                            if let Some(ref err) = self.license_error {
                                ui.add_space(4.0);
                                ui.label(RichText::new(err).size(11.5).color(STATUS_RED));
                            }
                            ui.add_space(8.0);
                            if accent_cta_button(ui, "Активировать", !self.license_key_input.trim().is_empty()).clicked() {
                                match license::save_and_verify_license(&self.license_key_input, &self.license_state.hwid) {
                                    Ok(payload) => {
                                        self.license_state.active = Some(payload);
                                        self.license_error = None;
                                        self.license_key_input.clear();
                                        self.show_license = false;
                                        self.show_toast("Morozov Studio Pro успешно активирован!", false);
                                    }
                                    Err(e) => {
                                        self.license_error = Some(e);
                                    }
                                }
                            }
                        });
                    }
                });
            self.show_license = open;
        }

        if let Some((ref msg, is_err, _)) = self.toast {
            egui::Area::new(egui::Id::new("toast_overlay"))
                .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-18.0, -58.0))
                .show(ctx, |ui| {
                    let brd = if is_err { Color32::from_rgb(255, 69, 58) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 45) };
                    egui::Frame::none()
                        .fill(Color32::from_rgb(24, 24, 28))
                        .stroke(Stroke::new(1.0_f32, brd))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 9.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(msg).color(if is_err { Color32::from_rgb(255, 160, 154) } else { Color32::from_rgb(245, 245, 247) }));
                        });
                });
        }
    }
}

impl ShortCutApp {
    fn ui_home_hub(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Мои проекты")
                    .strong()
                    .size(20.0)
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(12.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.project_search)
                    .hint_text("Поиск по проектам...")
                    .desired_width(220.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if with_tip(
                    accent_cta_button(ui, "+ Новый проект", true),
                    "Новый проект (Нарезки)",
                    "Открывает длинное видео и автоматически ищет лучшие моменты для Shorts / Reels.",
                )
                .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Видео", &["mp4", "mov", "mkv", "webm", "avi"])
                        .pick_file()
                    {
                        self.open_video_path(path, ctx);
                    }
                }
                ui.add_space(8.0);
                if with_tip(
                    secondary_button(ui, "+ Полный монтаж"),
                    "Новый многодорожечный проект (NLE)",
                    "Создаёт пустой таймлайн V1/V2/A1/A2/T1 как в Premiere / CapCut для сборки ролика из нескольких исходников.",
                )
                .clicked()
                {
                    self.create_new_nle_project(ctx);
                }
            });
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new("Видео открываются напрямую с диска без копирования. В каждом проекте сохраняются нарезанные моменты, цвет, звук и титры.")
                .size(12.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(14.0);

        let q = self.project_search.trim().to_ascii_lowercase();
        let filtered: Vec<ProjectSummary> = self
            .projects_list
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.name.to_ascii_lowercase().contains(&q)
                    || p.video_path.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect();

        if filtered.is_empty() {
            let (rect, resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().min(540.0), 260.0),
                egui::Sense::click(),
            );
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let p = ui.painter_at(rect);
            p.rect_filled(
                rect,
                Rounding::same(10.0),
                if resp.hovered() { BG_CARD } else { BG_PANEL },
            );
            p.rect_stroke(
                rect,
                Rounding::same(10.0),
                Stroke::new(1.0_f32, if resp.hovered() { ACCENT } else { BORDER_SUBTLE }),
            );
            p.text(
                egui::Pos2::new(rect.center().x, rect.center().y - 20.0),
                egui::Align2::CENTER_CENTER,
                "Создайте первый проект",
                egui::FontId::proportional(16.0),
                TEXT_PRIMARY,
            );
            p.text(
                egui::Pos2::new(rect.center().x, rect.center().y + 6.0),
                egui::Align2::CENTER_CENTER,
                "Перетащите видео сюда или нажмите для выбора файла",
                egui::FontId::proportional(12.0),
                TEXT_MUTED,
            );
            if resp.clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Видео", &["mp4", "mov", "mkv", "webm", "avi"])
                    .pick_file()
                {
                    self.open_video_path(path, ctx);
                }
            }
            return;
        }

        let mut open_id: Option<String> = None;
        let mut del_id: Option<String> = None;
        let mut relink_id: Option<String> = None;

        let cols = if ui.available_width() > 960.0 { 3 } else { 2 };
        let gap = 12.0_f32;
        let card_w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).clamp(240.0, 420.0);
        let inner_w = (card_w - 20.0).max(200.0);

        egui::ScrollArea::vertical().id_salt("home_projects_scroll").show(ui, |ui| {
            for row in filtered.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for proj in row {
                        // Lazy-load thumbnail texture once
                        if !self.project_thumbs.contains_key(&proj.id) && proj.thumb_path.is_file() {
                            if let Ok(bytes) = std::fs::read(&proj.thumb_path) {
                                if let Ok(img) = image::load_from_memory(&bytes) {
                                    let rgba = img.to_rgba8();
                                    let (w, h) = rgba.dimensions();
                                    let cimg = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba.into_raw());
                                    let tex = ctx.load_texture(format!("thumb_{}", proj.id), cimg, egui::TextureOptions::LINEAR);
                                    self.project_thumbs.insert(proj.id.clone(), tex);
                                }
                            }
                        }

                        egui::Frame::none()
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(RADIUS_CARD))
                            .inner_margin(egui::Margin::same(10.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(inner_w);
                                    let thumb_h = (inner_w * 9.0 / 16.0).clamp(110.0, 175.0);
                                    let (trect, tresp) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, thumb_h),
                                        egui::Sense::click(),
                                    );
                                    let tresp = tresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let tp = ui.painter_at(trect);
                                    if let Some(tex) = self.project_thumbs.get(&proj.id) {
                                        tp.image(tex.id(), trect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)), Color32::WHITE);
                                    } else {
                                        tp.rect_filled(trect, Rounding::same(6.0), BG_INPUT);
                                        tp.text(trect.center(), egui::Align2::CENTER_CENTER, "VIDEO", egui::FontId::monospace(14.0), TEXT_MUTED);
                                    }
                                    if tresp.hovered() {
                                        tp.rect_stroke(trect, Rounding::same(6.0), Stroke::new(1.5_f32, ACCENT));
                                    }
                                    if tresp.clicked() {
                                        open_id = Some(proj.id.clone());
                                    }

                                    ui.add_space(8.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(inner_w, 26.0),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ghost_button(ui, "✕").on_hover_text("Удалить из списка").clicked() {
                                                del_id = Some(proj.id.clone());
                                            }
                                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&proj.name)
                                                            .strong()
                                                            .size(13.0)
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                        },
                                    );

                                    ui.add_space(2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{}  •  {}  •  {} сцен  •  {}",
                                                proj.aspect_label,
                                                format_timecode(proj.duration),
                                                proj.clips_count,
                                                format_relative_age(proj.updated_at)
                                            ))
                                            .size(11.5)
                                            .color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );

                                    ui.add_space(8.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(inner_w, 28.0),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if proj.video_exists {
                                                if secondary_button(ui, "Открыть").clicked() {
                                                    open_id = Some(proj.id.clone());
                                                }
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new("● Файл на месте")
                                                                .size(11.5)
                                                                .color(STATUS_GREEN),
                                                        )
                                                        .truncate(),
                                                    );
                                                });
                                            } else {
                                                if secondary_button(ui, "Указать файл").clicked() {
                                                    relink_id = Some(proj.id.clone());
                                                }
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new("⚠ Видео перемещено")
                                                                .size(11.5)
                                                                .color(STATUS_AMBER),
                                                        )
                                                        .truncate(),
                                                    );
                                                });
                                            }
                                        },
                                    );
                                });
                            });
                    }
                });
                ui.add_space(12.0);
            }
        });

        if let Some(id) = open_id {
            self.open_saved_project(&id, ctx);
        }
        if let Some(id) = del_id {
            projects::delete_project(&id);
            self.project_thumbs.remove(&id);
            self.projects_list = projects::list_projects();
            self.show_toast("Проект удалён из списка (видео на диске сохранено)", false);
        }
        if let Some(id) = relink_id {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Видео", &["mp4", "mov", "mkv", "webm", "avi"])
                .pick_file()
            {
                let pstr = path.to_string_lossy().to_string();
                match relink_project_video(&id, &pstr) {
                    Ok(_) => {
                        self.projects_list = projects::list_projects();
                        self.open_saved_project(&id, ctx);
                    }
                    Err(e) => self.show_toast(e, true),
                }
            }
        }
    }

    fn ui_left_media_pool(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        section_card(ui, "МЕДИАТЕКА ПРОЕКТА", |ui| {
            if with_tip(
                accent_cta_button(ui, "+ Добавить файлы", true),
                "Импорт исходников",
                "Добавляет несколько видео, картинок (PNG/JPG/WebP) или аудио (MP3/WAV/M4A) в проект. Можно также перетащить файлы в окно.",
            )
            .clicked()
            {
                self.import_nle_files_dialog(ctx);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if with_tip(
                    secondary_button(ui, "+ Титр T1"),
                    "Добавить текстовый титр",
                    "Создаёт новый текстовый клип на дорожке T1 в позиции ползунка.",
                )
                .clicked()
                {
                    self.nle_add_text_at_playhead();
                }
                if self.project.is_some()
                    && with_tip(
                        ghost_button(ui, "← Из Нарезок"),
                        "Импортировать сцены из Нарезок",
                        "Копирует отмеченные моменты, цвет, музыку и заголовки из вкладки «Нарезки».",
                    )
                    .clicked()
                {
                    self.send_smart_cuts_to_nle(ctx);
                }
            });
        });

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Исходники ({})", self.nle.assets.len()))
                    .strong()
                    .size(12.5)
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Клик +V1/+V2/+A1")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(4.0);

        let mut add_req: Option<(String, TargetTrack)> = None;
        let mut del_asset_id: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("nle_media_pool_scroll")
            .show(ui, |ui| {
                if self.nle.assets.is_empty() {
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("Перетащите сюда видео, картинки или музыку — они появятся в медиатеке.")
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                }

                let assets_snap = self.nle.assets.clone();
                for asset in &assets_snap {
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(RADIUS_CTRL))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if asset.kind == MediaKind::Image {
                                    if let Some(tid) = self.nle_preview.get_asset_thumb(asset, ctx) {
                                        ui.image((tid, Vec2::new(40.0, 28.0)));
                                    }
                                }
                                ui.vertical(|ui| {
                                    let badge_col = match asset.kind {
                                        MediaKind::Video => ACCENT,
                                        MediaKind::Image => STATUS_AMBER,
                                        MediaKind::Audio => STATUS_GREEN,
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(asset.kind.badge())
                                                .strong()
                                                .size(9.5)
                                                .color(badge_col),
                                        );
                                        let short_name: String = asset.filename.chars().take(20).collect();
                                        ui.label(
                                            RichText::new(short_name)
                                                .size(11.5)
                                                .color(TEXT_PRIMARY),
                                        )
                                        .on_hover_text(&asset.path);
                                    });
                                    let info = match asset.kind {
                                        MediaKind::Video => {
                                            format!("{:.1}с • {}×{}", asset.duration, asset.width, asset.height)
                                        }
                                        MediaKind::Image => {
                                            format!("{}×{} • 5.0с", asset.width, asset.height)
                                        }
                                        MediaKind::Audio => format!("{:.1}с • аудио", asset.duration),
                                    };
                                    ui.label(RichText::new(info).size(10.0).color(TEXT_MUTED));
                                });
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if asset.kind != MediaKind::Audio {
                                    if with_tip(
                                        ui.small_button("+V1"),
                                        "Добавить на дорожку V1",
                                        "Основной видеоряд (фоновый слой). Помещается в конец дорожки.",
                                    )
                                    .clicked()
                                    {
                                        add_req = Some((asset.id.clone(), TargetTrack::V1));
                                    }
                                    if with_tip(
                                        ui.small_button("+V2"),
                                        "Добавить на дорожку V2 (слой поверх)",
                                        "Оверлей, B-roll, веб-камера, логотип или стикер. Можно менять масштаб и прозрачность.",
                                    )
                                    .clicked()
                                    {
                                        add_req = Some((asset.id.clone(), TargetTrack::V2));
                                    }
                                }
                                if asset.kind == MediaKind::Audio || asset.has_audio {
                                    if with_tip(
                                        ui.small_button("+A1"),
                                        "Добавить на дорожку A1",
                                        "Основная аудиодорожка (музыка или речь).",
                                    )
                                    .clicked()
                                    {
                                        add_req = Some((asset.id.clone(), TargetTrack::A1));
                                    }
                                    if with_tip(
                                        ui.small_button("+A2"),
                                        "Добавить на дорожку A2",
                                        "Дополнительная аудиодорожка (SFX, закадровый голос).",
                                    )
                                    .clicked()
                                    {
                                        add_req = Some((asset.id.clone(), TargetTrack::A2));
                                    }
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if with_tip(
                                        ghost_button(ui, "✕"),
                                        "Убрать из медиатеки",
                                        "Удаляет исходник и связанные с ним клипы из проекта (файл на диске не удаляется).",
                                    )
                                    .clicked()
                                    {
                                        del_asset_id = Some(asset.id.clone());
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            });

        if let Some((aid, track)) = add_req {
            self.nle_history.record(&self.nle);
            if let Some(sel) = self.nle.add_asset_to_track(&aid, track, None) {
                self.nle_selection = sel;
                self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
                self.trigger_autosave("autosave", false);
            }
        }
        if let Some(aid) = del_asset_id {
            self.nle_history.record(&self.nle);
            self.nle.assets.retain(|a| a.id != aid);
            self.nle.video_clips.retain(|c| c.asset_id != aid);
            self.nle.audio_clips.retain(|c| c.asset_id != aid);
            self.nle_selection = NleSelection::None;
            self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
            self.trigger_autosave("autosave", false);
        }
    }

    fn ui_tab_frame(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.editor_mode == EditorMode::FullNle {
            let mut want_reset = false;
            let mut want_del: Option<bool> = None;
            let mut changed_preview = false;
            if let NleSelection::Video(idx) = self.nle_selection {
                if let Some(clip) = self.nle.video_clips.get_mut(idx) {
                    section_card(ui, "ТРАНСФОРМАЦИЯ КЛИПА", |ui| {
                        ui.label(
                            RichText::new(format!("{} ({})", clip.name, if clip.track == 0 { "V1" } else { "V2" }))
                                .strong()
                                .size(11.5)
                                .color(ACCENT),
                        );
                        ui.add_space(4.0);
                        changed_preview |= pro_slider_f32_tip(
                            ui,
                            "Масштаб",
                            &mut clip.transform.scale,
                            0.1..=4.0,
                            "×",
                            2,
                            "Масштаб клипа",
                            "Уменьшает или увеличивает слой. 1.00× — подгонка по ширине/высоте кадра.",
                        );
                        changed_preview |= pro_slider_f32_tip(
                            ui,
                            "Позиция X",
                            &mut clip.transform.pos_x,
                            -1.0..=1.0,
                            "",
                            2,
                            "Смещение по горизонтали",
                            "Двигает слой влево/вправо. Также можно таскать прямо на мониторе!",
                        );
                        changed_preview |= pro_slider_f32_tip(
                            ui,
                            "Позиция Y",
                            &mut clip.transform.pos_y,
                            -1.0..=1.0,
                            "",
                            2,
                            "Смещение по вертикали",
                            "Двигает слой вверх/вниз. Удобно для PiP, веб-камеры и B-roll.",
                        );
                        changed_preview |= pro_slider_f32_tip(
                            ui,
                            "Поворот",
                            &mut clip.transform.rotation_deg,
                            -180.0..=180.0,
                            "°",
                            1,
                            "Угол поворота",
                            "Поворачивает видео или картинку вокруг центра слоя.",
                        );
                        changed_preview |= pro_slider_f32_tip(
                            ui,
                            "Прозрачность",
                            &mut clip.transform.opacity,
                            0.0..=1.0,
                            "",
                            2,
                            "Непрозрачность (Opacity)",
                            "1.00 — полностью видимый слой, 0.00 — полностью прозрачный.",
                        );
                        ui.add_space(4.0);
                        egui::ComboBox::from_label("Наложение")
                            .selected_text(clip.transform.blend_mode.label())
                            .show_ui(ui, |ui| {
                                for bm in [
                                    BlendMode::Normal,
                                    BlendMode::Screen,
                                    BlendMode::Add,
                                    BlendMode::Multiply,
                                    BlendMode::Overlay,
                                ] {
                                    if ui.selectable_value(&mut clip.transform.blend_mode, bm, bm.label()).clicked() {
                                        changed_preview = true;
                                    }
                                }
                            });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut clip.transform.flip_h, "Отразить H").changed() {
                                changed_preview = true;
                            }
                            if ui.checkbox(&mut clip.transform.flip_v, "Отразить V").changed() {
                                changed_preview = true;
                            }
                            if with_tip(
                                ghost_button(ui, "Сбросить"),
                                "Сбросить трансформацию",
                                "Возвращает масштаб 1.0×, позицию 0/0, поворот 0° и прозрачность 100%.",
                            )
                            .clicked()
                            {
                                want_reset = true;
                            }
                        });
                    });

                    section_card(ui, "СКОРОСТЬ, FADE И ПЕРЕХОДЫ", |ui| {
                        pro_slider_f32_tip(
                            ui,
                            "Скорость",
                            &mut clip.speed,
                            0.25..=4.0,
                            "×",
                            2,
                            "Скорость воспроизведения",
                            "Замедляет (< 1.0×) или ускоряет (> 1.0×) выбранный видеоклип.",
                        );
                        pro_slider_f32_tip(
                            ui,
                            "Fade In",
                            &mut clip.fade_in,
                            0.0..=3.0,
                            " с",
                            2,
                            "Плавное появление",
                            "Длительность проявления клипа из прозрачности/чёрного.",
                        );
                        pro_slider_f32_tip(
                            ui,
                            "Fade Out",
                            &mut clip.fade_out,
                            0.0..=3.0,
                            " с",
                            2,
                            "Плавное затухание",
                            "Длительность исчезновения клипа в конце.",
                        );
                        egui::ComboBox::from_label("Входной переход")
                            .selected_text(clip.transition_in.label())
                            .show_ui(ui, |ui| {
                                for tr in [
                                    TrailerTransition::Cut,
                                    TrailerTransition::Fade,
                                    TrailerTransition::DipBlack,
                                    TrailerTransition::Flash,
                                    TrailerTransition::ZoomIn,
                                    TrailerTransition::WipeLeft,
                                ] {
                                    ui.selectable_value(&mut clip.transition_in, tr.clone(), tr.label());
                                }
                            });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if with_tip(
                                secondary_button(ui, "Удалить"),
                                "Удалить клип (Delete)",
                                "Убирает выбранный клип с дорожки, оставляя пустой промежуток.",
                            )
                            .clicked()
                            {
                                want_del = Some(false);
                            }
                            if with_tip(
                                ghost_button(ui, "Со сдвигом"),
                                "Ripple Delete (Shift+Delete)",
                                "Удаляет клип и сдвигает следующие клипы этой дорожки влево.",
                            )
                            .clicked()
                            {
                                want_del = Some(true);
                            }
                        });
                    });
                }
            } else {
                section_card(ui, "ВЫБРАННЫЙ КЛИП", |ui| {
                    ui.label(
                        RichText::new("Выберите видео или картинку на дорожке V1 / V2, чтобы настроить масштаб, позицию, прозрачность, режим наложения и скорость.")
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                });
            }

            if want_reset {
                self.nle_history.record(&self.nle);
                if let NleSelection::Video(idx) = self.nle_selection {
                    if let Some(c) = self.nle.video_clips.get_mut(idx) {
                        c.transform = Default::default();
                    }
                }
                changed_preview = true;
            }
            if let Some(ripple) = want_del {
                self.nle_delete_selected(ripple);
                changed_preview = true;
            }
            if changed_preview && !self.nle_preview.is_playing {
                self.nle_preview.request_at(&self.nle, self.nle_preview.current_time, false, ctx);
            }

            section_card(ui, "ФОРМАТ И ЭКСПОРТ РОЛИКА", |ui| {
                grid_selector_tips(
                    ui,
                    2,
                    &mut self.crop.aspect_ratio,
                    &[
                        (AspectRatio::Vertical9x16, "9:16 Shorts", "Вертикальный ролик 1080×1920 для TikTok, Reels и Shorts."),
                        (AspectRatio::Horizontal16x9, "16:9 YouTube", "Горизонтальный ролик 1920×1080 для YouTube."),
                        (AspectRatio::Square1x1, "1:1 Квадрат", "Квадратный формат 1080×1080 для соцсетей."),
                        (AspectRatio::Cinema239, "2.39:1 Кино", "Широкоэкранное кино с чёрными полосами."),
                    ],
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Частота кадров").size(11.5).color(TEXT_MUTED));
                segmented_control_tips(
                    ui,
                    &mut self.crop.fps,
                    &[
                        (30_u32, "30 FPS", "Стандартная частота кадров — быстрее рендерится."),
                        (60_u32, "60 FPS", "Плавные 60 кадров/с для динамичных роликов и игр."),
                    ],
                );
                ui.add_space(4.0);
                with_tip(
                    ui.checkbox(&mut self.crop.upscale_4k, "Апскейл 4K Ultra + строго 60 FPS"),
                    "4K Ultra (Lanczos + CAS)",
                    "Масштабирует финальный ролик в 4K с повышением чёткости и фиксированными 60 FPS.",
                );
                if self.crop.upscale_4k {
                    self.crop.fps = 60;
                    pro_slider_f32_tip(
                        ui,
                        "Детализация 4K",
                        &mut self.crop.upscale_sharpness,
                        0.0..=1.0,
                        "",
                        2,
                        "Контрастная резкость (CAS)",
                        "Управляет силой повышения резкости при апскейле в 4K.",
                    );
                }
            });
            return;
        }

        section_card(ui, "ФОРМАТ И ТРЕЙЛЕР", |ui| {
            grid_selector_tips(
                ui,
                2,
                &mut self.crop.aspect_ratio,
                &[
                    (AspectRatio::Vertical9x16, "9:16 Shorts", "Вертикальный формат 1080×1920 для TikTok / Reels / Shorts."),
                    (AspectRatio::Horizontal16x9, "16:9 YouTube", "Классический горизонтальный формат 1920×1080."),
                    (AspectRatio::Square1x1, "1:1 Квадрат", "Квадратный формат 1080×1080."),
                    (AspectRatio::Cinema239, "2.39:1 Кино", "Анаморфное кино 2.39:1 с полосами."),
                ],
            );
            ui.add_space(4.0);
            ui.checkbox(&mut self.trailer.merge_clips, "Склеить отмеченные сцены в 1 трейлер (AAA)");
            if self.trailer.merge_clips {
                ui.add_space(6.0);
                egui::ComboBox::from_label("Переход")
                    .selected_text(self.trailer.transition.label())
                    .show_ui(ui, |ui| {
                        for tr in [
                            TrailerTransition::DipBlack,
                            TrailerTransition::Fade,
                            TrailerTransition::Flash,
                            TrailerTransition::ZoomIn,
                            TrailerTransition::WipeLeft,
                            TrailerTransition::Cut,
                        ] {
                            ui.selectable_value(&mut self.trailer.transition, tr.clone(), tr.label());
                        }
                    });
                ui.add_space(4.0);
                pro_slider_f32(ui, "Длительность перехода", &mut self.trailer.transition_duration, 0.1..=1.0, " с", 2);
                ui.checkbox(&mut self.trailer.beat_sync, "Авто-подгонка сцен под биты музыки");
                ui.checkbox(&mut self.trailer.auto_sfx, "Авто-саунддизайн (Riser, Braaam)");
                ui.checkbox(&mut self.trailer.lowpass_intro, "Low-pass Intro (плавный старт → дроп)");
                ui.add_space(4.0);
                ui.label(RichText::new("Intro Title Card").size(11.5).color(TEXT_MUTED));
                ui.text_edit_singleline(&mut self.trailer.intro_title);
                ui.label(RichText::new("Outro Title Card").size(11.5).color(TEXT_MUTED));
                ui.text_edit_singleline(&mut self.trailer.outro_title);
            }
        });

        section_card(ui, "КАДРИРОВАНИЕ И МАСШТАБ", |ui| {
            grid_selector(
                ui,
                2,
                &mut self.crop.mode,
                &[
                    (CropMode::Center, "Центр / X"),
                    (CropMode::StreamerLayout, "Вебка + Видео"),
                    (CropMode::ZoomPan, "Zoom & Pan"),
                    (CropMode::BlurBg, "Размытый фон"),
                    (CropMode::FitBlack, "Вписать (чёрный)"),
                    (CropMode::SplitTop, "Split (верх/низ)"),
                ],
            );
            ui.add_space(4.0);
            pro_slider_f32(ui, "Масштаб (Zoom)", &mut self.crop.zoom, 1.0..=2.5, "×", 2);
            let (sw, sh) = self
                .project
                .as_ref()
                .map(|m| (m.width, m.height))
                .unwrap_or((1920, 1080));
            let (_, _, can_pan_x, can_pan_y) =
                crate::player::compute_pan_bounds(sw, sh, &self.crop);
            if !can_pan_x {
                self.crop.x_offset = 0.0;
            }
            if !can_pan_y {
                self.crop.y_offset = 0.0;
            }
            ui.add_enabled_ui(can_pan_x, |ui| {
                pro_slider_f32(ui, "Сдвиг по X", &mut self.crop.x_offset, -1.0..=1.0, "", 2);
            });
            ui.add_enabled_ui(can_pan_y, |ui| {
                pro_slider_f32(ui, "Сдвиг по Y", &mut self.crop.y_offset, -1.0..=1.0, "", 2);
            });
            if !can_pan_x
                && !can_pan_y
                && matches!(
                    self.crop.mode,
                    CropMode::Center | CropMode::ZoomPan | CropMode::SplitTop
                )
            {
                ui.label(
                    RichText::new("Для сдвига увеличьте Масштаб (Zoom > 1.00×)")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            }
            if self.crop.mode == CropMode::StreamerLayout {
                ui.add_space(4.0);
                ui.label(RichText::new("Веб-камера + Авто-Режиссёр 2.0").size(11.5).color(TEXT_SECONDARY));
                pro_slider_f32(ui, "Доля вебки", &mut self.crop.streamer.split_ratio, 0.2..=0.65, "", 2);
                pro_slider_f32(ui, "Вебка X", &mut self.crop.streamer.webcam_rect.x, 0.0..=0.7, "", 2);
                pro_slider_f32(ui, "Вебка Y", &mut self.crop.streamer.webcam_rect.y, 0.0..=0.7, "", 2);
                pro_slider_f32(ui, "Ширина вебки", &mut self.crop.streamer.webcam_rect.w, 0.1..=0.6, "", 2);
                ui.add_space(4.0);
                ui.checkbox(&mut self.crop.streamer.smart_switch, "Авто-переключение Вебка ↔ Игра");
                ui.checkbox(&mut self.crop.streamer.transition_cut, "Резкая склейка (без Crossfade)");
                ui.horizontal(|ui| {
                    let btn_lbl = if self.cam_analyzing {
                        "Анализ ракурсов..."
                    } else {
                        "Авто-Режиссёр 2.0 (Анализ)"
                    };
                    if ui
                        .add_enabled(!self.cam_analyzing && self.project.is_some(), egui::Button::new(btn_lbl))
                        .clicked()
                    {
                        if let Some(ref meta) = self.project {
                            let clip = self.active_or_first_clip(meta);
                            self.cam_analyzing = true;
                            let path = meta.path.clone();
                            let st_cfg = self.crop.streamer.clone();
                            let pending = Arc::clone(&self.cam_pending);
                            let ctx_c = ctx.clone();
                            std::thread::spawn(move || {
                                let res = analyze_reaction_camera(&path, clip.start, clip.end, &st_cfg);
                                if let Ok(mut g) = pending.lock() {
                                    *g = Some(res);
                                }
                                ctx_c.request_repaint();
                            });
                        }
                    }
                    if !self.crop.streamer.camera_cues.is_empty() && ghost_button(ui, "Сбросить").clicked() {
                        self.crop.streamer.camera_cues.clear();
                    }
                });
                for (i, cue) in self.crop.streamer.camera_cues.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("#{}: {:.1}s – {:.1}s", i + 1, cue.start, cue.end))
                                .monospace()
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                        if ghost_button(ui, cue.shot.label()).clicked() {
                            cue.shot = match cue.shot {
                                ReactionShot::Split => ReactionShot::WebcamFocus,
                                ReactionShot::WebcamFocus => ReactionShot::GameplayFocus,
                                ReactionShot::GameplayFocus => ReactionShot::Split,
                            };
                        }
                    });
                }
            }
        });

        section_card(ui, "ЭКСПОРТ И ЧАСТОТА КАДРОВ", |ui| {
            ui.checkbox(&mut self.crop.mirror, "Отразить по горизонтали");
            ui.add_space(6.0);
            ui.label(RichText::new("Частота кадров").size(11.5).color(TEXT_MUTED));
            ui.add_space(2.0);
            segmented_control_tips(
                ui,
                &mut self.crop.fps,
                &[
                    (30_u32, "30 FPS", "Классические 30 кадров/с."),
                    (60_u32, "60 FPS", "Плавные 60 кадров/с."),
                ],
            );
            ui.add_space(4.0);
            ui.checkbox(&mut self.crop.upscale_4k, "Апскейл 4K Ultra + строго 60 FPS (Lanczos + CAS)");
            if self.crop.upscale_4k {
                self.crop.fps = 60;
                ui.add_space(4.0);
                pro_slider_f32(ui, "Детализация 4K", &mut self.crop.upscale_sharpness, 0.0..=1.0, "", 2);
            }
        });
    }

    fn ui_tab_color(&mut self, ui: &mut egui::Ui) {
        if self.editor_mode == EditorMode::FullNle {
            let mut copy_color: Option<NleClipColor> = None;
            let mut reset_clip_color = false;
            if let NleSelection::Video(idx) = self.nle_selection {
                if let Some(clip) = self.nle.video_clips.get_mut(idx) {
                    section_card(ui, "ЦВЕТ ВЫБРАННОГО КЛИПА", |ui| {
                        ui.label(RichText::new(&clip.name).strong().size(11.5).color(ACCENT));
                        ui.add_space(4.0);
                        egui::ComboBox::from_label("Пресет клипа")
                            .selected_text(clip.color.preset.label())
                            .show_ui(ui, |ui| {
                                for p in [
                                    LumetriPreset::None,
                                    LumetriPreset::CrispClean,
                                    LumetriPreset::MoodyDark,
                                    LumetriPreset::TealOrange,
                                    LumetriPreset::WarmFilm,
                                ] {
                                    ui.selectable_value(&mut clip.color.preset, p.clone(), p.label());
                                }
                            });
                        ui.add_space(4.0);
                        pro_slider_f32_tip(ui, "Экспозиция", &mut clip.color.exposure, -0.35..=0.35, "", 2, "Яркость клипа", "Осветляет или затемняет только выбранный клип.");
                        pro_slider_f32_tip(ui, "Контраст", &mut clip.color.contrast, 0.65..=1.55, "", 2, "Контраст клипа", "Усиливает разницу между светлыми и тёмными участками.");
                        pro_slider_f32_tip(ui, "Насыщенность", &mut clip.color.saturation, 0.0..=2.0, "", 2, "Насыщенность", "0.0 — чёрно-белый кадр, 2.0 — очень сочные цвета.");
                        pro_slider_f32_tip(ui, "Температура", &mut clip.color.temperature, -0.25..=0.25, "", 2, "Баланс белого", "Влево — холоднее (синий), вправо — теплее (золотой).");
                        pro_slider_f32_tip(ui, "Резкость", &mut clip.color.sharpness, 0.0..=1.0, "", 2, "Локальная резкость", "Повышает детализацию именно этого исходника.");
                        pro_slider_f32_tip(ui, "Виньетка", &mut clip.color.vignette, 0.0..=0.5, "", 2, "Виньетка клипа", "Затемняет края кадра для акцента на центре.");
                        egui::ComboBox::from_label("Фильтр клипа")
                            .selected_text(clip.color.capcut_filter.label())
                            .show_ui(ui, |ui| {
                                for f in [
                                    CapcutFilter::None,
                                    CapcutFilter::WarmSunset,
                                    CapcutFilter::ColdIce,
                                    CapcutFilter::BwNoir,
                                    CapcutFilter::VhsRgb,
                                    CapcutFilter::FilmGrain,
                                ] {
                                    ui.selectable_value(&mut clip.color.capcut_filter, f.clone(), f.label());
                                }
                            });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if with_tip(
                                secondary_button(ui, "Применить ко всем клипам"),
                                "Скопировать цвет на весь ролик",
                                "Применяет текущую цветокоррекцию этого клипа ко всем клипам на V1 и V2.",
                            )
                            .clicked()
                            {
                                copy_color = Some(clip.color.clone());
                            }
                            if with_tip(
                                ghost_button(ui, "Сбросить"),
                                "Сбросить цвет клипа",
                                "Возвращает нейтральные значения цветокоррекции для этого клипа.",
                            )
                            .clicked()
                            {
                                reset_clip_color = true;
                            }
                        });
                    });
                }
            }
            if let Some(col) = copy_color {
                self.nle_history.record(&self.nle);
                self.nle.apply_color_to_all_video_clips(&col);
                self.show_toast("Цвет применён ко всем видеоклипам", false);
            }
            if reset_clip_color {
                self.nle_history.record(&self.nle);
                if let NleSelection::Video(idx) = self.nle_selection {
                    if let Some(c) = self.nle.video_clips.get_mut(idx) {
                        c.color = NleClipColor::default();
                    }
                }
            }
            section_card(ui, "МАСТЕР-ЦВЕТ ВСЕГО РОЛИКА", |ui| {
                with_tip(
                    ui.checkbox(&mut self.nle.master_apply_global_grade, "Применять общую цветокоррекцию поверх всех клипов"),
                    "Мастер-грейдинг",
                    "Накладывает настройки Lumetri, 3D LUT и кино-оптики ниже на финальный композит всего ролика.",
                );
            });
        }

        section_card(ui, "ЦВЕТОКОРРЕКЦИЯ LUMETRI & LUT", |ui| {
            egui::ComboBox::from_label("Пресет Lumetri")
                .selected_text(self.effects.lumetri.preset.label())
                .show_ui(ui, |ui| {
                    for p in [LumetriPreset::None, LumetriPreset::CrispClean, LumetriPreset::MoodyDark, LumetriPreset::TealOrange, LumetriPreset::WarmFilm] {
                        ui.selectable_value(&mut self.effects.lumetri.preset, p.clone(), p.label());
                    }
                });
            ui.add_space(6.0);
            pro_slider_f32(ui, "Экспозиция", &mut self.effects.lumetri.exposure, -0.35..=0.35, "", 2);
            pro_slider_f32(ui, "Контраст", &mut self.effects.lumetri.contrast, 0.65..=1.55, "", 2);
            pro_slider_f32(ui, "Насыщенность", &mut self.effects.lumetri.saturation, 0.0..=2.0, "", 2);
            pro_slider_f32(ui, "Температура", &mut self.effects.lumetri.temperature, -0.25..=0.25, "", 2);
            pro_slider_f32(ui, "Резкость", &mut self.effects.lumetri.sharpness, 0.0..=1.0, "", 2);
            pro_slider_f32(ui, "Виньетка", &mut self.effects.lumetri.vignette_strength, 0.0..=0.5, "", 2);
            ui.add_space(4.0);
            egui::ComboBox::from_label("Фильтр CapCut")
                .selected_text(self.effects.capcut_filter.label())
                .show_ui(ui, |ui| {
                    for f in [CapcutFilter::None, CapcutFilter::WarmSunset, CapcutFilter::ColdIce, CapcutFilter::BwNoir, CapcutFilter::VhsRgb, CapcutFilter::FilmGrain] {
                        ui.selectable_value(&mut self.effects.capcut_filter, f.clone(), f.label());
                    }
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Загрузить 3D LUT (.cube)").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("3D LUT", &["cube"]).pick_file() {
                        self.effects.lumetri.lut_path = Some(p.to_string_lossy().to_string());
                    }
                }
                if self.effects.lumetri.lut_path.is_some() && ghost_button(ui, "Сбросить LUT").clicked() {
                    self.effects.lumetri.lut_path = None;
                }
            });
        });

        section_card(ui, "КИНО-ОПТИКА И MOTION FX", |ui| {
            egui::Grid::new("fx_checks").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.checkbox(&mut self.effects.color_grade, "Авто-цвет");
                ui.checkbox(&mut self.effects.motion_zoom, "Плавный зум");
                ui.end_row();
                ui.checkbox(&mut self.effects.smart_zoom, "Punch-In зум");
                ui.checkbox(&mut self.effects.sharpen, "Резкость");
                ui.end_row();
                ui.checkbox(&mut self.effects.vignette, "Виньетка");
                ui.checkbox(&mut self.effects.fade_transitions, "Fade In/Out");
                ui.end_row();
                ui.checkbox(&mut self.effects.optical_flow_slowmo, "Optical Flow Slow-Mo");
                ui.checkbox(&mut self.effects.anti_compression, "Анти-мыло (TikTok/Reels)");
                ui.end_row();
                ui.checkbox(&mut self.compression_sim, "Превью сжатия соцсетей");
                ui.label("");
                ui.end_row();
            });
            ui.add_space(6.0);
            pro_slider_f32(ui, "Скорость клипа", &mut self.effects.speed, 0.5..=2.0, "×", 2);
            egui::ComboBox::from_label("Speed Ramp")
                .selected_text(self.effects.speed_ramp.label())
                .show_ui(ui, |ui| {
                    for sr in [SpeedRampMode::None, SpeedRampMode::FastIn, SpeedRampMode::HeroSlowmo, SpeedRampMode::RampOut] {
                        ui.selectable_value(&mut self.effects.speed_ramp, sr.clone(), sr.label());
                    }
                });
            ui.add_space(4.0);
            egui::ComboBox::from_label("Хук старта (AE)")
                .selected_text(self.effects.hook_vfx.label())
                .show_ui(ui, |ui| {
                    for hv in [HookVfx::None, HookVfx::CameraShake, HookVfx::WhiteFlash, HookVfx::GlitchRgb, HookVfx::ZoomBlur] {
                        ui.selectable_value(&mut self.effects.hook_vfx, hv.clone(), hv.label());
                    }
                });
            ui.add_space(6.0);
            pro_slider_f32(ui, "Bloom (свечение)", &mut self.effects.bloom_strength, 0.0..=1.0, "", 2);
            pro_slider_f32(ui, "35mm Film Grain", &mut self.effects.film_grain, 0.0..=1.0, "", 2);
            pro_slider_f32(ui, "RGB Аберрация", &mut self.effects.chromatic_aberration, 0.0..=1.0, "", 2);
        });
    }

    fn ui_tab_text(&mut self, ui: &mut egui::Ui) {
        if self.editor_mode == EditorMode::FullNle {
            section_card(ui, "ДОРОЖКА ТИТРОВ (T1)", |ui| {
                if with_tip(
                    accent_cta_button(ui, "+ Новый титр на T1", true),
                    "Добавить титр",
                    "Создаёт отдельный текстовый клип в текущей позиции ползунка. Его можно двигать на мониторе и обрезать на таймлайне.",
                )
                .clicked()
                {
                    self.nle_add_text_at_playhead();
                }
            });

            let mut del_tx: Option<usize> = None;
            if let NleSelection::Text(idx) = self.nle_selection {
                if let Some(tx) = self.nle.text_clips.get_mut(idx) {
                    section_card(ui, "РЕДАКТОР ВЫБРАННОГО ТИТРА", |ui| {
                        ui.label(RichText::new("Текст (можно перетаскивать на мониторе)").size(11.5).color(TEXT_MUTED));
                        ui.text_edit_multiline(&mut tx.text);
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Начало:").size(11.0).color(TEXT_MUTED));
                            ui.add(egui::DragValue::new(&mut tx.timeline_start).speed(0.1).range(0.0..=(tx.timeline_end - 0.2).max(0.0)));
                            ui.label(RichText::new("Конец:").size(11.0).color(TEXT_MUTED));
                            ui.add(egui::DragValue::new(&mut tx.timeline_end).speed(0.1).range((tx.timeline_start + 0.2)..=3600.0));
                        });
                        ui.add_space(6.0);
                        egui::ComboBox::from_label("Шрифт")
                            .selected_text(&tx.font)
                            .show_ui(ui, |ui| {
                                for f in [
                                    "Montserrat ExtraBold",
                                    "Impact",
                                    "Arial Black",
                                    "Segoe UI",
                                    "Georgia",
                                    "Times New Roman",
                                    "Consolas",
                                    "Trebuchet MS",
                                    "Bahnschrift",
                                ] {
                                    ui.selectable_value(&mut tx.font, f.to_string(), f);
                                }
                            });
                        egui::ComboBox::from_label("Анимация")
                            .selected_text(tx.animation.label())
                            .show_ui(ui, |ui| {
                                for a in [
                                    TextAnimation::FadeZoom,
                                    TextAnimation::Typewriter,
                                    TextAnimation::PopIn,
                                    TextAnimation::SlideUp,
                                    TextAnimation::GlitchIn,
                                    TextAnimation::CinemaTracking,
                                    TextAnimation::None,
                                ] {
                                    ui.selectable_value(&mut tx.animation, a.clone(), a.label());
                                }
                            });
                        egui::ComboBox::from_label("Подложка")
                            .selected_text(tx.style.label())
                            .show_ui(ui, |ui| {
                                for s in [
                                    BannerStyle::WhiteBox,
                                    BannerStyle::YellowBox,
                                    BannerStyle::RedBox,
                                    BannerStyle::CinemaGlass,
                                    BannerStyle::NeonGlow,
                                    BannerStyle::CleanText,
                                ] {
                                    ui.selectable_value(&mut tx.style, s.clone(), s.label());
                                }
                            });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Цвет:").size(11.5).color(TEXT_SECONDARY));
                            ui.color_edit_button_srgb(&mut tx.color);
                            ui.add_space(8.0);
                            ui.label(RichText::new("Обводка:").size(11.5).color(TEXT_SECONDARY));
                            ui.color_edit_button_srgb(&mut tx.stroke_color);
                            ui.checkbox(&mut tx.uppercase, "CAPS");
                        });
                        ui.add_space(6.0);
                        pro_slider_i32_tip(ui, "Размер", &mut tx.font_size, 18..=140, " px", "Размер шрифта", "Базовый кегль титра в финальном разрешении.");
                        pro_slider_i32_tip(ui, "Масштаб", &mut tx.scale_pct, 40..=250, "%", "Масштаб титра", "Дополнительное масштабирование текстового блока.");
                        pro_slider_i32_tip(ui, "Обводка", &mut tx.stroke_width, 0..=16, " px", "Толщина обводки", "Делает текст читаемым на любом фоне.");
                        pro_slider_f32_tip(ui, "Прозрачность", &mut tx.opacity, 0.0..=1.0, "", 2, "Opacity титра", "1.00 — полностью непрозрачный текст.");
                        pro_slider_f32_tip(ui, "Поворот", &mut tx.rotation_deg, -45.0..=45.0, "°", 1, "Наклон титра", "Поворачивает титр на заданный угол.");
                        pro_slider_f32_tip(ui, "Позиция X", &mut tx.x_pct, 0.05..=0.95, "", 2, "Горизонтальное положение", "Доля от ширины кадра (0.50 = ровно по центру).");
                        pro_slider_f32_tip(ui, "Позиция Y", &mut tx.y_pct, 0.05..=0.95, "", 2, "Вертикальное положение", "Доля от высоты кадра (0.15 = верх, 0.85 = низ).");
                        ui.add_space(6.0);
                        if with_tip(
                            secondary_button(ui, "Удалить титр"),
                            "Удалить текстовый клип",
                            "Убирает выбранный титр с дорожки T1.",
                        )
                        .clicked()
                        {
                            del_tx = Some(idx);
                        }
                    });
                }
            } else {
                section_card(ui, "ПОДСКАЗКА", |ui| {
                    ui.label(
                        RichText::new("Выберите титр на дорожке T1 или нажмите «+ Новый титр на T1», чтобы редактировать шрифт, цвет, анимацию и положение.")
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                });
            }
            if let Some(i) = del_tx {
                self.nle_history.record(&self.nle);
                if i < self.nle.text_clips.len() {
                    self.nle.text_clips.remove(i);
                }
                self.nle_selection = NleSelection::None;
            }
            return;
        }

        section_card(ui, "ТЕКСТ И СТИЛЬ ПЛАШКИ", |ui| {
            ui.label(RichText::new("Заголовок поверх видео (перетаскивается на мониторе)").size(11.5).color(TEXT_MUTED));
            ui.text_edit_multiline(&mut self.effects.banner_text);
            ui.add_space(6.0);

            egui::ComboBox::from_label("Шрифт")
                .selected_text(&self.effects.banner_font)
                .show_ui(ui, |ui| {
                    for f in [
                        "Montserrat ExtraBold",
                        "Impact",
                        "Arial Black",
                        "Segoe UI",
                        "Georgia",
                        "Times New Roman",
                        "Consolas",
                        "Trebuchet MS",
                        "Bahnschrift",
                    ] {
                        ui.selectable_value(&mut self.effects.banner_font, f.to_string(), f);
                    }
                });

            egui::ComboBox::from_label("Анимация")
                .selected_text(self.effects.banner_animation.label())
                .show_ui(ui, |ui| {
                    for a in [
                        TextAnimation::FadeZoom,
                        TextAnimation::Typewriter,
                        TextAnimation::PopIn,
                        TextAnimation::SlideUp,
                        TextAnimation::GlitchIn,
                        TextAnimation::CinemaTracking,
                        TextAnimation::None,
                    ] {
                        ui.selectable_value(&mut self.effects.banner_animation, a.clone(), a.label());
                    }
                });

            egui::ComboBox::from_label("Стиль подложки")
                .selected_text(self.effects.banner_style.label())
                .show_ui(ui, |ui| {
                    for s in [
                        BannerStyle::WhiteBox,
                        BannerStyle::YellowBox,
                        BannerStyle::RedBox,
                        BannerStyle::CinemaGlass,
                        BannerStyle::NeonGlow,
                        BannerStyle::CleanText,
                    ] {
                        ui.selectable_value(&mut self.effects.banner_style, s.clone(), s.label());
                    }
                });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Текст:").size(12.0).color(TEXT_SECONDARY));
                ui.color_edit_button_srgb(&mut self.effects.banner_color);
                ui.add_space(10.0);
                ui.label(RichText::new("Обводка:").size(12.0).color(TEXT_SECONDARY));
                ui.color_edit_button_srgb(&mut self.effects.banner_stroke_color);
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.effects.banner_auto_fit, "Авто-размер");
                ui.checkbox(&mut self.effects.banner_uppercase, "CAPS");
                ui.checkbox(&mut self.effects.banner_shadow, "Тень");
            });
        });

        section_card(ui, "ТИПОГРАФИКА И БЛОК", |ui| {
            pro_slider_i32(ui, "Размер шрифта", &mut self.effects.banner_font_size, 20..=120, " px");
            pro_slider_i32(ui, "Масштаб", &mut self.effects.banner_scale_pct, 50..=200, "%");
            pro_slider_i32(ui, "Интервал букв", &mut self.effects.banner_letter_spacing, -2..=24, " px");
            pro_slider_i32(ui, "Обводка", &mut self.effects.banner_stroke_width, 0..=14, " px");
            pro_slider_f32(ui, "Ширина блока", &mut self.effects.banner_width_pct, 0.35..=0.98, "", 2);
            pro_slider_f32(ui, "Поворот", &mut self.effects.banner_rotation, -45.0..=45.0, "°", 1);
        });
    }

    fn ui_tab_audio(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.editor_mode == EditorMode::FullNle {
            match self.nle_selection {
                NleSelection::Video(idx) => {
                    if let Some(vc) = self.nle.video_clips.get_mut(idx) {
                        section_card(ui, "ЗВУК ВЫБРАННОГО ВИДЕОКЛИПА", |ui| {
                            ui.label(RichText::new(&vc.name).strong().size(11.5).color(ACCENT));
                            ui.add_space(4.0);
                            pro_slider_f32_tip(ui, "Громкость клипа", &mut vc.volume, 0.0..=2.5, "×", 2, "Уровень звука", "Регулирует громкость оригинальной звуковой дорожки этого клипа.");
                            ui.checkbox(&mut vc.muted, "Выключить звук клипа (Mute)");
                        });
                    }
                }
                NleSelection::Audio(idx) => {
                    if let Some(ac) = self.nle.audio_clips.get_mut(idx) {
                        section_card(ui, "ВЫБРАННАЯ АУДИОДОРОЖКА", |ui| {
                            ui.label(RichText::new(&ac.name).strong().size(11.5).color(STATUS_GREEN));
                            ui.add_space(4.0);
                            pro_slider_f32_tip(ui, "Громкость", &mut ac.volume, 0.0..=2.5, "×", 2, "Громкость аудиоклипа", "0.0 — тишина, 1.0 — оригинал, 2.5 — усиление.");
                            pro_slider_f32_tip(ui, "Fade In", &mut ac.fade_in, 0.0..=5.0, " с", 2, "Плавное нарастание", "Длительность плавного входа звука в начале клипа.");
                            pro_slider_f32_tip(ui, "Fade Out", &mut ac.fade_out, 0.0..=5.0, " с", 2, "Плавное затухание", "Длительность плавного ухода звука в конце клипа.");
                            pro_slider_f32_tip(ui, "Скорость", &mut ac.speed, 0.5..=2.0, "×", 2, "Темп аудио", "Ускоряет или замедляет выбранный аудиоклип.");
                            ui.checkbox(&mut ac.muted, "Выключить звук (Mute)");
                        });
                    }
                }
                _ => {}
            }
        }

        section_card(ui, "МАСТЕРИНГ ГОЛОСА И ЛИМИТЕР", |ui| {
            let prev = self.audio.audio_preset.clone();
            egui::ComboBox::from_label("Пресет звука")
                .selected_text(self.audio.audio_preset.label())
                .show_ui(ui, |ui| {
                    for p in [
                        AudioPreset::YoutubeClear,
                        AudioPreset::PodcastWarm,
                        AudioPreset::GamingStream,
                        AudioPreset::CinemaTrailer,
                        AudioPreset::Custom,
                    ] {
                        ui.selectable_value(&mut self.audio.audio_preset, p.clone(), p.label());
                    }
                });
            if self.audio.audio_preset != prev {
                match self.audio.audio_preset {
                    AudioPreset::PodcastWarm => {
                        self.audio.eq_bass_db = 2.5;
                        self.audio.eq_mid_db = -2.0;
                        self.audio.eq_presence_db = 2.5;
                        self.audio.compressor_mode = CompressorMode::Broadcast;
                        self.audio.deesser_amount = 0.35;
                        self.audio.warmth = 0.25;
                    }
                    AudioPreset::YoutubeClear => {
                        self.audio.eq_bass_db = 0.5;
                        self.audio.eq_mid_db = -1.5;
                        self.audio.eq_presence_db = 3.0;
                        self.audio.compressor_mode = CompressorMode::Punchy;
                        self.audio.deesser_amount = 0.30;
                    }
                    AudioPreset::GamingStream => {
                        self.audio.eq_bass_db = 0.0;
                        self.audio.eq_mid_db = -1.0;
                        self.audio.eq_presence_db = 2.0;
                        self.audio.compressor_mode = CompressorMode::Broadcast;
                        self.audio.deesser_amount = 0.40;
                    }
                    AudioPreset::CinemaTrailer => {
                        self.audio.eq_bass_db = 3.5;
                        self.audio.eq_mid_db = -1.5;
                        self.audio.eq_presence_db = 2.5;
                        self.audio.compressor_mode = CompressorMode::Punchy;
                    }
                    AudioPreset::Custom => {}
                }
            }

            ui.add_space(6.0);
            pro_slider_f32(ui, "Громкость оригинала", &mut self.audio.voice_volume, 0.0..=2.0, "×", 2);
            ui.checkbox(&mut self.audio.limiter_enabled, "Brickwall True-Peak Лимитер");
            if self.audio.limiter_enabled {
                ui.add_space(4.0);
                pro_slider_f32(ui, "Потолок (Ceiling)", &mut self.audio.limiter_ceiling_db, -6.0..=-0.1, " dB", 1);
                pro_slider_u32(ui, "Release", &mut self.audio.limiter_release_ms, 10..=300, " ms");
            }

            ui.add_space(4.0);
            ui.label(RichText::new("Компрессор").size(11.5).color(TEXT_MUTED));
            grid_selector(
                ui,
                4,
                &mut self.audio.compressor_mode,
                &[
                    (CompressorMode::Off, "Выкл"),
                    (CompressorMode::Soft, "Soft"),
                    (CompressorMode::Punchy, "Punch"),
                    (CompressorMode::Broadcast, "Radio"),
                ],
            );

            ui.add_space(4.0);
            pro_slider_f32(ui, "Низ 110Hz", &mut self.audio.eq_bass_db, -8.0..=8.0, " dB", 1);
            pro_slider_f32(ui, "Бубнёж 350Hz", &mut self.audio.eq_mid_db, -8.0..=8.0, " dB", 1);
            pro_slider_f32(ui, "Ясность 3.5kHz", &mut self.audio.eq_presence_db, -8.0..=8.0, " dB", 1);
            pro_slider_f32(ui, "De-Esser (С/Ш)", &mut self.audio.deesser_amount, 0.0..=1.0, "", 2);
            pro_slider_f32(ui, "Тёплая сатурация", &mut self.audio.warmth, 0.0..=1.0, "", 2);

            ui.checkbox(&mut self.audio.noise_gate_enabled, "Noise Gate (тишина в паузах)");
            if self.audio.noise_gate_enabled {
                pro_slider_f32(ui, "Порог Gate", &mut self.audio.noise_gate_db, -65.0..=-20.0, " dB", 0);
            }
            ui.add_space(4.0);
            egui::Grid::new("audio_opts").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.checkbox(&mut self.audio.highpass_80, "High-Pass 80Hz");
                ui.checkbox(&mut self.audio.loudnorm, "Loudnorm -14 LUFS");
                ui.end_row();
                ui.checkbox(&mut self.audio.denoise, "Шумодав ПК");
                ui.checkbox(&mut self.audio.ducking, "Ducking музыки");
                ui.end_row();
                ui.checkbox(&mut self.audio.music_fade, "Fade музыки");
                ui.label("");
                ui.end_row();
            });
        });

        section_card(ui, "ФОНОВАЯ МУЗЫКА И СТЕРЕО", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Выбрать музыку (MP3/WAV)").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Аудио", &["mp3", "wav", "m4a", "aac", "ogg"])
                        .pick_file()
                    {
                        let s = p.to_string_lossy().to_string();
                        self.audio.music_path = Some(s.clone());
                        let pending = Arc::clone(&self.beats_pending);
                        let ctx_c = ctx.clone();
                        std::thread::spawn(move || {
                            let beats = detect_music_beats(&s);
                            if let Ok(mut g) = pending.lock() {
                                *g = Some((s, beats));
                            }
                            ctx_c.request_repaint();
                        });
                        self.show_toast("Музыка загружена, анализ битов...", false);
                    }
                }
                if self.audio.music_path.is_some() && ghost_button(ui, "Убрать").clicked() {
                    self.audio.music_path = None;
                    self.music_beats.clear();
                }
            });
            ui.add_space(6.0);
            pro_slider_f32(ui, "Громкость музыки", &mut self.audio.music_volume, 0.0..=1.0, "", 2);
            pro_slider_f32(ui, "Стерео-ширина", &mut self.audio.music_stereo_width, 0.5..=2.0, "×", 2);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let k_lbl = if self.key_analyzing {
                    "Анализ тональности..."
                } else {
                    "Тональность + BPM"
                };
                if ui
                    .add_enabled(
                        !self.key_analyzing && self.audio.music_path.is_some(),
                        egui::Button::new(k_lbl),
                    )
                    .clicked()
                {
                    if let Some(ref mp) = self.audio.music_path {
                        self.key_analyzing = true;
                        let s = mp.clone();
                        let pend = Arc::clone(&self.key_pending);
                        let ctx_c = ctx.clone();
                        std::thread::spawn(move || {
                            let res = detect_music_key_and_bpm(&s);
                            if let Ok(mut g) = pend.lock() {
                                *g = Some(res);
                            }
                            ctx_c.request_repaint();
                        });
                    }
                }
                if ui
                    .add_enabled(self.project.is_some(), egui::Button::new("Авто-Foley в тон"))
                    .on_hover_text("Автоматически расставит удары и райзеры по битам в тон трека")
                    .clicked()
                {
                    if let Some(ref meta) = self.project {
                        let clip = self.active_or_first_clip(meta);
                        let auto = generate_auto_foley_markers(
                            clip.start,
                            clip.end,
                            !self.effects.banner_text.trim().is_empty(),
                            &self.music_beats,
                            &self.waveform_peaks,
                            meta.duration,
                        );
                        let n = auto.len();
                        self.audio.sfx_markers.extend(auto);
                        self.show_toast(format!("Добавлено {n} умных SFX маркеров"), false);
                    }
                }
            });
            if !self.audio.tuned_sfx_key_label.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Синтезатор в тоне: {} ({:.1} Hz)",
                        self.audio.tuned_sfx_key_label, self.audio.tuned_sfx_root_hz
                    ))
                    .size(11.5)
                    .color(STATUS_GREEN),
                );
            }
        });

        collapsible_card(ui, "jumpcut", "JUMP-CUT (ВЫРЕЗКА ТИШИНЫ)", false, |ui| {
            ui.checkbox(&mut self.silence.enabled, "Вырезать паузы автоматически");
            ui.add_space(4.0);
            pro_slider_f32(ui, "Порог тишины", &mut self.silence.threshold_db, -55.0..=-18.0, " dB", 0);
            pro_slider_f32(ui, "Мин. длина паузы", &mut self.silence.min_duration, 0.2..=1.5, " с", 2);
        });

        collapsible_card(ui, "sfx_lib", "ОФЛАЙН SFX БИБЛИОТЕКА", false, |ui| {
            ui.label(RichText::new("Клик — прослушать и поставить на текущую секунду").size(11.0).color(TEXT_MUTED));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for &(id, label) in SFX_CATALOG {
                    if ui.small_button(label).clicked() {
                        play_sfx_preview(id, self.audio.tuned_sfx_root_hz, self.audio.tuned_sfx_bpm);
                        self.audio.sfx_markers.push(SfxMarker {
                            id: format!("sfx_{}", self.audio.sfx_markers.len() + 1),
                            name: id.to_string(),
                            time: self.player.current_time,
                            volume: 0.75,
                        });
                    }
                }
            });
            let mut rem = None;
            for (i, m) in self.audio.sfx_markers.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} @ {:.1}s", m.name.to_uppercase(), m.time)).monospace().size(11.0));
                    if ghost_button(ui, "✕").clicked() {
                        rem = Some(i);
                    }
                });
            }
            if let Some(i) = rem {
                self.audio.sfx_markers.remove(i);
            }
        });
    }

    fn ui_tab_hook(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        section_card(ui, "ОФЛАЙН АУДИТ ПЕРВЫХ 5 СЕК", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Оценка удержания (0–100)").size(12.5).color(TEXT_PRIMARY));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!self.hook_analyzing, egui::Button::new(if self.hook_analyzing { "Анализ..." } else { "Анализировать" })).clicked() {
                        if let (Some(ref meta), Some(aidx)) = (&self.project, self.active_clip_idx) {
                            if let Some(c) = self.clips.get(aidx) {
                                self.hook_analyzing = true;
                                let p = meta.path.clone();
                                let cs = c.start;
                                let ce = c.end;
                                let btxt = self.effects.banner_text.clone();
                                let pending = Arc::clone(&self.hook_pending);
                                let ctx_c = ctx.clone();
                                std::thread::spawn(move || {
                                    let rep = analyze_hook_native(&p, cs, ce, &btxt);
                                    if let Ok(mut g) = pending.lock() {
                                        *g = Some(rep);
                                    }
                                    ctx_c.request_repaint();
                                });
                            }
                        }
                    }
                });
            });
            ui.add_space(8.0);
            if let Some(rep) = self.hook_report.clone() {
                let score_col = if rep.total_score >= 80 {
                    STATUS_GREEN
                } else if rep.total_score >= 60 {
                    STATUS_AMBER
                } else {
                    STATUS_RED
                };
                ui.label(
                    RichText::new(format!("Hook Score: {} / 100", rep.total_score))
                        .size(20.0)
                        .strong()
                        .color(score_col),
                );
                ui.label(
                    RichText::new(format!(
                        "Аудио: {}  •  Визуал: {}  •  Текст: {}  •  Пауза: {:.1}с",
                        rep.audio_score, rep.visual_score, rep.speech_score, rep.leading_silence_sec
                    ))
                    .size(11.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(8.0);
                for s in rep.suggestions {
                    egui::Frame::none()
                        .fill(BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(RADIUS_CTRL))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&s.title).size(12.0));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Применить").clicked() {
                                        match s.action_kind {
                                            "trim_start" => {
                                                if let Some(aidx) = self.active_clip_idx {
                                                    if let Some(c) = self.clips.get_mut(aidx) {
                                                        c.start = s.value.clamp(0.0, c.end - 0.5);
                                                        if let Some(ref meta) = self.project {
                                                            self.player.seek_single_frame(meta, c.start, ctx);
                                                        }
                                                    }
                                                }
                                            }
                                            "add_banner" => {
                                                self.effects.banner_text = "ЭТО МЕНЯЕТ ВСЁ".to_string();
                                            }
                                            "smart_zoom" => {
                                                self.effects.smart_zoom = true;
                                            }
                                            _ => {}
                                        }
                                        self.show_toast("Рекомендация применена", false);
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            } else {
                ui.label(
                    RichText::new("Выберите клип и нажмите «Анализировать».")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            }
        });
    }

    fn ui_tab_pro_ai(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let is_rendering = self.render_state.lock().map(|s| s.running).unwrap_or(false);

        section_card(ui, "EDIT DNA — КЛОНИРОВАНИЕ СТИЛЯ", |ui| {
            ui.label(
                RichText::new("Выберите любой референс — движок снимет ритм склеек, цвет и звук 100% офлайн.")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
            ui.add_space(6.0);
            if ui
                .add_enabled(!self.dna_analyzing, egui::Button::new(if self.dna_analyzing { "Анализ ДНК..." } else { "Снять ДНК с референса..." }))
                .clicked()
            {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Видео", &["mp4", "mov", "mkv", "webm", "avi"])
                    .pick_file()
                {
                    self.dna_analyzing = true;
                    let s = p.to_string_lossy().to_string();
                    let pend = Arc::clone(&self.dna_pending);
                    let ctx_c = ctx.clone();
                    std::thread::spawn(move || {
                        let res = analyze_edit_dna(&s);
                        if let Ok(mut g) = pend.lock() {
                            *g = Some(res);
                        }
                        ctx_c.request_repaint();
                    });
                }
            }
            if let Some(dna) = self.edit_dna.clone() {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Референс: {}", dna.source_name)).strong().size(12.0).color(TEXT_PRIMARY));
                ui.label(
                    RichText::new(format!(
                        "Темп: {:.1}с/кадр • {:.0} склеек/мин • ~{:.0} BPM • Плотность речи: {:.0}%",
                        dna.avg_shot_len_sec,
                        dna.cuts_per_min,
                        dna.estimated_bpm,
                        dna.speech_density * 100.0
                    ))
                    .size(11.5)
                    .color(TEXT_SECONDARY),
                );
                ui.checkbox(&mut self.dna_match_rhythm, "Также подстроить длину сцен под темп референса");
                ui.add_space(4.0);
                if accent_cta_button(ui, "Применить ДНК", true).clicked() {
                    apply_edit_dna(
                        &dna,
                        &mut self.effects,
                        &mut self.audio,
                        &mut self.silence,
                        &mut self.trailer,
                        &mut self.clips,
                        self.dna_match_rhythm,
                    );
                    self.show_toast(format!("Edit DNA «{}» применён", dna.source_name), false);
                }
            }
        });

        section_card(ui, "ХУК-МАТРИЦА (A/B ФАБРИКА)", |ui| {
            ui.label(
                RichText::new("Создайте N версий клипа с разными хуками и авто-уникализацией за один запуск.")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
            ui.add_space(6.0);
            ui.checkbox(&mut self.hook_matrix.micro_uniquify, "Микро-уникализация (хеш, тон, скорость +0.5%)");
            ui.add_space(4.0);

            let mut rem_v = None;
            for (i, v) in self.hook_matrix.variants.iter_mut().enumerate() {
                egui::Frame::none()
                    .fill(BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(RADIUS_CTRL))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&v.label).strong().size(11.5));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ghost_button(ui, "✕").clicked() {
                                    rem_v = Some(i);
                                }
                            });
                        });
                        ui.text_edit_singleline(&mut v.banner_text);
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(("hv_vfx", i))
                                .selected_text(v.hook_vfx.label())
                                .width(130.0)
                                .show_ui(ui, |ui| {
                                    for hv in [HookVfx::None, HookVfx::CameraShake, HookVfx::WhiteFlash, HookVfx::GlitchRgb, HookVfx::ZoomBlur] {
                                        ui.selectable_value(&mut v.hook_vfx, hv.clone(), hv.label());
                                    }
                                });
                            egui::ComboBox::from_id_salt(("hv_bs", i))
                                .selected_text(v.banner_style.label())
                                .width(130.0)
                                .show_ui(ui, |ui| {
                                    for bs in [BannerStyle::YellowBox, BannerStyle::WhiteBox, BannerStyle::RedBox, BannerStyle::CinemaGlass, BannerStyle::NeonGlow] {
                                        ui.selectable_value(&mut v.banner_style, bs.clone(), bs.label());
                                    }
                                });
                        });
                    });
                ui.add_space(4.0);
            }
            if let Some(i) = rem_v {
                self.hook_matrix.variants.remove(i);
            }
            ui.horizontal(|ui| {
                if secondary_button(ui, "+ Вариант").clicked() {
                    let next_n = self.hook_matrix.variants.len() + 1;
                    self.hook_matrix.variants.push(HookVariant {
                        label: format!("Вариант #{next_n}"),
                        banner_text: "НОВЫЙ ХУК".to_string(),
                        hook_vfx: HookVfx::ZoomBlur,
                        banner_style: BannerStyle::YellowBox,
                    });
                }
                if accent_cta_button(
                    ui,
                    "Рендер A/B пакета",
                    self.project.is_some() && !is_rendering && !self.hook_matrix.variants.is_empty(),
                )
                .clicked()
                {
                    self.start_hook_matrix(ctx);
                }
            });
        });

        section_card(ui, "1-ПРОХОД ПАКЕТ ПУБЛИКАЦИИ", |ui| {
            ui.label(
                RichText::new("Исходник декодируется 1 раз: сразу все форматы + 3 лучшие обложки PNG.")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
            ui.add_space(4.0);
            egui::Grid::new("pack_opts_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                ui.checkbox(&mut self.publish_pack.export_9x16, "9:16 Shorts/TikTok");
                ui.checkbox(&mut self.publish_pack.export_16x9, "16:9 YouTube");
                ui.end_row();
                ui.checkbox(&mut self.publish_pack.export_1x1, "1:1 Telegram/Пост");
                ui.checkbox(&mut self.publish_pack.export_thumbnails, "3 обложки PNG");
                ui.end_row();
            });
            ui.checkbox(&mut self.publish_pack.burn_banner_on_thumbs, "Наносить заголовок на обложки PNG");
            ui.add_space(6.0);
            if accent_cta_button(ui, "Экспорт пакета", self.project.is_some() && !is_rendering).clicked() {
                self.start_publish_pack(ctx);
            }
        });

        section_card(ui, "ЗАШИФРОВАННЫЕ ПАКИ .MRZPACK", |ui| {
            ui.horizontal(|ui| {
                if secondary_button(ui, "Открыть Пакеты...").clicked() {
                    self.show_presets = true;
                }
                if ghost_button(ui, "Охотник откатов").clicked() {
                    self.show_hunter = true;
                }
            });
        });
    }
}

fn presets_file_path() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("ShortCutStudio");
    let _ = std::fs::create_dir_all(&base);
    base.join("presets.json")
}

fn load_user_presets() -> Vec<UserPreset> {
    let p = presets_file_path();
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_user_presets(presets: &[UserPreset]) {
    let p = presets_file_path();
    if let Ok(json) = serde_json::to_string_pretty(presets) {
        let _ = std::fs::write(p, json);
    }
}

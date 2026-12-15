use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use crate::audio_sfx::{ensure_sfx_file, ensure_tuned_sfx_file};
use crate::ffmpeg::{
    background_cmd, compute_kept_segments, detect_music_beats, detect_silences, find_ffmpeg,
    nvenc_available, output_dir, probe_video, work_dir,
};
use crate::models::{
    AspectRatio, AudioPreset, AudioSettings, CapcutFilter, ClipItem, CompressorMode, CropMode,
    CropSettings, EffectsSettings, HookMatrixSettings, HookVfx, LumetriPreset, ProjectMeta,
    PublishPackOptions, ReactionShot, SilenceSettings, SpeedRampMode, SubtitleStyle,
    SubtitleWord, TrailerSettings,
};
use crate::publish_pack::{render_hook_matrix, render_publish_pack};
use crate::subtitles::{generate_banner_ass, generate_subtitles_ass, generate_title_card_ass};

#[derive(Clone, Default)]
pub struct RenderControl {
    pub cancel_flag: Arc<AtomicBool>,
    pub active_child: Arc<Mutex<Option<Child>>>,
    pub ctx: Option<egui::Context>,
}

impl RenderControl {
    pub fn new(ctx: Option<egui::Context>) -> Self {
        Self {
            cancel_flag: Arc::new(AtomicBool::new(false)),
            active_child: Arc::new(Mutex::new(None)),
            ctx,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        if let Ok(mut g) = self.active_child.try_lock() {
            if let Some(ref mut ch) = *g {
                let _ = ch.kill();
            }
        }
        if let Some(ref c) = self.ctx {
            c.request_repaint();
        }
    }
}

pub(crate) fn run_ffmpeg_with_progress(
    ffmpeg: &Path,
    args: &[String],
    cwd: &Path,
    expected_out: &Path,
    total_dur: f64,
    pct_base: f32,
    pct_span: f32,
    label_prefix: &str,
    ctrl: &RenderControl,
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<(), String> {
    if ctrl.is_cancelled() {
        return Err("Экспорт отменён пользователем".to_string());
    }

    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("Ошибка запуска FFmpeg: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    if let Ok(mut g) = ctrl.active_child.lock() {
        *g = Some(child);
    }
    if ctrl.is_cancelled() {
        ctrl.cancel();
    }

    // Drain stderr completely on a dedicated thread so >4KB stderr never deadlocks Windows pipes
    let stderr_handle = std::thread::spawn(move || -> String {
        let mut tail = VecDeque::<u8>::with_capacity(16384);
        if let Some(mut se) = stderr {
            let mut buf = [0u8; 4096];
            while let Ok(n) = se.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for &b in &buf[..n] {
                    if tail.len() >= 16384 {
                        tail.pop_front();
                    }
                    tail.push_back(b);
                }
            }
        }
        let bytes: Vec<u8> = tail.into_iter().collect();
        String::from_utf8_lossy(&bytes).to_string()
    });

    if let Some(so) = stdout {
        for line in BufReader::new(so).lines().map_while(Result::ok) {
            if ctrl.is_cancelled() {
                ctrl.cancel();
                break;
            }
            if let Some(rest) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = rest.trim().parse::<u64>() {
                    let done = us as f64 / 1_000_000.0;
                    let pct = (pct_base + ((done / total_dur.max(0.2)) as f32) * pct_span)
                        .clamp(pct_base, pct_base + pct_span);
                    on_progress(pct, &format!("{label_prefix} ({pct:.0}%)"));
                }
            }
        }
    }

    let status_ok = if let Ok(mut g) = ctrl.active_child.lock() {
        if let Some(mut ch) = g.take() {
            if ctrl.is_cancelled() {
                let _ = ch.kill();
            }
            ch.wait().map(|s| s.success()).unwrap_or(false)
        } else {
            false
        }
    } else {
        false
    };

    let err_tail = stderr_handle.join().unwrap_or_default();
    if ctrl.is_cancelled() {
        return Err("Экспорт отменён пользователем".to_string());
    }
    if !status_ok || !expected_out.is_file() {
        let short_tail: String = err_tail.chars().rev().take(900).collect::<String>().chars().rev().collect();
        return Err(format!("FFmpeg ошибка: {short_tail}"));
    }
    Ok(())
}

#[derive(Clone)]
pub struct RenderJobState {
    pub running: bool,
    pub progress: f32,
    pub message: String,
    pub outputs: Vec<String>,
    pub error: Option<String>,
}

impl Default for RenderJobState {
    fn default() -> Self {
        Self {
            running: false,
            progress: 0.0,
            message: String::new(),
            outputs: Vec::new(),
            error: None,
        }
    }
}

#[derive(Clone)]
pub struct RenderConfig {
    pub project: ProjectMeta,
    pub clips: Vec<ClipItem>,
    pub crop: CropSettings,
    pub effects: EffectsSettings,
    pub audio: AudioSettings,
    pub silence: SilenceSettings,
    pub trailer: TrailerSettings,
    pub subtitles: SubtitleStyle,
    pub words: Vec<SubtitleWord>,
    pub metadata_comment: Option<String>,
}

pub(crate) fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "clip".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn build_voice_mastering_filters(audio: &AudioSettings) -> Vec<String> {
    let mut filters = Vec::new();
    let (p_bass, p_mid, p_pres, p_deess, p_comp) = match audio.audio_preset {
        AudioPreset::Custom => (0.0, 0.0, 0.0, 0.0, CompressorMode::Soft),
        AudioPreset::PodcastWarm => (2.5, -2.0, 2.5, 0.35, CompressorMode::Broadcast),
        AudioPreset::YoutubeClear => (0.5, -1.5, 3.0, 0.30, CompressorMode::Punchy),
        AudioPreset::GamingStream => (0.0, -1.0, 2.0, 0.40, CompressorMode::Broadcast),
        AudioPreset::CinemaTrailer => (3.5, -1.5, 2.5, 0.20, CompressorMode::Punchy),
    };

    if audio.highpass_80 || audio.audio_preset != AudioPreset::Custom {
        filters.push("highpass=f=80".to_string());
    }

    if audio.noise_gate_enabled {
        let lin = 10.0_f32.powf(audio.noise_gate_db / 20.0).clamp(0.0005, 0.2);
        filters.push(format!("agate=threshold={lin:.5}:ratio=3:attack=15:release=140"));
    }

    if audio.denoise {
        filters.push("afftdn=nf=-25".to_string());
    }

    let mult = if audio.audio_preset == AudioPreset::Custom { 0.0 } else { 0.6 };
    let bass = (audio.eq_bass_db + p_bass * mult).clamp(-10.0, 10.0);
    let mid = (audio.eq_mid_db + p_mid * mult).clamp(-10.0, 10.0);
    let pres = (audio.eq_presence_db + p_pres * mult).clamp(-10.0, 10.0);

    if bass.abs() > 0.2 {
        filters.push(format!("equalizer=f=110:t=q:w=1.2:g={bass:.2}"));
    }
    if mid.abs() > 0.2 {
        filters.push(format!("equalizer=f=350:t=q:w=1.4:g={mid:.2}"));
    }
    if pres.abs() > 0.2 {
        filters.push(format!("equalizer=f=3500:t=q:w=1.2:g={pres:.2}"));
    }
    if pres > 1.2 {
        filters.push(format!("equalizer=f=10000:t=q:w=1.0:g={:.2}", (pres * 0.45).min(3.0)));
    }

    let deess = if audio.audio_preset != AudioPreset::Custom {
        audio.deesser_amount.max(p_deess * 0.8)
    } else {
        audio.deesser_amount
    };
    if deess > 0.05 {
        filters.push(format!("equalizer=f=6800:t=q:w=2.0:g={:.2}", -deess * 7.5));
    }

    let comp = if audio.compressor_mode == CompressorMode::Off {
        CompressorMode::Off
    } else if audio.audio_preset != AudioPreset::Custom && audio.compressor_mode == CompressorMode::Soft {
        p_comp
    } else {
        audio.compressor_mode.clone()
    };

    match comp {
        CompressorMode::Broadcast => filters.push("acompressor=threshold=-22dB:ratio=4.5:attack=8:release=90:makeup=3".to_string()),
        CompressorMode::Punchy => filters.push("acompressor=threshold=-19dB:ratio=3.5:attack=10:release=110:makeup=2.2".to_string()),
        CompressorMode::Soft => filters.push("acompressor=threshold=-16dB:ratio=2.4:attack=14:release=140:makeup=1.5".to_string()),
        CompressorMode::Off => {}
    }

    if audio.warmth > 0.1 {
        filters.push("asoftclip=type=tanh".to_string());
    }

    filters
}

pub(crate) fn build_limiter_filter(audio: &AudioSettings) -> Option<String> {
    if !audio.limiter_enabled {
        return None;
    }
    let lim_lin = 10.0_f32.powf(audio.limiter_ceiling_db / 20.0).clamp(0.35, 0.99);
    let rel = audio.limiter_release_ms.clamp(10, 300);
    Some(format!("alimiter=limit={lim_lin:.4}:attack=5:release={rel}:level=false"))
}

pub(crate) fn build_lumetri_filters(fx: &EffectsSettings, clip_work: &Path) -> Vec<String> {
    let (pe, pc, ps, pt, psh, pv): (f32, f32, f32, f32, f32, f32) = match fx.lumetri.preset {
        LumetriPreset::None => (0.0, 1.0, 1.0, 0.0, 0.0, 0.0),
        LumetriPreset::CrispClean => (0.02, 1.06, 1.08, 0.0, 0.25, 0.0),
        LumetriPreset::MoodyDark => (-0.03, 1.14, 0.90, -0.04, 0.15, 0.16),
        LumetriPreset::TealOrange => (0.0, 1.08, 1.14, 0.05, 0.15, 0.08),
        LumetriPreset::WarmFilm => (0.02, 1.05, 1.12, 0.08, 0.10, 0.05),
    };
    let exp = (pe + fx.lumetri.exposure).clamp(-0.35, 0.35);
    let con = (pc * fx.lumetri.contrast).clamp(0.65, 1.55);
    let sat = (ps * fx.lumetri.saturation).clamp(0.0, 2.0);
    let temp = (pt + fx.lumetri.temperature).clamp(-0.25, 0.25);
    let sharp = psh.max(fx.lumetri.sharpness).clamp(0.0, 1.0);
    let vig = pv.max(fx.lumetri.vignette_strength).clamp(0.0, 0.5);

    let mut out = Vec::new();
    if exp.abs() > 0.005 || (con - 1.0).abs() > 0.01 || (sat - 1.0).abs() > 0.01 {
        out.push(format!("eq=brightness={exp:.3}:contrast={con:.3}:saturation={sat:.3}"));
    }
    if temp.abs() > 0.005 {
        out.push(format!(
            "colorbalance=rs={temp:.3}:bs={:.3}:rh={:.3}:bh={:.3}",
            -temp,
            temp * 0.7,
            -temp * 0.7
        ));
    }
    if sharp > 0.02 {
        out.push(format!("cas=strength={sharp:.2}"));
    }
    if vig > 0.02 {
        out.push(format!("vignette={:.3}", 0.12 + vig * 0.5));
    }
    if let Some(ref lp) = fx.lumetri.lut_path {
        let p = Path::new(lp);
        if p.is_file() {
            let local_lut = clip_work.join("lut.cube");
            if std::fs::copy(p, &local_lut).is_ok() {
                out.push("lut3d=file=lut.cube".to_string());
            }
        }
    }
    out
}

fn compute_speed_ramp(base_dur: f64, mode: &SpeedRampMode, base_speed: f32) -> Vec<(f64, f64, f32)> {
    if *mode == SpeedRampMode::None || base_dur < 2.0 {
        return Vec::new();
    }
    match mode {
        SpeedRampMode::FastIn => {
            let c1 = (base_dur * 0.35).min(1.5);
            vec![(0.0, c1, 1.75), (c1, base_dur, base_speed)]
        }
        SpeedRampMode::HeroSlowmo => {
            let c1 = base_dur * 0.33;
            let c2 = base_dur * 0.68;
            vec![(0.0, c1, base_speed), (c1, c2, 0.6), (c2, base_dur, base_speed)]
        }
        SpeedRampMode::RampOut => {
            let c1 = base_dur * 0.65;
            vec![(0.0, c1, base_speed), (c1, base_dur, 1.75)]
        }
        SpeedRampMode::None => Vec::new(),
    }
}

fn remap_ramp_time(t: f64, segs: &[(f64, f64, f32)]) -> f64 {
    let mut out = 0.0;
    for &(s, e, spd) in segs {
        if t <= s {
            break;
        }
        if t >= e {
            out += (e - s) / spd as f64;
        } else {
            out += (t - s) / spd as f64;
            break;
        }
    }
    (out * 1000.0).round() / 1000.0
}

pub fn render_clip_internal(
    job_id: &str,
    clip_idx: usize,
    clip: &ClipItem,
    cfg: &RenderConfig,
    output_override: Option<&Path>,
    skip_music: bool,
    skip_fades: bool,
    ctrl: Option<&RenderControl>,
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<(String, f64), String> {
    let ffmpeg = find_ffmpeg()?;
    let clip_work = work_dir().join(job_id).join(format!("clip_{clip_idx}"));
    std::fs::create_dir_all(&clip_work).map_err(|e| e.to_string())?;

    let (base_w, base_h, out_w, out_h) = cfg.crop.aspect_ratio.dims(cfg.crop.upscale_4k);
    let clip_start = clip.start.max(0.0);
    let clip_end = clip.end.min(cfg.project.duration);
    let clip_dur = (clip_end - clip_start).max(0.2);

    let mut kept_segments: Option<Vec<(f64, f64)>> = None;
    let mut out_duration = clip_dur;
    if cfg.silence.enabled && cfg.project.has_audio {
        on_progress(5.0, &format!("{}: поиск пауз...", clip.title));
        let sil = detect_silences(
            &cfg.project.path,
            clip_start,
            clip_end,
            cfg.silence.threshold_db,
            cfg.silence.min_duration,
        );
        let kept = compute_kept_segments(clip_dur, &sil);
        out_duration = kept.iter().map(|&(s, e)| e - s).sum::<f64>().max(0.2);
        kept_segments = Some(kept);
    }

    let speed = cfg.effects.speed.clamp(0.5, 2.0);
    let ramp_segs = compute_speed_ramp(out_duration, &cfg.effects.speed_ramp, speed);
    if !ramp_segs.is_empty() {
        out_duration = ramp_segs.iter().map(|&(s, e, sp)| (e - s) / sp as f64).sum::<f64>().max(0.2);
    } else if (speed - 1.0).abs() > 0.01 {
        out_duration = (out_duration / speed as f64).max(0.2);
    }

    let clip_words: Vec<SubtitleWord> = cfg
        .words
        .iter()
        .filter(|w| w.end > clip_start && w.start < clip_end)
        .map(|w| SubtitleWord {
            start: (w.start - clip_start).max(0.0),
            end: (w.end - clip_start).min(clip_dur),
            word: w.word.clone(),
        })
        .collect();
    let has_subs = cfg.subtitles.enabled && !clip_words.is_empty();
    if has_subs {
        generate_subtitles_ass(&clip_words, &cfg.subtitles, &clip_work.join("subs.ass"), base_w, base_h)?;
    }

    let has_banner = !cfg.effects.banner_text.trim().is_empty();
    if has_banner {
        generate_banner_ass(&cfg.effects, out_duration, &clip_work.join("banner.ass"), base_w, base_h)?;
    }

    let mut filter_parts: Vec<String> = Vec::new();
    let (v_label, a_label) = if let Some(ref kept) = kept_segments {
        if kept.len() > 1 {
            let mut ins = String::new();
            for (k, &(ks, ke)) in kept.iter().enumerate() {
                let sd = (ke - ks).max(0.02);
                filter_parts.push(format!("[0:v]trim=start={ks:.3}:end={ke:.3},setpts=PTS-STARTPTS[vseg{k}]"));
                if sd > 0.05 {
                    let fo = (sd - 0.015).max(0.01);
                    filter_parts.push(format!(
                        "[0:a]atrim=start={ks:.3}:end={ke:.3},asetpts=PTS-STARTPTS,afade=t=in:st=0:d=0.015,afade=t=out:st={fo:.3}:d=0.015[aseg{k}]"
                    ));
                } else {
                    filter_parts.push(format!("[0:a]atrim=start={ks:.3}:end={ke:.3},asetpts=PTS-STARTPTS[aseg{k}]"));
                }
                ins.push_str(&format!("[vseg{k}][aseg{k}]"));
            }
            filter_parts.push(format!("{ins}concat=n={}:v=1:a=1[vbase][abase]", kept.len()));
            ("[vbase]", "[abase]")
        } else {
            let (ks, ke) = kept[0];
            filter_parts.push(format!("[0:v]trim=start={ks:.3}:end={ke:.3},setpts=PTS-STARTPTS[vbase]"));
            filter_parts.push(format!("[0:a]atrim=start={ks:.3}:end={ke:.3},asetpts=PTS-STARTPTS[abase]"));
            ("[vbase]", "[abase]")
        }
    } else {
        ("[0:v]", if cfg.project.has_audio { "[0:a]" } else { "" })
    };

    let x_ratio = (cfg.crop.x_offset + 1.0) * 0.5;
    let y_ratio = (cfg.crop.y_offset + 1.0) * 0.5;
    let zoom = cfg.crop.zoom.max(1.0);
    let safe_4k_cas = (cfg.crop.upscale_sharpness * 0.45 * 100.0).round() / 100.0;
    let mode = if cfg.crop.aspect_ratio != AspectRatio::Vertical9x16 && cfg.crop.mode == CropMode::StreamerLayout {
        CropMode::Center
    } else {
        cfg.crop.mode.clone()
    };

    match mode {
        CropMode::BlurBg => {
            filter_parts.push(format!("{v_label}split=2[vbg_src][vfg_src]"));
            filter_parts.push(format!(
                "[vbg_src]scale={base_w}:{base_h}:force_original_aspect_ratio=increase,crop={base_w}:{base_h},boxblur=30:6,eq=brightness=-0.11:saturation=1.12,gradfun=strength=1.5:radius=16[vbg]"
            ));
            let fg_sharp = if cfg.crop.upscale_4k && safe_4k_cas > 0.02 {
                format!(",cas=strength={safe_4k_cas:.2}")
            } else if cfg.effects.sharpen {
                ",cas=strength=0.30".to_string()
            } else {
                String::new()
            };
            if cfg.effects.blur_frame_border {
                filter_parts.push(format!(
                    "[vfg_src]scale={}:{}:force_original_aspect_ratio=decrease{fg_sharp},pad=iw+8:ih+8:4:4:color=white@0.22[vfg]",
                    base_w - 36,
                    base_h - 40
                ));
            } else {
                filter_parts.push(format!(
                    "[vfg_src]scale={base_w}:{base_h}:force_original_aspect_ratio=decrease{fg_sharp}[vfg]"
                ));
            }
            filter_parts.push("[vbg][vfg]overlay=(W-w)/2:(H-h)/2[vframed]".to_string());
        }
        CropMode::FitBlack => {
            filter_parts.push(format!(
                "{v_label}scale={base_w}:{base_h}:force_original_aspect_ratio=decrease,pad={base_w}:{base_h}:(ow-iw)/2:(oh-ih)/2:black[vframed]"
            ));
        }
        CropMode::SplitTop => {
            let hh = base_h / 2;
            filter_parts.push(format!("{v_label}split=2[vtop_src][vbot_src]"));
            filter_parts.push(format!(
                "[vtop_src]scale={base_w}:{hh}:force_original_aspect_ratio=increase,crop={base_w}:{hh}:x='(iw-{base_w})*{x_ratio:.4}':y='(ih-{hh})*{y_ratio:.4}'[vtop]"
            ));
            filter_parts.push(format!(
                "[vbot_src]scale={base_w}:{hh}:force_original_aspect_ratio=decrease,pad={base_w}:{hh}:(ow-iw)/2:(oh-ih)/2:black[vbot]"
            ));
            filter_parts.push("[vtop][vbot]vstack=inputs=2[vframed]".to_string());
        }
        CropMode::StreamerLayout => {
            let st = &cfg.crop.streamer;
            let sw = cfg.project.width as f32;
            let sh = cfg.project.height as f32;
            let box_px = |rx: f32, ry: f32, rw: f32, rh: f32| -> (i32, i32, i32, i32) {
                let x = ((rx.clamp(0.0, 0.95) * sw / 2.0).round() as i32 * 2).clamp(0, cfg.project.width as i32 - 4);
                let y = ((ry.clamp(0.0, 0.95) * sh / 2.0).round() as i32 * 2).clamp(0, cfg.project.height as i32 - 4);
                let w = ((rw.clamp(0.05, 1.0 - rx) * sw / 2.0).round() as i32 * 2).clamp(4, cfg.project.width as i32 - x);
                let h = ((rh.clamp(0.05, 1.0 - ry) * sh / 2.0).round() as i32 * 2).clamp(4, cfg.project.height as i32 - y);
                (x, y, w, h)
            };
            let (wx, wy, ww, wh) = box_px(st.webcam_rect.x, st.webcam_rect.y, st.webcam_rect.w, st.webcam_rect.h);
            let (cx, cy, cw, ch) = box_px(st.content_rect.x, st.content_rect.y, st.content_rect.w, st.content_rect.h);
            let top_h = (((1920.0 * st.split_ratio) / 2.0).round() as u32 * 2).clamp(320, 1280);
            let bot_h = 1920 - top_h;

            let use_cues = st.smart_switch
                && (st.camera_cues.len() > 1
                    || st
                        .camera_cues
                        .first()
                        .map(|c| c.shot != ReactionShot::Split)
                        .unwrap_or(false));

            if !use_cues {
                filter_parts.push(format!("{v_label}split=2[vw_src][vc_src]"));
                filter_parts.push(format!(
                    "[vw_src]crop={ww}:{wh}:{wx}:{wy},scale=1080:{top_h}:force_original_aspect_ratio=increase,crop=1080:{top_h}[vtop_cam]"
                ));
                filter_parts.push(format!(
                    "[vc_src]crop={cw}:{ch}:{cx}:{cy},scale=1080:{bot_h}:force_original_aspect_ratio=increase,crop=1080:{bot_h}[vbot_vid]"
                ));
                filter_parts.push("[vtop_cam][vbot_vid]vstack=inputs=2[vframed]".to_string());
            } else {
                let src_dur = kept_segments
                    .as_ref()
                    .map(|k| k.iter().map(|&(s, e)| e - s).sum::<f64>())
                    .unwrap_or(clip_dur)
                    .max(0.4);
                let mut cues = st.camera_cues.clone();
                for c in &mut cues {
                    c.start = c.start.clamp(0.0, src_dur);
                    c.end = c.end.clamp(0.0, src_dur);
                }
                cues.retain(|c| c.end - c.start >= 0.25);
                if cues.is_empty() {
                    cues.push(crate::models::CameraCue {
                        start: 0.0,
                        end: src_dur,
                        shot: ReactionShot::Split,
                    });
                }
                cues[0].start = 0.0;
                if let Some(last) = cues.last_mut() {
                    last.end = src_dur;
                }

                let min_cue = cues.iter().map(|c| c.end - c.start).fold(src_dur, f64::min);
                let trans_d = if !st.transition_cut && cues.len() > 1 {
                    (st.transition_duration as f64).min(min_cue * 0.35).max(0.0)
                } else {
                    0.0
                };
                let pre_fps = if cfg.crop.upscale_4k { 60 } else { cfg.crop.fps.max(30) };

                if cues.len() == 1 {
                    match cues[0].shot {
                        ReactionShot::WebcamFocus => {
                            filter_parts.push(format!(
                                "{v_label}crop={ww}:{wh}:{wx}:{wy},scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920[vframed]"
                            ));
                        }
                        ReactionShot::GameplayFocus => {
                            filter_parts.push(format!(
                                "{v_label}crop={cw}:{ch}:{cx}:{cy},scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920[vframed]"
                            ));
                        }
                        ReactionShot::Split => {
                            filter_parts.push(format!("{v_label}split=2[vw_src][vc_src]"));
                            filter_parts.push(format!(
                                "[vw_src]crop={ww}:{wh}:{wx}:{wy},scale=1080:{top_h}:force_original_aspect_ratio=increase,crop=1080:{top_h}[vtop_cam]"
                            ));
                            filter_parts.push(format!(
                                "[vc_src]crop={cw}:{ch}:{cx}:{cy},scale=1080:{bot_h}:force_original_aspect_ratio=increase,crop=1080:{bot_h}[vbot_vid]"
                            ));
                            filter_parts.push("[vtop_cam][vbot_vid]vstack=inputs=2[vframed]".to_string());
                        }
                    }
                } else {
                    let splits: String = (0..cues.len()).map(|i| format!("[vcue_in{i}]")).collect();
                    filter_parts.push(format!("{v_label}split={}{splits}", cues.len()));
                    for (i, cue) in cues.iter().enumerate() {
                        let s = cue.start;
                        let e = if i + 1 < cues.len() && trans_d >= 0.08 {
                            (cue.end + trans_d).min(src_dur)
                        } else {
                            cue.end
                        };
                        filter_parts.push(format!(
                            "[vcue_in{i}]trim=start={s:.3}:end={e:.3},setpts=PTS-STARTPTS[vcue_trim{i}]"
                        ));
                        match cue.shot {
                            ReactionShot::WebcamFocus => {
                                filter_parts.push(format!(
                                    "[vcue_trim{i}]crop={ww}:{wh}:{wx}:{wy},scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,fps={pre_fps}:round=near,format=yuv420p[vcue_out{i}]"
                                ));
                            }
                            ReactionShot::GameplayFocus => {
                                filter_parts.push(format!(
                                    "[vcue_trim{i}]crop={cw}:{ch}:{cx}:{cy},scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,fps={pre_fps}:round=near,format=yuv420p[vcue_out{i}]"
                                ));
                            }
                            ReactionShot::Split => {
                                filter_parts.push(format!("[vcue_trim{i}]split=2[vw_{i}][vc_{i}]"));
                                filter_parts.push(format!(
                                    "[vw_{i}]crop={ww}:{wh}:{wx}:{wy},scale=1080:{top_h}:force_original_aspect_ratio=increase,crop=1080:{top_h}[vwt_{i}]"
                                ));
                                filter_parts.push(format!(
                                    "[vc_{i}]crop={cw}:{ch}:{cx}:{cy},scale=1080:{bot_h}:force_original_aspect_ratio=increase,crop=1080:{bot_h}[vcb_{i}]"
                                ));
                                filter_parts.push(format!(
                                    "[vwt_{i}][vcb_{i}]vstack=inputs=2,fps={pre_fps}:round=near,format=yuv420p[vcue_out{i}]"
                                ));
                            }
                        }
                    }

                    if trans_d >= 0.08 {
                        let mut prev = "[vcue_out0]".to_string();
                        for i in 1..cues.len() {
                            let off = cues[i].start.max(0.05);
                            let dst = if i + 1 == cues.len() {
                                "[vframed]".to_string()
                            } else {
                                format!("[vcx{i}]")
                            };
                            filter_parts.push(format!(
                                "{prev}[vcue_out{i}]xfade=transition=fade:duration={trans_d:.3}:offset={off:.3}{dst}"
                            ));
                            prev = dst;
                        }
                    } else {
                        let ins: String = (0..cues.len()).map(|i| format!("[vcue_out{i}]")).collect();
                        filter_parts.push(format!("{ins}concat=n={}:v=1:a=0[vframed]", cues.len()));
                    }
                }
            }
        }
        CropMode::Center | CropMode::ZoomPan => {
            let mut chain = format!(
                "{v_label}scale=w='if(gte(iw/ih,{base_w}/{base_h}),-2,{base_w})':h='if(gte(iw/ih,{base_w}/{base_h}),{base_h},-2)'"
            );
            if zoom > 1.01 {
                chain.push_str(&format!(",scale=w='trunc(iw*{zoom:.3}/2)*2':h='trunc(ih*{zoom:.3}/2)*2'"));
            }
            filter_parts.push(format!(
                "{chain},crop={base_w}:{base_h}:x='(iw-{base_w})*{x_ratio:.4}':y='(ih-{base_h})*{y_ratio:.4}'[vframed]"
            ));
        }
    }

    let mut v_cur = "[vframed]".to_string();
    if !ramp_segs.is_empty() {
        let splits: String = (0..ramp_segs.len()).map(|i| format!("[vr_in{i}]")).collect();
        filter_parts.push(format!("{v_cur}split={}{splits}", ramp_segs.len()));
        let mut r_outs = Vec::new();
        for (i, &(rs, re, rspd)) in ramp_segs.iter().enumerate() {
            filter_parts.push(format!("[vr_in{i}]trim=start={rs:.3}:end={re:.3},setpts=(PTS-STARTPTS)/{rspd:.4}[vr_out{i}]"));
            r_outs.push(format!("[vr_out{i}]"));
        }
        filter_parts.push(format!("{}concat=n={}:v=1:a=0[vramped]", r_outs.join(""), ramp_segs.len()));
        v_cur = "[vramped]".to_string();
    }

    let target_fps = if cfg.crop.upscale_4k { 60 } else { cfg.crop.fps.max(30) };
    let mut post = Vec::new();
    if cfg.crop.mirror {
        post.push("hflip".to_string());
    }
    if ramp_segs.is_empty() && (speed - 1.0).abs() > 0.01 {
        post.push(format!("setpts=PTS/{speed:.4}"));
    }
    if cfg.effects.optical_flow_slowmo && (speed < 0.95 || cfg.effects.speed_ramp == SpeedRampMode::HeroSlowmo) {
        post.push(format!("minterpolate=fps={target_fps}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1"));
    } else if target_fps == 60 && cfg.project.fps < 55.0 {
        post.push("framerate=fps=60:interp_start=0:interp_end=255:scene=8.2".to_string());
    } else {
        post.push(format!("fps={target_fps}:round=near"));
    }

    if cfg.effects.smart_zoom {
        post.push(format!(
            "scale=w='trunc(iw*(1+0.11*pow(sin(PI*mod(t,4.0)/4.0),2))/2)*2':h=-2:eval=frame,crop={base_w}:{base_h}:(iw-{base_w})/2:(ih-{base_h})/2"
        ));
    } else if cfg.effects.motion_zoom && mode != CropMode::BlurBg && mode != CropMode::StreamerLayout {
        let d_ex = out_duration.max(1.0);
        post.push(format!(
            "scale=w='trunc(iw*(1+0.055*min(1,t/{d_ex:.3}))/2)*2':h=-2:eval=frame,crop={base_w}:{base_h}:(iw-{base_w})/2:(ih-{base_h})/2"
        ));
    }
    if cfg.effects.color_grade {
        post.push("eq=contrast=1.05:brightness=0.02:gamma=1.05:saturation=1.14".to_string());
    }
    if !cfg.crop.upscale_4k && mode != CropMode::BlurBg && cfg.effects.sharpen && cfg.effects.lumetri.sharpness <= 0.02 {
        post.push("cas=strength=0.35".to_string());
    }
    if cfg.effects.vignette && cfg.effects.lumetri.vignette_strength <= 0.02 {
        post.push("vignette=PI/10".to_string());
    }
    post.extend(build_lumetri_filters(&cfg.effects, &clip_work));

    if !skip_fades && cfg.effects.fade_transitions && out_duration >= 0.7 && cfg.effects.hook_vfx != HookVfx::WhiteFlash {
        let fo = (out_duration - 0.24).max(0.25);
        post.push(format!("fade=t=in:st=0:d=0.22,fade=t=out:st={fo:.3}:d=0.24"));
    }
    match cfg.effects.hook_vfx {
        HookVfx::CameraShake => {
            let sw = ((base_w as f32 * 1.065 / 2.0).round() as u32) * 2;
            let sh = ((base_h as f32 * 1.065 / 2.0).round() as u32) * 2;
            post.push(format!("scale={sw}:{sh}:flags=bicubic"));
            post.push(format!("crop={base_w}:{base_h}:x='(iw-{base_w})/2+if(lt(t,0.45),18*sin(t*55),0)':y='(ih-{base_h})/2+if(lt(t,0.45),14*cos(t*48),0)'"));
        }
        HookVfx::WhiteFlash => post.push("fade=t=in:st=0:d=0.22:color=white".to_string()),
        HookVfx::GlitchRgb => post.push("chromashift=cbh=6:crh=-6:enable='lt(t,0.55)'".to_string()),
        HookVfx::ZoomBlur => post.push("boxblur=8:2:enable='lt(t,0.28)'".to_string()),
        HookVfx::None => {}
    }
    match cfg.effects.capcut_filter {
        CapcutFilter::WarmSunset => post.push("eq=contrast=1.06:saturation=1.22,colorbalance=rs=0.05:gs=0.01:bs=-0.04".to_string()),
        CapcutFilter::ColdIce => post.push("eq=contrast=1.08:saturation=0.92,colorbalance=rs=-0.04:gs=0.01:bs=0.06".to_string()),
        CapcutFilter::BwNoir => post.push("hue=s=0,eq=contrast=1.22:brightness=-0.02".to_string()),
        CapcutFilter::VhsRgb => post.push("eq=contrast=1.08:saturation=0.88,chromashift=cbh=4:crh=-4".to_string()),
        CapcutFilter::FilmGrain => post.push("noise=alls=9:allf=t+u".to_string()),
        CapcutFilter::None => {}
    }

    if cfg.effects.film_grain > 0.02 && cfg.effects.capcut_filter != CapcutFilter::FilmGrain {
        post.push(format!("noise=alls={}:allf=t+u", (2.0 + cfg.effects.film_grain * 16.0).round() as i32));
    }
    if cfg.effects.chromatic_aberration > 0.02 {
        let px = (cfg.effects.chromatic_aberration * 7.0).round().max(1.0) as i32;
        post.push(format!("chromashift=cbh={px}:crh=-{px}"));
    }

    if cfg.effects.bloom_strength > 0.02 {
        post.push("format=yuv420p".to_string());
        filter_parts.push(format!("{v_cur}{}[vpreb]", post.join(",")));
        post.clear();
        let sigma = 8.0 + cfg.effects.bloom_strength * 16.0;
        let op = 0.14 + cfg.effects.bloom_strength * 0.50;
        filter_parts.push("[vpreb]split=2[vb_orig][vb_hi]".to_string());
        filter_parts.push(format!("[vb_hi]lutyuv=y='if(gt(val,185),val,0)':u=128:v=128,gblur=sigma={sigma:.1}[vb_glow]"));
        filter_parts.push(format!("[vb_orig][vb_glow]blend=all_mode=screen:all_opacity={op:.2}[vbloom]"));
        v_cur = "[vbloom]".to_string();
    }

    if cfg.crop.upscale_4k {
        post.push(format!("scale={out_w}:{out_h}:flags=lanczos+accurate_rnd+full_chroma_int"));
        if mode != CropMode::BlurBg && safe_4k_cas > 0.02 {
            post.push(format!("cas=strength={safe_4k_cas:.2}"));
        }
    }
    if cfg.crop.aspect_ratio == AspectRatio::Cinema239 {
        post.push("drawbox=x=0:y=0:w=iw:h=trunc(ih*0.128):color=black@1:t=fill,drawbox=x=0:y=ih-trunc(ih*0.128):w=iw:h=trunc(ih*0.128):color=black@1:t=fill".to_string());
    }
    if has_subs {
        post.push("ass=subs.ass".to_string());
    }
    if has_banner {
        post.push("ass=banner.ass".to_string());
    }
    if cfg.effects.anti_compression {
        post.push("gradfun=strength=1.2:radius=16,noise=alls=3:allf=t+u,cas=strength=0.22".to_string());
    }
    post.push(format!("setpts=N/({target_fps}*TB)"));
    post.push("format=yuv420p".to_string());
    filter_parts.push(format!("{v_cur}{}[vout]", post.join(",")));

    // Pro Audio Mastering Chain
    let voice_vol = cfg.audio.voice_volume;
    let voice_muted = !cfg.project.has_audio || voice_vol <= 0.005;
    let mut voice_out = if voice_muted {
        filter_parts.push(format!("anullsrc=channel_layout=stereo:sample_rate=44100:d={out_duration:.3}[asilent]"));
        "[asilent]".to_string()
    } else {
        let mut cur_a = a_label.to_string();
        if kept_segments.is_some() {
            filter_parts.push(format!("{cur_a}asetpts=N/SR/TB[aclean]"));
            cur_a = "[aclean]".to_string();
        }
        if !ramp_segs.is_empty() {
            let splits: String = (0..ramp_segs.len()).map(|i| format!("[ar_in{i}]")).collect();
            filter_parts.push(format!("{cur_a}asplit={}{splits}", ramp_segs.len()));
            let mut ar = Vec::new();
            for (i, &(rs, re, rspd)) in ramp_segs.iter().enumerate() {
                filter_parts.push(format!("[ar_in{i}]atrim=start={rs:.3}:end={re:.3},asetpts=PTS-STARTPTS,atempo={rspd:.4}[ar_out{i}]"));
                ar.push(format!("[ar_out{i}]"));
            }
            filter_parts.push(format!("{}concat=n={}:v=0:a=1[aramped]", ar.join(""), ramp_segs.len()));
            cur_a = "[aramped]".to_string();
        } else if (speed - 1.0).abs() > 0.01 {
            filter_parts.push(format!("{cur_a}atempo={speed:.4}[aspeed]"));
            cur_a = "[aspeed]".to_string();
        }

        let master = build_voice_mastering_filters(&cfg.audio);
        if !master.is_empty() {
            filter_parts.push(format!("{cur_a}{}[aenh]", master.join(",")));
            cur_a = "[aenh]".to_string();
        }
        if (voice_vol - 1.0).abs() > 0.01 {
            filter_parts.push(format!("{cur_a}volume={voice_vol:.3}[avol]"));
            cur_a = "[avol]".to_string();
        }
        if cfg.audio.loudnorm {
            filter_parts.push(format!("{cur_a}loudnorm=I=-14:TP=-1.0:LRA=11,aresample=48000,asetpts=N/SR/TB[avoice]"));
            cur_a = "[avoice]".to_string();
        }
        if !skip_fades && cfg.effects.fade_transitions && out_duration >= 0.7 {
            let fo = (out_duration - 0.24).max(0.25);
            filter_parts.push(format!("{cur_a}afade=t=in:st=0:d=0.18,afade=t=out:st={fo:.3}:d=0.24[afaded]"));
            cur_a = "[afaded]".to_string();
        }
        cur_a
    };

    let music_path = if skip_music {
        None
    } else {
        cfg.audio.music_path.as_ref().map(PathBuf::from).filter(|p| p.is_file())
    };
    let mut next_in = 1_usize;
    let main_bus = if let Some(ref _mp) = music_path {
        let m_idx = next_in;
        next_in += 1;
        let mut mf = vec![format!("volume={:.3}", cfg.audio.music_volume)];
        if (cfg.audio.music_stereo_width - 1.0).abs() > 0.04 {
            mf.push(format!("extrastereo=m={:.2}", cfg.audio.music_stereo_width));
        }
        if cfg.audio.music_fade && out_duration >= 1.0 {
            let mfo = (out_duration - 0.45).max(0.3);
            mf.push(format!("afade=t=in:st=0:d=0.35,afade=t=out:st={mfo:.3}:d=0.45"));
        }
        filter_parts.push(format!("[{m_idx}:a]{}[amusic]", mf.join(",")));
        if cfg.audio.ducking && !voice_muted {
            filter_parts.push(format!(
                "{voice_out}asplit=2[av_m][av_sc];[amusic][av_sc]sidechaincompress=threshold=0.04:ratio=4:attack=25:release=250[aduck];[av_m][aduck]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amain]"
            ));
        } else {
            filter_parts.push(format!(
                "{voice_out}[amusic]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amain]"
            ));
        }
        "[amain]".to_string()
    } else {
        std::mem::take(&mut voice_out)
    };

    let mut active_sfx: Vec<(PathBuf, f64, f32)> = Vec::new();
    for mk in &cfg.audio.sfx_markers {
        if mk.time >= clip_start - 0.05 && mk.time <= clip_end + 0.05 {
            let mut rel = (mk.time - clip_start).max(0.0);
            if !ramp_segs.is_empty() {
                rel = remap_ramp_time(rel, &ramp_segs);
            } else if (speed - 1.0).abs() > 0.01 {
                rel /= speed as f64;
            }
            let sfx_res = if cfg.audio.tuned_sfx_root_hz > 20.0 {
                ensure_tuned_sfx_file(&mk.name, cfg.audio.tuned_sfx_root_hz, cfg.audio.tuned_sfx_bpm.max(60.0))
            } else {
                ensure_sfx_file(&mk.name)
            };
            if let Ok(wav) = sfx_res {
                active_sfx.push((wav, rel.min(out_duration), mk.volume));
            }
        }
    }

    let lim = if skip_music { None } else { build_limiter_filter(&cfg.audio) };
    if !active_sfx.is_empty() {
        let mut mix = vec![main_bus];
        for (k, (_, rt, vol)) in active_sfx.iter().enumerate() {
            let s_idx = next_in;
            next_in += 1;
            let dms = (rt * 1000.0).round().max(0.0) as u64;
            filter_parts.push(format!("[{s_idx}:a]aresample=48000,adelay={dms}:all=1,volume={vol:.2}[asfx{k}]"));
            mix.push(format!("[asfx{k}]"));
        }
        let lim_s = lim.map(|l| format!(",{l}")).unwrap_or_default();
        filter_parts.push(format!(
            "{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0{lim_s}[aout]",
            mix.join(""),
            mix.len()
        ));
    } else if let Some(l) = lim {
        filter_parts.push(format!("{main_bus}{l}[aout]"));
    } else {
        filter_parts.push(format!("{main_bus}acopy[aout]"));
    }

    let filter_graph = filter_parts.join(";");
    let _ = std::fs::write(clip_work.join("filter.txt"), &filter_graph);

    let use_nvenc = cfg.crop.upscale_4k && nvenc_available();
    let gop = target_fps * 2;
    let temp_out = clip_work.join("out.mp4");

    let local_ctrl;
    let effective_ctrl = match ctrl {
        Some(c) => c,
        None => {
            local_ctrl = RenderControl::default();
            &local_ctrl
        }
    };

    let run_encode = |nvenc: bool, prog_cb: &mut dyn FnMut(f32, &str)| -> Result<(), String> {
        let mut args = vec![
            "-y".to_string(),
            "-nostdin".to_string(),
            "-ss".to_string(),
            format!("{clip_start:.3}"),
            "-t".to_string(),
            format!("{clip_dur:.3}"),
            "-i".to_string(),
            cfg.project.path.clone(),
        ];
        if let Some(ref mp) = music_path {
            args.extend(["-stream_loop".into(), "-1".into(), "-i".into(), mp.to_string_lossy().to_string()]);
        }
        for (sw, _, _) in &active_sfx {
            args.extend(["-i".into(), sw.to_string_lossy().to_string()]);
        }
        args.extend([
            "-filter_complex".into(),
            filter_graph.clone(),
            "-map".into(),
            "[vout]".into(),
            "-map".into(),
            "[aout]".into(),
            "-fps_mode".into(),
            "cfr".into(),
            "-r".into(),
            target_fps.to_string(),
            "-video_track_timescale".into(),
            (target_fps * 1000).to_string(),
        ]);
        if nvenc {
            args.extend([
                "-c:v".into(), "h264_nvenc".into(), "-preset".into(), "p5".into(),
                "-cq".into(), "18".into(), "-b:v".into(), "18M".into(), "-maxrate".into(), "24M".into(),
            ]);
        } else {
            args.extend(["-c:v".into(), "libx264".into(), "-preset".into(), "fast".into(), "-crf".into(), if cfg.crop.upscale_4k { "17" } else { "20" }.into()]);
        }
        args.extend([
            "-g".into(), gop.to_string(), "-bf".into(), "2".into(),
            "-pix_fmt".into(), "yuv420p".into(),
            "-c:a".into(), "aac".into(), "-b:a".into(), if cfg.crop.upscale_4k { "256k" } else { "192k" }.into(),
        ]);
        if let Some(ref cmt) = cfg.metadata_comment {
            args.extend(["-metadata".into(), format!("comment={cmt}")]);
        }
        args.extend([
            "-movflags".into(), "+faststart".into(),
            "-progress".into(), "pipe:1".into(), "-nostats".into(), "out.mp4".into(),
        ]);

        run_ffmpeg_with_progress(
            &ffmpeg,
            &args,
            &clip_work,
            &temp_out,
            out_duration,
            20.0,
            78.0,
            &format!("{}: рендер", clip.title),
            effective_ctrl,
            prog_cb,
        )
    };

    if run_encode(use_nvenc, on_progress).is_err() && use_nvenc && !effective_ctrl.is_cancelled() {
        let _ = std::fs::remove_file(&temp_out);
        run_encode(false, on_progress)?;
    } else if effective_ctrl.is_cancelled() {
        return Err("Экспорт отменён пользователем".to_string());
    }

    let final_path = if let Some(ov) = output_override {
        if let Some(p) = ov.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        ov.to_path_buf()
    } else {
        output_dir().join(format!("{}_{clip_idx:02}_{}.mp4", &job_id[..6.min(job_id.len())], sanitize_name(&clip.title)))
    };
    std::fs::rename(&temp_out, &final_path)
        .or_else(|_| std::fs::copy(&temp_out, &final_path).map(|_| ()))
        .map_err(|e| format!("Не удалось сохранить выходной файл: {e}"))?;

    Ok((final_path.file_name().unwrap_or_default().to_string_lossy().to_string(), out_duration))
}

fn render_title_card_mp4(
    text: &str,
    duration: f64,
    out_path: &Path,
    base_w: u32,
    base_h: u32,
    out_w: u32,
    out_h: u32,
    fps: u32,
    font_name: &str,
) -> Result<(), String> {
    let ffmpeg = find_ffmpeg()?;
    let wdir = out_path.parent().unwrap_or_else(|| Path::new(".")).join(format!("{}_card", out_path.file_stem().unwrap_or_default().to_string_lossy()));
    std::fs::create_dir_all(&wdir).map_err(|e| e.to_string())?;
    generate_title_card_ass(text, duration, &wdir.join("title.ass"), base_w, base_h, font_name)?;
    let mut vf = Vec::new();
    if out_w != base_w || out_h != base_h {
        vf.push(format!("scale={out_w}:{out_h}:flags=lanczos"));
    }
    vf.push("ass=title.ass".to_string());
    vf.push("format=yuv420p".to_string());

    let fname = out_path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-y",
        "-nostdin",
        "-f", "lavfi", "-i", &format!("color=c=black:s={base_w}x{base_h}:r={fps}:d={duration:.3}"),
        "-f", "lavfi", "-i", &format!("anullsrc=channel_layout=stereo:sample_rate=48000:d={duration:.3}"),
        "-vf", &vf.join(","),
        "-c:v", "libx264", "-preset", "fast", "-crf", "17", "-pix_fmt", "yuv420p",
        "-fps_mode", "cfr", "-r", &fps.to_string(),
        "-c:a", "aac", "-b:a", "192k", "-shortest",
        &fname,
    ])
    .current_dir(&wdir)
    .stdout(Stdio::null())
    .stderr(Stdio::piped());

    let out = cmd.output().map_err(|e| e.to_string())?;
    let tmp = wdir.join(&fname);
    if !out.status.success() || !tmp.is_file() {
        return Err(format!("Ошибка title card: {}", String::from_utf8_lossy(&out.stderr)));
    }
    std::fs::rename(&tmp, out_path).or_else(|_| std::fs::copy(&tmp, out_path).map(|_| ())).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn render_trailer_internal(
    job_id: &str,
    clips: &[ClipItem],
    cfg: &RenderConfig,
    ctrl: Option<&RenderControl>,
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<String, String> {
    let ffmpeg = find_ffmpeg()?;
    let tdir = work_dir().join(job_id).join("trailer");
    std::fs::create_dir_all(&tdir).map_err(|e| e.to_string())?;
    let (base_w, base_h, out_w, out_h) = cfg.crop.aspect_ratio.dims(cfg.crop.upscale_4k);
    let target_fps = if cfg.crop.upscale_4k { 60 } else { cfg.crop.fps.max(30) };
    let music_path = cfg.audio.music_path.as_ref().map(PathBuf::from).filter(|p| p.is_file());

    let mut working = clips.to_vec();
    if cfg.trailer.beat_sync {
        if let Some(ref mp) = music_path {
            on_progress(3.0, "Beat-Sync: анализ ритма...");
            let beats = detect_music_beats(&mp.to_string_lossy());
            if beats.len() >= 4 {
                let mut ints: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).filter(|&d| d > 0.0).collect();
                ints.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let beat = ints.get(ints.len() / 2).copied().unwrap_or(0.5).clamp(0.3, 1.5);
                let bar = beat * 4.0;
                for c in &mut working {
                    let raw = (c.end - c.start).max(1.0);
                    let mut snapped = (raw / bar).round() * bar;
                    if snapped < 1.2 {
                        snapped = ((raw / beat).round() * beat).max(1.2);
                    }
                    if snapped >= 1.0 && snapped <= raw {
                        c.end = ((c.start + snapped) * 100.0).round() / 100.0;
                    }
                }
            }
        }
    }

    let mut part_paths = Vec::new();
    let title_font = if cfg.effects.banner_font.is_empty() { "Georgia" } else { &cfg.effects.banner_font };

    if !cfg.trailer.intro_title.trim().is_empty() {
        on_progress(5.0, "Рендер Intro Title Card...");
        let p = tdir.join("00_intro.mp4");
        render_title_card_mp4(&cfg.trailer.intro_title, 2.4, &p, base_w, base_h, out_w, out_h, target_fps, title_font)?;
        part_paths.push(p);
    }

    let n = working.len().max(1);
    for (idx, c) in working.iter().enumerate() {
        let bp = 8.0 + (idx as f32 / n as f32) * 62.0;
        let sp = 62.0 / n as f32;
        let part = tdir.join(format!("scene_{:02}.mp4", idx + 1));
        let mut sub_cb = |p: f32, msg: &str| on_progress(bp + (p / 100.0) * sp, msg);
        render_clip_internal(
            job_id,
            idx + 1,
            c,
            cfg,
            Some(&part),
            true,
            cfg.trailer.transition != crate::models::TrailerTransition::Cut,
            ctrl,
            &mut sub_cb,
        )?;
        part_paths.push(part);
    }

    if !cfg.trailer.outro_title.trim().is_empty() {
        on_progress(72.0, "Рендер Outro Title Card...");
        let p = tdir.join("99_outro.mp4");
        render_title_card_mp4(&cfg.trailer.outro_title, 2.8, &p, base_w, base_h, out_w, out_h, target_fps, title_font)?;
        part_paths.push(p);
    }

    on_progress(75.0, "Сборка AAA-трейлера и переходов...");
    let mut part_durs = Vec::with_capacity(part_paths.len());
    for p in &part_paths {
        let pm = probe_video(&p.to_string_lossy())?;
        part_durs.push(pm.duration.max(0.5));
    }
    let min_part = part_durs.iter().cloned().fold(f64::INFINITY, f64::min);
    let trans_d = (cfg.trailer.transition_duration as f64).min(min_part * 0.4);
    let mut fparts = Vec::new();
    let mut offsets = Vec::new();
    let n_parts = part_paths.len();

    let total_dur = if n_parts == 1 {
        fparts.push("[0:v]setpts=PTS-STARTPTS[vtrailer]".to_string());
        fparts.push("[0:a]aresample=48000,asetpts=PTS-STARTPTS[atrailer]".to_string());
        part_durs[0]
    } else if let (Some(xf), true) = (cfg.trailer.transition.ffmpeg_xfade(), trans_d >= 0.08) {
        for i in 0..n_parts {
            fparts.push(format!("[{i}:v]setpts=PTS-STARTPTS,fps={target_fps}:round=near,format=yuv420p[vin{i}]"));
            fparts.push(format!("[{i}:a]aresample=48000,asetpts=PTS-STARTPTS[ain{i}]"));
        }
        let mut vp = "[vin0]".to_string();
        let mut ap = "[ain0]".to_string();
        let mut cum = part_durs[0];
        for i in 1..n_parts {
            let off = (cum - trans_d).max(0.05);
            offsets.push(off);
            let vn = if i == n_parts - 1 { "[vtrailer]".to_string() } else { format!("[vx{i}]") };
            let an = if i == n_parts - 1 { "[atrailer]".to_string() } else { format!("[ax{i}]") };
            fparts.push(format!("{vp}[vin{i}]xfade=transition={xf}:duration={trans_d:.3}:offset={off:.3}{vn}"));
            fparts.push(format!("{ap}[ain{i}]acrossfade=d={trans_d:.3}:c1=tri:c2=tri{an}"));
            vp = vn;
            ap = an;
            cum = off + part_durs[i];
        }
        cum.max(0.5)
    } else {
        let ins: String = (0..n_parts).map(|i| format!("[{i}:v][{i}:a]")).collect();
        fparts.push(format!("{ins}concat=n={n_parts}:v=1:a=1[vtrailer][atrailer]"));
        let mut run = 0.0;
        for &d in &part_durs[..part_durs.len() - 1] {
            run += d;
            offsets.push(run);
        }
        part_durs.iter().sum()
    };

    let mut next_in = n_parts;
    let audio_bus = if let Some(ref _mp) = music_path {
        let m_idx = next_in;
        next_in += 1;
        let mut mf = vec![
            format!("atrim=0:{total_dur:.3}"),
            "asetpts=PTS-STARTPTS".to_string(),
            "aresample=48000".to_string(),
            format!("volume={:.3}", cfg.audio.music_volume),
        ];
        if (cfg.audio.music_stereo_width - 1.0).abs() > 0.04 {
            mf.push(format!("extrastereo=m={:.2}", cfg.audio.music_stereo_width));
        }
        if cfg.audio.music_fade && total_dur >= 1.2 {
            let mo = (total_dur - 0.6).max(0.3);
            mf.push(format!("afade=t=in:st=0:d=0.45,afade=t=out:st={mo:.3}:d=0.6"));
        }
        fparts.push(format!("[{m_idx}:a]{}[amusic_raw]", mf.join(",")));
        let sweep_t = offsets.first().copied().unwrap_or(total_dur * 0.35).min(3.0);
        if cfg.trailer.lowpass_intro && sweep_t >= 0.8 && total_dur > sweep_t + 0.6 {
            let lp_end = (sweep_t + 0.25).min(total_dur - 0.3);
            fparts.push("[amusic_raw]asplit=2[amlp_a][amlp_b]".to_string());
            fparts.push(format!("[amlp_a]atrim=0:{lp_end:.3},asetpts=PTS-STARTPTS,lowpass=f=650[am_lp]"));
            fparts.push(format!("[amlp_b]atrim={sweep_t:.3}:{total_dur:.3},asetpts=PTS-STARTPTS[am_full]"));
            fparts.push("[am_lp][am_full]acrossfade=d=0.25:c1=tri:c2=tri[amusic]".to_string());
        } else {
            fparts.push("[amusic_raw]acopy[amusic]".to_string());
        }
        if cfg.audio.ducking {
            fparts.push("[atrailer]asplit=2[at_m][at_sc];[amusic][at_sc]sidechaincompress=threshold=0.04:ratio=4:attack=25:release=280[aduck];[at_m][aduck]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amix_base]".to_string());
        } else {
            fparts.push("[atrailer][amusic]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amix_base]".to_string());
        }
        "[amix_base]"
    } else {
        "[atrailer]"
    };

    let mut auto_sfx = Vec::new();
    if cfg.trailer.auto_sfx && !offsets.is_empty() {
        let f_off = offsets[0];
        let get_w = |nm: &str| {
            if cfg.audio.tuned_sfx_root_hz > 20.0 {
                ensure_tuned_sfx_file(nm, cfg.audio.tuned_sfx_root_hz, cfg.audio.tuned_sfx_bpm.max(60.0))
            } else {
                ensure_sfx_file(nm)
            }
        };
        if f_off >= 0.6 {
            if let Ok(w) = get_w("riser") { auto_sfx.push((w, (f_off - 1.35).max(0.0), 0.65_f32)); }
        }
        if let Ok(w) = get_w("braaam") { auto_sfx.push((w, f_off, 0.72)); }
        if offsets.len() > 2 {
            for (k, &off) in offsets[1..offsets.len() - 1].iter().enumerate() {
                let nm = if k % 2 == 0 { "whoosh" } else { "impact_hit" };
                if let Ok(w) = get_w(nm) { auto_sfx.push((w, (off - 0.08).max(0.0), 0.58)); }
            }
        }
        if offsets.len() >= 2 {
            if let Ok(w) = get_w("sub_drop") { auto_sfx.push((w, offsets[offsets.len() - 1], 0.74)); }
        }
    }

    let lim = build_limiter_filter(&cfg.audio).map(|l| format!(",{l}")).unwrap_or_default();
    if !auto_sfx.is_empty() {
        let mut mix = vec![audio_bus.to_string()];
        for (k, (_, st, vol)) in auto_sfx.iter().enumerate() {
            let s_idx = next_in;
            next_in += 1;
            let ms = (st * 1000.0).round().max(0.0) as u64;
            fparts.push(format!("[{s_idx}:a]aresample=48000,adelay={ms}:all=1,volume={vol:.2}[atsfx{k}]"));
            mix.push(format!("[atsfx{k}]"));
        }
        fparts.push(format!(
            "{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0,loudnorm=I=-14:TP=-1.0:LRA=11{lim}[aout]",
            mix.join(""),
            mix.len()
        ));
    } else if music_path.is_some() {
        fparts.push(format!("{audio_bus}loudnorm=I=-14:TP=-1.0:LRA=11{lim}[aout]"));
    } else if !lim.is_empty() {
        fparts.push(format!("{audio_bus}{}[aout]", &lim[1..]));
    } else {
        fparts.push(format!("{audio_bus}acopy[aout]"));
    }

    fparts.push(format!("[vtrailer]setpts=N/({target_fps}*TB),format=yuv420p[vout]"));
    let filter_graph = fparts.join(";");
    let _ = std::fs::write(tdir.join("trailer_filter.txt"), &filter_graph);

    let tag = match cfg.crop.aspect_ratio {
        AspectRatio::Vertical9x16 => "9x16",
        AspectRatio::Horizontal16x9 => "16x9",
        AspectRatio::Square1x1 => "1x1",
        AspectRatio::Cinema239 => "2.39x1",
    };
    let out_name = format!("{}_TRAILER_{tag}.mp4", &job_id[..6.min(job_id.len())]);
    let mut args = vec!["-y".to_string(), "-nostdin".to_string()];
    for p in &part_paths {
        args.extend(["-i".into(), p.to_string_lossy().to_string()]);
    }
    if let Some(ref mp) = music_path {
        args.extend(["-stream_loop".into(), "-1".into(), "-i".into(), mp.to_string_lossy().to_string()]);
    }
    for (sw, _, _) in &auto_sfx {
        args.extend(["-i".into(), sw.to_string_lossy().to_string()]);
    }
    let use_nvenc = cfg.crop.upscale_4k && nvenc_available();
    args.extend([
        "-filter_complex".into(), filter_graph, "-map".into(), "[vout]".into(), "-map".into(), "[aout]".into(),
        "-fps_mode".into(), "cfr".into(), "-r".into(), target_fps.to_string(),
        "-video_track_timescale".into(), (target_fps * 1000).to_string(),
        "-c:v".into(), if use_nvenc { "h264_nvenc" } else { "libx264" }.into(),
        "-preset".into(), if use_nvenc { "p5" } else { "fast" }.into(),
        "-crf".into(), "18".into(),
        "-g".into(), (target_fps * 2).to_string(), "-bf".into(), "2".into(), "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), if cfg.crop.upscale_4k { "256k" } else { "192k" }.into(),
        "-movflags".into(), "+faststart".into(), "-progress".into(), "pipe:1".into(), "-nostats".into(), out_name.clone(),
    ]);

    let local_ctrl;
    let effective_ctrl = match ctrl {
        Some(c) => c,
        None => {
            local_ctrl = RenderControl::default();
            &local_ctrl
        }
    };
    let tmp = tdir.join(&out_name);
    run_ffmpeg_with_progress(
        &ffmpeg,
        &args,
        &tdir,
        &tmp,
        total_dur,
        75.0,
        23.0,
        "Финальный экспорт трейлера",
        effective_ctrl,
        on_progress,
    )?;
    let final_out = output_dir().join(&out_name);
    std::fs::rename(&tmp, &final_out).or_else(|_| std::fs::copy(&tmp, &final_out).map(|_| ())).map_err(|e| e.to_string())?;
    Ok(out_name)
}

pub fn spawn_render_job(cfg: RenderConfig, state_arc: Arc<Mutex<RenderJobState>>, ctrl: RenderControl) {
    std::thread::spawn(move || {
        let selected: Vec<ClipItem> = cfg.clips.iter().filter(|c| c.selected).cloned().collect();
        if selected.is_empty() {
            if let Ok(mut st) = state_arc.lock() {
                st.running = false;
                st.error = Some("Отметьте хотя бы одну сцену для экспорта.".to_string());
            }
            return;
        }
        let job_id = format!("{:06x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(1) & 0xFFFFFF);
        let ctx_opt = ctrl.ctx.clone();

        let result: Result<Vec<String>, String> = if cfg.trailer.merge_clips {
            let mut cb = |p: f32, msg: &str| {
                if let Ok(mut st) = state_arc.lock() {
                    st.progress = p;
                    st.message = msg.to_string();
                }
                if let Some(ref c) = ctx_opt {
                    c.request_repaint();
                }
            };
            render_trailer_internal(&job_id, &selected, &cfg, Some(&ctrl), &mut cb).map(|f| vec![f])
        } else {
            let mut files = Vec::new();
            let total = selected.len();
            let mut res = Ok(());
            for (idx, clip) in selected.iter().enumerate() {
                if ctrl.is_cancelled() {
                    res = Err("Экспорт отменён пользователем".to_string());
                    break;
                }
                let bp = (idx as f32 / total as f32) * 100.0;
                let sp = 100.0 / total as f32;
                let mut cb = |p: f32, msg: &str| {
                    if let Ok(mut st) = state_arc.lock() {
                        st.progress = bp + (p / 100.0) * sp;
                        st.message = format!("[{}/{}] {msg}", idx + 1, total);
                    }
                    if let Some(ref c) = ctx_opt {
                        c.request_repaint();
                    }
                };
                match render_clip_internal(&job_id, idx + 1, clip, &cfg, None, false, false, Some(&ctrl), &mut cb) {
                    Ok((fname, _)) => files.push(fname),
                    Err(e) => {
                        res = Err(e);
                        break;
                    }
                }
            }
            res.map(|_| files)
        };

        if let Ok(mut st) = state_arc.lock() {
            st.running = false;
            match result {
                Ok(files) => {
                    st.progress = 100.0;
                    st.message = format!("Готово! Сохранено файлов: {}", files.len());
                    st.outputs = files;
                }
                Err(err) => {
                    st.error = Some(err.clone());
                    st.message = format!("Ошибка: {err}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        if let Some(ref c) = ctx_opt {
            c.request_repaint();
        }
    });
}

pub fn spawn_publish_pack_job(
    cfg: RenderConfig,
    clip: ClipItem,
    opts: PublishPackOptions,
    state_arc: Arc<Mutex<RenderJobState>>,
    ctrl: RenderControl,
) {
    std::thread::spawn(move || {
        let job_id = format!(
            "{:06x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(1)
                & 0xFFFFFF
        );
        let ctx_opt = ctrl.ctx.clone();
        let mut cb = |p: f32, msg: &str| {
            if let Ok(mut st) = state_arc.lock() {
                st.progress = p;
                st.message = msg.to_string();
            }
            if let Some(ref c) = ctx_opt {
                c.request_repaint();
            }
        };

        let result = render_publish_pack(&job_id, &clip, &cfg, &opts, &ctrl, &mut cb);
        if let Ok(mut st) = state_arc.lock() {
            st.running = false;
            match result {
                Ok(files) => {
                    st.progress = 100.0;
                    st.message = format!("Пакет публикации готов! Файлов: {}", files.len());
                    st.outputs = files;
                }
                Err(err) => {
                    st.error = Some(err.clone());
                    st.message = format!("Ошибка: {err}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        if let Some(ref c) = ctx_opt {
            c.request_repaint();
        }
    });
}

pub fn spawn_hook_matrix_job(
    cfg: RenderConfig,
    clip: ClipItem,
    matrix: HookMatrixSettings,
    state_arc: Arc<Mutex<RenderJobState>>,
    ctrl: RenderControl,
) {
    std::thread::spawn(move || {
        let job_id = format!(
            "{:06x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(1)
                & 0xFFFFFF
        );
        let ctx_opt = ctrl.ctx.clone();
        let mut cb = |p: f32, msg: &str| {
            if let Ok(mut st) = state_arc.lock() {
                st.progress = p;
                st.message = msg.to_string();
            }
            if let Some(ref c) = ctx_opt {
                c.request_repaint();
            }
        };

        let result = render_hook_matrix(&job_id, &clip, &cfg, &matrix, &ctrl, &mut cb);
        if let Ok(mut st) = state_arc.lock() {
            st.running = false;
            match result {
                Ok(files) => {
                    st.progress = 100.0;
                    st.message = format!("Хук-Матрица готова! Вариаций: {}", files.len());
                    st.outputs = files;
                }
                Err(err) => {
                    st.error = Some(err.clone());
                    st.message = format!("Ошибка: {err}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        if let Some(ref c) = ctx_opt {
            c.request_repaint();
        }
    });
}

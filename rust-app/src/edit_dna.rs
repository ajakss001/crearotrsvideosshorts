use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

use crate::ffmpeg::{
    background_cmd, detect_music_beats, extract_audio_summary_streaming, find_ffmpeg, probe_video,
};
use crate::models::{
    AudioSettings, ClipItem, CompressorMode, EditDnaProfile, EffectsSettings, HookVfx,
    SilenceSettings, SpeedRampMode, TrailerSettings,
};

pub fn analyze_edit_dna(video_path: &str) -> Result<EditDnaProfile, String> {
    let ffmpeg = find_ffmpeg()?;
    let meta = probe_video(video_path)?;
    let win_sec = meta.duration.clamp(0.5, 90.0);

    let w = 160_usize;
    let h = 90_usize;
    let sample_fps = 2.0_f64;
    let frame_bytes = w * h * 3;

    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-threads",
        "2",
        "-t",
        &format!("{win_sec:.2}"),
        "-i",
        video_path,
        "-an",
        "-sn",
        "-dn",
        "-vf",
        &format!("fps={sample_fps},scale={w}:{h}:flags=fast_bilinear,format=rgb24"),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Ошибка запуска анализатора Edit DNA: {e}"))?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Не удалось подключиться к stdout FFmpeg для Edit DNA".to_string());
    };

    let mut curr = vec![0_u8; frame_bytes];
    let mut prev = vec![0_u8; frame_bytes];
    let mut has_prev = false;

    let mut luma_sum = 0.0_f64;
    let mut contrast_sum = 0.0_f64;
    let mut sat_sum = 0.0_f64;
    let mut warmth_sum = 0.0_f64;
    let mut diffs: Vec<(f64, f32)> = Vec::new();
    let mut n_frames = 0_usize;

    let n_px = (w * h) as f64;
    while stdout.read_exact(&mut curr).is_ok() {
        let mut f_luma_sum = 0.0_f64;
        let mut f_luma_sq = 0.0_f64;
        let mut f_sat_sum = 0.0_f64;
        let mut f_warm_sum = 0.0_f64;

        for p in 0..(w * h) {
            let idx = p * 3;
            let r = curr[idx] as f32 / 255.0;
            let g = curr[idx + 1] as f32 / 255.0;
            let b = curr[idx + 2] as f32 / 255.0;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = if max_c > 1e-4 { (max_c - min_c) / max_c } else { 0.0 };

            f_luma_sum += luma as f64;
            f_luma_sq += (luma * luma) as f64;
            f_sat_sum += sat as f64;
            f_warm_sum += (r - b) as f64;
        }

        let f_mean = f_luma_sum / n_px;
        let f_var = (f_luma_sq / n_px - f_mean * f_mean).max(0.0);
        luma_sum += f_mean;
        contrast_sum += f_var.sqrt();
        sat_sum += f_sat_sum / n_px;
        warmth_sum += f_warm_sum / n_px;

        if has_prev {
            let mut mad_sum = 0.0_f32;
            for i in 0..frame_bytes {
                mad_sum += (curr[i] as f32 - prev[i] as f32).abs();
            }
            let mad = mad_sum / frame_bytes as f32;
            diffs.push((n_frames as f64 / sample_fps, mad));
        }

        std::mem::swap(&mut curr, &mut prev);
        has_prev = true;
        n_frames += 1;
    }

    drop(stdout);
    let _ = child.wait();

    if n_frames == 0 {
        return Err("Не удалось прочитать кадры референса для Edit DNA".to_string());
    }

    let avg_luma = (luma_sum / n_frames as f64) as f32;
    let contrast_spread = (contrast_sum / n_frames as f64) as f32;
    let avg_saturation = (sat_sum / n_frames as f64) as f32;
    let warmth_bias = (warmth_sum / n_frames as f64) as f32;

    let (motion_energy, cuts) = if diffs.is_empty() {
        (0.0_f32, Vec::new())
    } else {
        let mean: f32 = diffs.iter().map(|d| d.1).sum::<f32>() / diffs.len() as f32;
        let std: f32 =
            (diffs.iter().map(|d| (d.1 - mean).powi(2)).sum::<f32>() / diffs.len() as f32).sqrt();
        let thresh = (mean + 1.9 * std).max(15.0);
        let mut cuts = Vec::new();
        for &(t_sec, mad) in &diffs {
            if mad >= thresh && cuts.last().map(|&p| t_sec - p >= 0.45).unwrap_or(true) {
                cuts.push(t_sec);
            }
        }
        ((mean / 28.0).clamp(0.0, 1.5), cuts)
    };

    let opening_cuts_3s = cuts.iter().filter(|&&t| t <= 3.0).count();
    let total_shots = cuts.len() + 1;
    let avg_shot_len_sec = (win_sec as f32 / total_shots as f32).clamp(0.5, 45.0);
    let cuts_per_min = (cuts.len() as f32 / (win_sec as f32 / 60.0)).clamp(0.0, 120.0);

    let cancel = AtomicBool::new(false);
    let speech_density = if meta.has_audio {
        let audio_sum = extract_audio_summary_streaming(video_path, win_sec, 0.5, 120, &cancel);
        let active = audio_sum.rms_bins.iter().filter(|&&v| v > 0.16).count();
        (active as f32 / audio_sum.rms_bins.len().max(1) as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let estimated_bpm = if meta.has_audio {
        let beats = detect_music_beats(video_path);
        if beats.len() >= 4 {
            let mut ints: Vec<f64> = beats
                .windows(2)
                .map(|w| w[1] - w[0])
                .filter(|&d| (0.28..=1.2).contains(&d))
                .collect();
            ints.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            if let Some(&med) = ints.get(ints.len() / 2) {
                ((60.0 / med) as f32).clamp(70.0, 175.0)
            } else {
                120.0
            }
        } else {
            120.0
        }
    } else {
        120.0
    };

    let recommended_exposure = ((avg_luma - 0.44) * 0.42).clamp(-0.22, 0.22);
    let recommended_contrast = (1.0 + (contrast_spread - 0.21) * 1.15).clamp(0.85, 1.38);
    let recommended_saturation = (1.0 + (avg_saturation - 0.32) * 1.1).clamp(0.75, 1.45);
    let recommended_temperature = (warmth_bias * 0.65).clamp(-0.18, 0.18);

    let recommend_smart_zoom = avg_shot_len_sec <= 4.5 || motion_energy >= 0.35;
    let recommend_jumpcut = speech_density >= 0.55 || avg_shot_len_sec <= 3.5;
    let recommend_hook_vfx = if opening_cuts_3s >= 2 {
        HookVfx::ZoomBlur
    } else if motion_energy >= 0.45 {
        HookVfx::CameraShake
    } else if contrast_spread >= 0.26 {
        HookVfx::WhiteFlash
    } else {
        HookVfx::None
    };
    let recommend_speed_ramp = if cuts_per_min >= 20.0 {
        SpeedRampMode::FastIn
    } else if motion_energy >= 0.55 {
        SpeedRampMode::HeroSlowmo
    } else {
        SpeedRampMode::None
    };
    let recommend_compressor = if speech_density >= 0.65 {
        CompressorMode::Punchy
    } else {
        CompressorMode::Broadcast
    };

    let source_name = Path::new(video_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| meta.filename.clone());

    Ok(EditDnaProfile {
        source_name,
        avg_shot_len_sec,
        cuts_per_min,
        opening_cuts_3s,
        avg_luma,
        contrast_spread,
        avg_saturation,
        warmth_bias,
        motion_energy,
        speech_density,
        estimated_bpm,
        recommended_exposure,
        recommended_contrast,
        recommended_saturation,
        recommended_temperature,
        recommend_smart_zoom,
        recommend_jumpcut,
        recommend_hook_vfx,
        recommend_speed_ramp,
        recommend_compressor,
    })
}

pub fn apply_edit_dna(
    dna: &EditDnaProfile,
    effects: &mut EffectsSettings,
    audio: &mut AudioSettings,
    silence: &mut SilenceSettings,
    trailer: &mut TrailerSettings,
    clips: &mut [ClipItem],
    match_rhythm: bool,
) {
    effects.lumetri.exposure = (dna.recommended_exposure * 100.0).round() / 100.0;
    effects.lumetri.contrast = (dna.recommended_contrast * 100.0).round() / 100.0;
    effects.lumetri.saturation = (dna.recommended_saturation * 100.0).round() / 100.0;
    effects.lumetri.temperature = (dna.recommended_temperature * 100.0).round() / 100.0;
    effects.smart_zoom = dna.recommend_smart_zoom;
    effects.hook_vfx = dna.recommend_hook_vfx.clone();
    effects.speed_ramp = dna.recommend_speed_ramp.clone();

    audio.compressor_mode = dna.recommend_compressor.clone();
    audio.loudnorm = true;

    if dna.recommend_jumpcut {
        silence.enabled = true;
        silence.min_duration = if dna.avg_shot_len_sec <= 2.5 { 0.30 } else { 0.42 };
    }

    trailer.transition_duration = if dna.avg_shot_len_sec <= 2.2 { 0.20 } else { 0.35 };

    if match_rhythm && !clips.is_empty() {
        let target_len = (dna.avg_shot_len_sec as f64 * 6.0).clamp(6.0, 45.0);
        for c in clips.iter_mut().filter(|c| c.selected) {
            let cur = c.end - c.start;
            if cur > target_len + 2.0 {
                c.end = ((c.start + target_len) * 100.0).round() / 100.0;
            }
        }
    }
}

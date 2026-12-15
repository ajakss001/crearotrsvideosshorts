use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::ffmpeg::{
    background_cmd, extract_audio_segment_rms, extract_audio_summary_streaming, find_ffmpeg,
};
use crate::models::{AnalyzePreset, ClipItem, HookReport, HookSuggestion};

fn normalize_vec(arr: &[f32]) -> Vec<f32> {
    if arr.is_empty() {
        return Vec::new();
    }
    let mut sorted = arr.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((sorted.len() as f32) * 0.95) as usize;
    let p95 = sorted[idx.min(sorted.len() - 1)];
    let ref_val = if p95 > 1e-6 { p95 } else { sorted[sorted.len() - 1] };
    if ref_val <= 1e-6 {
        return vec![0.0; arr.len()];
    }
    arr.iter().map(|&v| (v / ref_val).clamp(0.0, 1.5)).collect()
}

fn stream_visual_pass(
    ffmpeg: &std::path::Path,
    path: &str,
    duration: f64,
    bin_sec: f64,
    nokey_only: bool,
    cancel: &AtomicBool,
) -> (Vec<f32>, Vec<f32>, Vec<f64>, usize) {
    let n_bins = (duration / bin_sec).ceil().max(1.0) as usize;
    let mut motion = vec![0.0_f32; n_bins];
    let mut sharpness = vec![0.0_f32; n_bins];
    let mut scene_cuts = Vec::new();

    let sample_fps = if duration > 180.0 { 1.0 } else { 2.0 };
    let w = 160_usize;
    let h = 90_usize;
    let frame_bytes = w * h;

    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    let mut args = vec![
        "-nostdin".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-threads".to_string(),
        "2".to_string(),
    ];
    if nokey_only {
        args.extend(["-skip_frame".to_string(), "nokey".to_string()]);
    }
    args.extend([
        "-i".to_string(),
        path.to_string(),
        "-an".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-vf".to_string(),
        format!("fps={sample_fps},scale={w}:{h}:flags=fast_bilinear,format=gray"),
        "-f".to_string(),
        "rawvideo".to_string(),
        "pipe:1".to_string(),
    ]);
    cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::null());

    let Ok(mut child) = cmd.spawn() else {
        return (motion, sharpness, scene_cuts, 0);
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return (motion, sharpness, scene_cuts, 0);
    };

    let mut curr = vec![0u8; frame_bytes];
    let mut prev = vec![0u8; frame_bytes];
    let mut has_prev = false;
    let mut diffs = Vec::new();
    let mut n_frames = 0_usize;

    while !cancel.load(Ordering::Relaxed) {
        if stdout.read_exact(&mut curr).is_err() {
            break;
        }
        let t_sec = n_frames as f64 / sample_fps;
        let b = ((t_sec / bin_sec) as usize).min(n_bins - 1);

        let mut grad_sum = 0.0_f32;
        for y in 0..h - 1 {
            let row = y * w;
            for x in 0..w - 1 {
                let c = curr[row + x] as f32;
                let dx = (curr[row + x + 1] as f32 - c).abs();
                let dy = (curr[row + w + x] as f32 - c).abs();
                grad_sum += dx + dy;
            }
        }
        let sh = grad_sum / (frame_bytes as f32);
        if sh > sharpness[b] {
            sharpness[b] = sh;
        }

        if has_prev {
            let mut diff_sum = 0.0_f32;
            for i in 0..frame_bytes {
                diff_sum += (curr[i] as f32 - prev[i] as f32).abs();
            }
            let mad = diff_sum / frame_bytes as f32;
            if mad > motion[b] {
                motion[b] = mad;
            }
            diffs.push((t_sec, mad));
        }

        std::mem::swap(&mut curr, &mut prev);
        has_prev = true;
        n_frames += 1;
    }

    if cancel.load(Ordering::Relaxed) {
        let _ = child.kill();
    }
    drop(stdout);
    let _ = child.wait();

    if !diffs.is_empty() {
        let mean: f32 = diffs.iter().map(|d| d.1).sum::<f32>() / diffs.len() as f32;
        let std: f32 =
            (diffs.iter().map(|d| (d.1 - mean).powi(2)).sum::<f32>() / diffs.len() as f32).sqrt();
        let thresh = (mean + 2.1 * std).max(16.0);
        for (t_sec, mad) in diffs {
            if mad >= thresh && scene_cuts.last().map(|&prev_t| t_sec - prev_t >= 0.8).unwrap_or(true) {
                scene_cuts.push((t_sec * 100.0).round() / 100.0);
            }
        }
    }

    (normalize_vec(&motion), normalize_vec(&sharpness), scene_cuts, n_frames)
}

fn compute_visual_bins(path: &str, duration: f64, bin_sec: f64, cancel: &AtomicBool) -> (Vec<f32>, Vec<f32>, Vec<f64>) {
    let n_bins = (duration / bin_sec).ceil().max(1.0) as usize;
    let Ok(ffmpeg) = find_ffmpeg() else {
        return (vec![0.0; n_bins], vec![0.0; n_bins], Vec::new());
    };

    let (motion, sharpness, scene_cuts, n_frames) =
        stream_visual_pass(&ffmpeg, path, duration, bin_sec, true, cancel);
    if n_frames < 2 && !cancel.load(Ordering::Relaxed) {
        let (m2, s2, sc2, _) = stream_visual_pass(&ffmpeg, path, duration, bin_sec, false, cancel);
        return (m2, s2, sc2);
    }
    (motion, sharpness, scene_cuts)
}

pub fn analyze_video_streaming(
    path: &str,
    duration: f64,
    preset: &AnalyzePreset,
    num_waveform_bins: usize,
    cancel: &AtomicBool,
) -> (Vec<ClipItem>, Vec<f32>) {
    let wf_bins = num_waveform_bins.clamp(60, 1400);
    if duration <= 0.5 {
        return (Vec::new(), vec![0.0; wf_bins]);
    }
    let bin_sec = 0.5_f64;
    let summary = extract_audio_summary_streaming(path, duration, bin_sec, wf_bins, cancel);
    if cancel.load(Ordering::Relaxed) {
        return (Vec::new(), Vec::new());
    }
    let rms = summary.rms_bins;
    let delta = summary.delta_bins;
    let peaks = summary.waveform_peaks;

    if *preset == AnalyzePreset::Trailer {
        let (motion, sharpness, scene_cuts) = compute_visual_bins(path, duration, bin_sec, cancel);
        if cancel.load(Ordering::Relaxed) {
            return (Vec::new(), Vec::new());
        }
        let mut win_lens: Vec<f64> = [2.5, 3.5, 4.5]
            .into_iter()
            .filter(|&w| w <= duration.max(2.5))
            .collect();
        if win_lens.is_empty() {
            win_lens.push(duration.max(0.8));
        }

        let mut cands: Vec<(f32, f64, f64, String)> = Vec::new();
        let step = if duration <= 60.0 { 0.5 } else { 1.0 };
        for wl in win_lens {
            let mut t = 0.0_f64;
            while t + wl <= duration + 0.01 {
                let ws = (t * 100.0).round() / 100.0;
                let we = ((t + wl).min(duration) * 100.0).round() / 100.0;
                let b0 = (ws / bin_sec) as usize;
                let b1 = ((we / bin_sec).ceil() as usize).max(b0 + 1).min(rms.len());
                let m = motion[b0..b1].iter().sum::<f32>() / (b1 - b0).max(1) as f32;
                let s = sharpness[b0..b1].iter().sum::<f32>() / (b1 - b0).max(1) as f32;
                let a = delta[b0..b1].iter().cloned().fold(0.0_f32, f32::max);

                let internal_cuts = scene_cuts
                    .iter()
                    .filter(|&&sc| sc > ws + 0.35 && sc < we - 0.35)
                    .count() as f32;
                let cut_bonus = if scene_cuts.iter().any(|&sc| (sc - ws).abs() <= 0.45) {
                    0.14
                } else {
                    0.0
                };
                let score = 0.45 * m + 0.30 * s + 0.25 * a + cut_bonus - 0.35 * internal_cuts;
                let mut tags = Vec::new();
                if m >= 0.65 {
                    tags.push("динамика");
                }
                if s >= 0.65 {
                    tags.push("резкий кадр");
                }
                if cut_bonus > 0.0 {
                    tags.push("склейка сцены");
                }
                let reason = if tags.is_empty() {
                    "Киношный кадр для трейлера".to_string()
                } else {
                    format!("Киношный кадр: {}", tags.join(", "))
                };
                cands.push((score, ws, we, reason));
                t += step;
            }
        }
        cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut picked: Vec<(f32, f64, f64, String)> = Vec::new();
        for (sc, ws, mut we, rsn) in cands {
            for &ct in &scene_cuts {
                if ct >= ws + 1.4 && ct < we {
                    we = ((ct - 0.05) * 100.0).round() / 100.0;
                    break;
                }
            }
            let overlaps = picked.iter().any(|&(_, ps, pe, _)| {
                let inter = (we.min(pe) - ws.max(ps)).max(0.0);
                let min_d = (we - ws).min(pe - ps).max(0.2);
                inter / min_d > 0.2
            });
            if !overlaps {
                picked.push((sc, ws, we, rsn));
            }
            if picked.len() >= 8 {
                break;
            }
        }
        if picked.is_empty() {
            picked.push((0.9, 0.0, (duration.min(4.0) * 100.0).round() / 100.0, "Базовый кадр".to_string()));
        }
        picked.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let max_s = picked.iter().map(|p| p.0).fold(0.01_f32, f32::max);
        return (
            picked
                .into_iter()
                .enumerate()
                .map(|(i, (sc, s, e, reason))| ClipItem {
                    id: format!("clip_{}", i + 1),
                    title: format!("Сцена #{}", i + 1),
                    start: s,
                    end: e,
                    score: ((sc / max_s) * 98.0).clamp(60.0, 99.0).round(),
                    reason,
                    selected: i < 6,
                })
                .collect(),
            peaks,
        );
    }

    if duration < 15.0 {
        return (
            vec![ClipItem {
                id: "clip_1".to_string(),
                title: "Клип #1 (полный ролик)".to_string(),
                start: 0.0,
                end: (duration * 100.0).round() / 100.0,
                score: 96.0,
                reason: "Короткий ролик выбран целиком".to_string(),
                selected: true,
            }],
            peaks,
        );
    }

    let win_lens: Vec<f64> = [15.0, 24.0, 35.0, 48.0]
        .into_iter()
        .filter(|&w| w <= duration)
        .collect();
    let mut cands: Vec<(f32, f64, f64, String)> = Vec::new();
    let step = if duration > 40.0 { 3.0 } else { 1.5 };

    for wl in win_lens {
        let mut t = 0.0_f64;
        while t + wl <= duration + 0.01 {
            let ws = (t * 100.0).round() / 100.0;
            let we = ((t + wl).min(duration) * 100.0).round() / 100.0;
            let b0 = (ws / bin_sec) as usize;
            let b1 = ((we / bin_sec).ceil() as usize).max(b0 + 1).min(rms.len());
            let mean_e = rms[b0..b1].iter().sum::<f32>() / (b1 - b0).max(1) as f32;
            let peak_d = delta[b0..b1].iter().cloned().fold(0.0_f32, f32::max);
            let score = if *preset == AnalyzePreset::Gameplay {
                0.55 * peak_d + 0.45 * mean_e
            } else {
                0.60 * mean_e + 0.40 * peak_d
            };
            let reason = if peak_d >= 0.75 {
                "Резкий аудио-всплеск / эмоция".to_string()
            } else if mean_e >= 0.65 {
                "Высокая громкость и динамика".to_string()
            } else {
                "Сбалансированный фрагмент".to_string()
            };
            cands.push((score, ws, we, reason));
            t += step;
        }
    }
    cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut picked: Vec<(f32, f64, f64, String)> = Vec::new();
    for item in cands {
        let overlaps = picked.iter().any(|&(_, ps, pe, _)| {
            let inter = (item.2.min(pe) - item.1.max(ps)).max(0.0);
            let min_d = (item.2 - item.1).min(pe - ps).max(0.2);
            inter / min_d > 0.3
        });
        if !overlaps {
            picked.push(item);
        }
        if picked.len() >= 8 {
            break;
        }
    }
    if picked.is_empty() {
        picked.push((0.8, 0.0, duration.min(45.0), "Базовый фрагмент".to_string()));
    }
    let max_s = picked.iter().map(|p| p.0).fold(0.01_f32, f32::max);
    let clips = picked
        .into_iter()
        .enumerate()
        .map(|(i, (sc, s, e, reason))| ClipItem {
            id: format!("clip_{}", i + 1),
            title: format!("Момент #{}", i + 1),
            start: s,
            end: e,
            score: ((sc / max_s) * 98.0).clamp(55.0, 99.0).round(),
            reason,
            selected: i < 5,
        })
        .collect();
    (clips, peaks)
}

#[allow(dead_code)]
pub fn find_highlights_native(path: &str, duration: f64, preset: &AnalyzePreset) -> Vec<ClipItem> {
    analyze_video_streaming(path, duration, preset, 500, &AtomicBool::new(false)).0
}

pub fn analyze_hook_native(path: &str, clip_start: f64, clip_end: f64, banner_text: &str) -> HookReport {
    let win_end = clip_end.min(clip_start + 5.0);
    let dur = (win_end - clip_start).clamp(0.5, 5.0);
    let (rms, delta) = extract_audio_segment_rms(path, clip_start.max(0.0), dur, 0.25);

    let b0 = 0_usize;
    let b1 = rms.len().max(1);

    let mut leading_silence = 0.0_f64;
    for &val in &rms[b0..b1] {
        if val < 0.08 {
            leading_silence += 0.25;
        } else {
            break;
        }
    }

    let avg_e = rms[b0..b1].iter().sum::<f32>() / (b1 - b0).max(1) as f32;
    let max_d = delta[b0..b1].iter().cloned().fold(0.0_f32, f32::max);

    let mut audio_score = ((avg_e * 55.0 + max_d * 40.0).round() as i32).clamp(25, 98);
    if leading_silence >= 0.75 {
        audio_score = (audio_score - 22).max(20);
    }
    let visual_score = if dur >= 3.0 { 78 } else { 65 };
    let speech_score = if !banner_text.trim().is_empty() { 88 } else { 58 };
    let total = ((audio_score as f32 * 0.45 + visual_score as f32 * 0.30 + speech_score as f32 * 0.25).round() as u32).clamp(20, 99);

    let mut suggestions = Vec::new();
    if leading_silence >= 0.75 {
        suggestions.push(HookSuggestion {
            title: format!("Пауза на старте ({leading_silence:.1}с) — обрезать"),
            action_kind: "trim_start",
            value: clip_start + leading_silence - 0.15,
        });
    }
    if banner_text.trim().is_empty() {
        suggestions.push(HookSuggestion {
            title: "Добавить заголовок-хук поверх видео".to_string(),
            action_kind: "add_banner",
            value: 0.0,
        });
    }
    if total < 85 {
        suggestions.push(HookSuggestion {
            title: "Включить Punch-In зум для удержания".to_string(),
            action_kind: "smart_zoom",
            value: 0.0,
        });
    }

    HookReport {
        total_score: total,
        audio_score: audio_score as u32,
        visual_score,
        speech_score,
        leading_silence_sec: leading_silence,
        suggestions,
    }
}

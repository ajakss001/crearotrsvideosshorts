use std::io::Read;
use std::process::{Command, Stdio};

use crate::ffmpeg::{background_cmd, extract_audio_segment_rms, find_ffmpeg};
use crate::models::{CameraCue, ReactionShot, StreamerSettings};

fn normalize_p90(vals: &[f32]) -> Vec<f32> {
    if vals.is_empty() {
        return Vec::new();
    }
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p90 = s[((s.len() as f32 * 0.90) as usize).min(s.len() - 1)];
    let denom = if p90 > 1e-4 { p90 } else { s[s.len() - 1].max(1e-4) };
    vals.iter().map(|&v| (v / denom).clamp(0.0, 1.5)).collect()
}

/// Computes non-overlapping reaction camera shot cues (`Split`, `WebcamFocus`, `GameplayFocus`)
/// from synchronized `(rel_time_sec, cam_activity, gameplay_activity, voice_rms)` samples.
pub fn compute_camera_cues(
    samples: &[(f64, f32, f32, f32)],
    clip_dur: f64,
    sensitivity: f32,
) -> Vec<CameraCue> {
    let dur = clip_dur.max(0.2);
    if samples.is_empty() {
        return vec![CameraCue {
            start: 0.0,
            end: (dur * 100.0).round() / 100.0,
            shot: ReactionShot::Split,
        }];
    }

    let quiet_thresh = (0.36 / sensitivity.clamp(0.6, 4.0) * 2.0).clamp(0.14, 0.42);
    let mut raw: Vec<(f64, ReactionShot)> = Vec::with_capacity(samples.len());
    let mut current = ReactionShot::Split;
    let mut last_switch_t = -10.0_f64;

    for &(t, cam_act, game_act, voice_rms) in samples {
        let desired = if game_act < quiet_thresh && (cam_act > 0.28 || voice_rms > 0.34) {
            ReactionShot::WebcamFocus
        } else if game_act > 0.76 && cam_act < 0.36 {
            ReactionShot::GameplayFocus
        } else {
            ReactionShot::Split
        };

        if desired != current && t - last_switch_t >= 1.5 {
            current = desired;
            last_switch_t = t;
        }
        raw.push((t, current));
    }

    let mut merged: Vec<CameraCue> = Vec::new();
    for (i, &(t, shot)) in raw.iter().enumerate() {
        let seg_start = if i == 0 { 0.0 } else { t };
        let seg_end = if i + 1 < raw.len() { raw[i + 1].0 } else { dur };
        if let Some(last) = merged.last_mut() {
            if last.shot == shot {
                last.end = seg_end;
                continue;
            }
        }
        merged.push(CameraCue {
            start: seg_start,
            end: seg_end,
            shot,
        });
    }

    // Absorb ultra-short (<1.2s) trailing or interior flicker segments into neighbors
    let mut clean: Vec<CameraCue> = Vec::new();
    for cue in merged {
        let len = cue.end - cue.start;
        if let Some(prev) = clean.last_mut() {
            if len < 1.2 {
                prev.end = cue.end;
                continue;
            }
            if prev.shot == cue.shot {
                prev.end = cue.end;
                continue;
            }
        }
        clean.push(cue);
    }

    if let Some(first) = clean.first_mut() {
        first.start = 0.0;
    }
    if let Some(last) = clean.last_mut() {
        last.end = dur;
    }
    for cue in &mut clean {
        cue.start = (cue.start * 100.0).round() / 100.0;
        cue.end = (cue.end * 100.0).round() / 100.0;
    }
    clean
}

pub fn analyze_reaction_camera(
    video_path: &str,
    clip_start: f64,
    clip_end: f64,
    cfg: &StreamerSettings,
) -> Result<Vec<CameraCue>, String> {
    let ffmpeg = find_ffmpeg()?;
    let dur = (clip_end - clip_start).max(0.5);
    let w = 160_usize;
    let h = 90_usize;
    let sample_fps = 2.0_f64;
    let frame_bytes = w * h;

    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-threads",
        "2",
        "-ss",
        &format!("{:.3}", clip_start.max(0.0)),
        "-t",
        &format!("{dur:.3}"),
        "-i",
        video_path,
        "-an",
        "-sn",
        "-dn",
        "-vf",
        &format!("fps={sample_fps},scale={w}:{h}:flags=fast_bilinear,format=gray"),
        "-f",
        "rawvideo",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Ошибка запуска анализатора веб-камеры: {e}"))?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Не удалось подключиться к stdout FFmpeg".to_string());
    };

    let region_bounds = |r: &crate::models::NormRect| -> (usize, usize, usize, usize) {
        let x0 = ((r.x.clamp(0.0, 0.95) * w as f32).round() as usize).min(w - 2);
        let y0 = ((r.y.clamp(0.0, 0.95) * h as f32).round() as usize).min(h - 2);
        let x1 = (((r.x + r.w).clamp(0.05, 1.0) * w as f32).round() as usize).clamp(x0 + 2, w);
        let y1 = (((r.y + r.h).clamp(0.05, 1.0) * h as f32).round() as usize).clamp(y0 + 2, h);
        (x0, y0, x1, y1)
    };
    let (wx0, wy0, wx1, wy1) = region_bounds(&cfg.webcam_rect);
    let (gx0, gy0, gx1, gy1) = region_bounds(&cfg.content_rect);

    let region_mad = |a: &[u8], b: &[u8], x0: usize, y0: usize, x1: usize, y1: usize| -> f32 {
        let mut sum = 0.0_f32;
        let mut cnt = 0_usize;
        for y in y0..y1 {
            let row = y * w;
            for x in x0..x1 {
                sum += (a[row + x] as f32 - b[row + x] as f32).abs();
                cnt += 1;
            }
        }
        if cnt > 0 { sum / cnt as f32 } else { 0.0 }
    };

    let mut curr = vec![0_u8; frame_bytes];
    let mut prev = vec![0_u8; frame_bytes];
    let mut has_prev = false;
    let mut times = Vec::new();
    let mut cam_raw = Vec::new();
    let mut game_raw = Vec::new();
    let mut n = 0_usize;

    while stdout.read_exact(&mut curr).is_ok() {
        let t = n as f64 / sample_fps;
        if has_prev {
            times.push(t);
            cam_raw.push(region_mad(&curr, &prev, wx0, wy0, wx1, wy1));
            game_raw.push(region_mad(&curr, &prev, gx0, gy0, gx1, gy1));
        }
        std::mem::swap(&mut curr, &mut prev);
        has_prev = true;
        n += 1;
    }

    drop(stdout);
    let _ = child.wait();

    if times.is_empty() {
        return Ok(vec![CameraCue {
            start: 0.0,
            end: (dur * 100.0).round() / 100.0,
            shot: ReactionShot::Split,
        }]);
    }

    let (rms_bins, _) = extract_audio_segment_rms(video_path, clip_start, dur, 0.5);
    let cam_norm = normalize_p90(&cam_raw);
    let game_norm = normalize_p90(&game_raw);

    let mut samples = Vec::with_capacity(times.len());
    for (i, &t) in times.iter().enumerate() {
        let r_idx = ((t / 0.5) as usize).min(rms_bins.len().saturating_sub(1));
        let v_rms = rms_bins.get(r_idx).copied().unwrap_or(0.0);
        samples.push((t, cam_norm[i], game_norm[i], v_rms));
    }

    Ok(compute_camera_cues(&samples, dur, cfg.pause_sensitivity))
}

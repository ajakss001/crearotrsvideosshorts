use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::models::ProjectMeta;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;
#[cfg(windows)]
pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x00004000;

static NVENC_CACHE: OnceLock<bool> = OnceLock::new();

pub fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn background_cmd(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    cmd
}

pub fn app_base_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            if p.join("bin").is_dir() || p.join("output").is_dir() || p.join("frontend").is_dir() {
                return p.to_path_buf();
            }
            // Fallback when running from rust-app/target/{debug,release}
            if let Some(p2) = p.parent().and_then(|x| x.parent()).and_then(|x| x.parent()) {
                if p2.join("bin").is_dir() || p2.join("frontend").is_dir() {
                    return p2.to_path_buf();
                }
            }
            return p.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn work_dir() -> PathBuf {
    let d = app_base_dir().join("work");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn output_dir() -> PathBuf {
    let d = app_base_dir().join("output");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn find_ffmpeg() -> Result<PathBuf, String> {
    let base = app_base_dir();
    let candidates = [
        base.join("bin").join("ffmpeg").join("ffmpeg.exe"),
        base.join("bin").join("ffmpeg.exe"),
    ];
    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    // Try PATH
    let mut probe = Command::new("where");
    no_window(&mut probe);
    probe.arg("ffmpeg.exe").stdout(Stdio::piped()).stderr(Stdio::null());
    if let Ok(out) = probe.output() {
        if out.status.success() {
            let line = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !line.is_empty() {
                return Ok(PathBuf::from(line));
            }
        }
    }
    Err("FFmpeg не найден (bin/ffmpeg/ffmpeg.exe). Запустите install.bat.".to_string())
}

pub fn find_ffprobe() -> Result<PathBuf, String> {
    let base = app_base_dir();
    let candidates = [
        base.join("bin").join("ffmpeg").join("ffprobe.exe"),
        base.join("bin").join("ffprobe.exe"),
    ];
    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    let mut probe = Command::new("where");
    no_window(&mut probe);
    probe.arg("ffprobe.exe").stdout(Stdio::piped()).stderr(Stdio::null());
    if let Ok(out) = probe.output() {
        if out.status.success() {
            let line = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !line.is_empty() {
                return Ok(PathBuf::from(line));
            }
        }
    }
    Err("FFprobe не найден (bin/ffmpeg/ffprobe.exe).".to_string())
}

pub fn nvenc_available() -> bool {
    *NVENC_CACHE.get_or_init(|| {
        let Ok(ffmpeg) = find_ffmpeg() else {
            return false;
        };
        let mut cmd = Command::new(ffmpeg);
        no_window(&mut cmd);
        cmd.args([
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
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        cmd.status().map(|s| s.success()).unwrap_or(false)
    })
}

pub fn probe_video(video_path: &str) -> Result<ProjectMeta, String> {
    let ffprobe = find_ffprobe()?;
    let mut cmd = Command::new(ffprobe);
    no_window(&mut cmd);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        video_path,
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let out = cmd
        .output()
        .map_err(|e| format!("Ошибка запуска ffprobe: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ffprobe завершился с ошибкой: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }

    let val: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("Ошибка JSON ffprobe: {e}"))?;
    let streams = val["streams"]
        .as_array()
        .ok_or("Не найдены потоки видео")?;

    let v_stream = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .ok_or("Файл не содержит видеодорожку")?;
    let a_stream = streams.iter().find(|s| s["codec_type"] == "audio");

    let width = v_stream["width"].as_u64().unwrap_or(1920) as u32;
    let height = v_stream["height"].as_u64().unwrap_or(1080) as u32;

    let dur_fmt = val["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    let dur_strm = v_stream["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    let duration = dur_fmt.max(dur_strm).max(0.1);

    let rate_str = v_stream["avg_frame_rate"]
        .as_str()
        .or_else(|| v_stream["r_frame_rate"].as_str())
        .unwrap_or("30/1");
    let fps = if let Some((n, d)) = rate_str.split_once('/') {
        let nf = n.parse::<f64>().unwrap_or(30.0);
        let df = d.parse::<f64>().unwrap_or(1.0);
        if df > 0.0 {
            ((nf / df) * 100.0).round() / 100.0
        } else {
            30.0
        }
    } else {
        rate_str.parse::<f64>().unwrap_or(30.0)
    };

    let filename = Path::new(video_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video.mp4".to_string());

    Ok(ProjectMeta {
        path: video_path.to_string(),
        filename,
        duration,
        width,
        height,
        fps,
        has_audio: a_stream.is_some(),
    })
}

pub struct AudioSummary {
    pub rms_bins: Vec<f32>,
    pub delta_bins: Vec<f32>,
    pub waveform_peaks: Vec<f32>,
}

fn normalize_p95(arr: &[f32]) -> Vec<f32> {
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

pub fn extract_audio_summary_streaming(
    path: &str,
    duration: f64,
    bin_sec: f64,
    num_waveform_bins: usize,
    cancel: &AtomicBool,
) -> AudioSummary {
    let n_bins = (duration / bin_sec.max(0.05)).ceil().max(1.0) as usize;
    let wf_bins = num_waveform_bins.clamp(60, 1400);
    let empty = || AudioSummary {
        rms_bins: vec![0.0; n_bins],
        delta_bins: vec![0.0; n_bins],
        waveform_peaks: vec![0.0; wf_bins],
    };

    let Ok(ffmpeg) = find_ffmpeg() else {
        return empty();
    };
    let sr = 4000_usize;
    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-threads",
        "1",
        "-i",
        path,
        "-vn",
        "-sn",
        "-dn",
        "-ac",
        "1",
        "-ar",
        &sr.to_string(),
        "-f",
        "s16le",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let Ok(mut child) = cmd.spawn() else {
        return empty();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return empty();
    };

    let samples_per_rms = ((sr as f64) * bin_sec).round().max(1.0) as usize;
    let total_est_samples = (duration * sr as f64).max(wf_bins as f64);
    let samples_per_wf = (total_est_samples / wf_bins as f64).max(1.0);

    let mut rms_sum_sq = vec![0.0_f64; n_bins];
    let mut rms_counts = vec![0_usize; n_bins];
    let mut wf_peaks = vec![0.0_f32; wf_bins];

    let mut buf = [0u8; 16384];
    let mut carry: Option<u8> = None;
    let mut sample_idx = 0_usize;
    let mut cancelled = false;

    loop {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            let _ = child.kill();
            break;
        }
        let Ok(n) = stdout.read(&mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        let mut pos = 0_usize;
        if let Some(prev_b) = carry.take() {
            let s = i16::from_le_bytes([prev_b, buf[0]]) as f32 / 32768.0;
            let rb = (sample_idx / samples_per_rms).min(n_bins - 1);
            rms_sum_sq[rb] += (s * s) as f64;
            rms_counts[rb] += 1;
            let wb = ((sample_idx as f64 / samples_per_wf) as usize).min(wf_bins - 1);
            let av = s.abs();
            if av > wf_peaks[wb] {
                wf_peaks[wb] = av;
            }
            sample_idx += 1;
            pos = 1;
        }
        while pos + 1 < n {
            let s = i16::from_le_bytes([buf[pos], buf[pos + 1]]) as f32 / 32768.0;
            let rb = (sample_idx / samples_per_rms).min(n_bins - 1);
            rms_sum_sq[rb] += (s * s) as f64;
            rms_counts[rb] += 1;
            let wb = ((sample_idx as f64 / samples_per_wf) as usize).min(wf_bins - 1);
            let av = s.abs();
            if av > wf_peaks[wb] {
                wf_peaks[wb] = av;
            }
            sample_idx += 1;
            pos += 2;
        }
        if pos < n {
            carry = Some(buf[pos]);
        }
    }
    drop(stdout);
    let _ = child.wait();
    if cancelled {
        return empty();
    }

    let mut rms_raw = vec![0.0_f32; n_bins];
    for i in 0..n_bins {
        if rms_counts[i] > 0 {
            rms_raw[i] = (rms_sum_sq[i] / rms_counts[i] as f64).sqrt() as f32;
        }
    }
    let mut delta_raw = vec![0.0_f32; n_bins];
    for i in 1..n_bins {
        delta_raw[i] = (rms_raw[i] - rms_raw[i - 1]).max(0.0);
    }

    let max_wf = wf_peaks.iter().cloned().fold(1e-4_f32, f32::max);
    for v in &mut wf_peaks {
        *v = (*v / max_wf).clamp(0.0, 1.0);
    }

    AudioSummary {
        rms_bins: normalize_p95(&rms_raw),
        delta_bins: normalize_p95(&delta_raw),
        waveform_peaks: wf_peaks,
    }
}

pub fn extract_audio_segment_rms(path: &str, start_sec: f64, dur_sec: f64, bin_sec: f64) -> (Vec<f32>, Vec<f32>) {
    let dur = dur_sec.max(0.2);
    let n_bins = (dur / bin_sec.max(0.05)).ceil().max(1.0) as usize;
    let Ok(ffmpeg) = find_ffmpeg() else {
        return (vec![0.0; n_bins], vec![0.0; n_bins]);
    };
    let sr = 8000_usize;
    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-threads",
        "1",
        "-ss",
        &format!("{:.3}", start_sec.max(0.0)),
        "-t",
        &format!("{dur:.3}"),
        "-i",
        path,
        "-vn",
        "-sn",
        "-dn",
        "-ac",
        "1",
        "-ar",
        &sr.to_string(),
        "-f",
        "s16le",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let Ok(mut child) = cmd.spawn() else {
        return (vec![0.0; n_bins], vec![0.0; n_bins]);
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return (vec![0.0; n_bins], vec![0.0; n_bins]);
    };

    let hop = ((sr as f64) * bin_sec).round().max(1.0) as usize;
    let mut sum_sq = vec![0.0_f64; n_bins];
    let mut counts = vec![0_usize; n_bins];
    let mut buf = [0u8; 8192];
    let mut carry: Option<u8> = None;
    let mut sidx = 0_usize;

    while let Ok(n) = stdout.read(&mut buf) {
        if n == 0 {
            break;
        }
        let mut pos = 0_usize;
        if let Some(prev_b) = carry.take() {
            let s = i16::from_le_bytes([prev_b, buf[0]]) as f32 / 32768.0;
            let b = (sidx / hop).min(n_bins - 1);
            sum_sq[b] += (s * s) as f64;
            counts[b] += 1;
            sidx += 1;
            pos = 1;
        }
        while pos + 1 < n {
            let s = i16::from_le_bytes([buf[pos], buf[pos + 1]]) as f32 / 32768.0;
            let b = (sidx / hop).min(n_bins - 1);
            sum_sq[b] += (s * s) as f64;
            counts[b] += 1;
            sidx += 1;
            pos += 2;
        }
        if pos < n {
            carry = Some(buf[pos]);
        }
    }
    drop(stdout);
    let _ = child.wait();

    let mut rms = vec![0.0_f32; n_bins];
    for i in 0..n_bins {
        if counts[i] > 0 {
            rms[i] = (sum_sq[i] / counts[i] as f64).sqrt() as f32;
        }
    }
    let mut delta = vec![0.0_f32; n_bins];
    for i in 1..n_bins {
        delta[i] = (rms[i] - rms[i - 1]).max(0.0);
    }
    (normalize_p95(&rms), normalize_p95(&delta))
}

pub fn detect_music_beats(music_path: &str) -> Vec<f64> {
    let Ok(ffmpeg) = find_ffmpeg() else {
        return Vec::new();
    };
    let sr = 11025_usize;
    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-threads",
        "1",
        "-t",
        "300",
        "-i",
        music_path,
        "-vn",
        "-sn",
        "-dn",
        "-ac",
        "1",
        "-ar",
        &sr.to_string(),
        "-f",
        "s16le",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let Ok(mut child) = cmd.spawn() else {
        return Vec::new();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Vec::new();
    };

    let hop = sr / 25; // 40ms energy bins
    let mut energy = Vec::new();
    let mut acc_sq = 0.0_f64;
    let mut acc_cnt = 0_usize;
    let mut buf = [0u8; 8192];
    let mut carry: Option<u8> = None;

    while let Ok(n) = stdout.read(&mut buf) {
        if n == 0 {
            break;
        }
        let mut pos = 0_usize;
        if let Some(prev_b) = carry.take() {
            let s = i16::from_le_bytes([prev_b, buf[0]]) as f32 / 32768.0;
            acc_sq += (s * s) as f64;
            acc_cnt += 1;
            if acc_cnt >= hop {
                energy.push((acc_sq / acc_cnt as f64).sqrt() as f32);
                acc_sq = 0.0;
                acc_cnt = 0;
            }
            pos = 1;
        }
        while pos + 1 < n {
            let s = i16::from_le_bytes([buf[pos], buf[pos + 1]]) as f32 / 32768.0;
            acc_sq += (s * s) as f64;
            acc_cnt += 1;
            if acc_cnt >= hop {
                energy.push((acc_sq / acc_cnt as f64).sqrt() as f32);
                acc_sq = 0.0;
                acc_cnt = 0;
            }
            pos += 2;
        }
        if pos < n {
            carry = Some(buf[pos]);
        }
    }
    drop(stdout);
    let _ = child.wait();

    let n_bins = energy.len();
    if n_bins < 25 {
        return Vec::new();
    }
    let mut flux = vec![0.0_f32; n_bins];
    for i in 1..n_bins {
        flux[i] = (energy[i] - energy[i - 1]).max(0.0);
    }
    let mean = flux.iter().sum::<f32>() / n_bins.max(1) as f32;
    let std = (flux.iter().map(|&x| (x - mean) * (x - mean)).sum::<f32>() / n_bins.max(1) as f32).sqrt();
    let thresh = mean + 1.35 * std;

    let mut beats = Vec::new();
    let min_gap = 0.28_f64;
    for i in 1..n_bins.saturating_sub(1) {
        if flux[i] > thresh && flux[i] >= flux[i - 1] && flux[i] >= flux[i + 1] {
            let t = i as f64 * (hop as f64 / sr as f64);
            if beats.last().map(|&prev| t - prev >= min_gap).unwrap_or(true) {
                beats.push((t * 1000.0).round() / 1000.0);
            }
        }
    }
    beats
}

pub fn detect_silences(
    video_path: &str,
    clip_start: f64,
    clip_end: f64,
    threshold_db: f32,
    min_duration: f32,
) -> Vec<(f64, f64)> {
    let Ok(ffmpeg) = find_ffmpeg() else {
        return Vec::new();
    };
    let dur = (clip_end - clip_start).max(0.2);
    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-nostdin",
        "-threads",
        "1",
        "-ss",
        &format!("{clip_start:.3}"),
        "-t",
        &format!("{dur:.3}"),
        "-i",
        video_path,
        "-vn",
        "-sn",
        "-dn",
        "-af",
        &format!("silencedetect=noise={threshold_db:.1}dB:d={min_duration:.2}"),
        "-f",
        "null",
        "-",
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::piped());

    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stderr);
    let mut silences = Vec::new();
    let mut cur_start: Option<f64> = None;

    for line in text.lines() {
        if let Some(pos) = line.find("silence_start:") {
            let val_str = line[pos + 14..].split_whitespace().next().unwrap_or("");
            if let Ok(v) = val_str.parse::<f64>() {
                cur_start = Some(v.max(0.0));
            }
        } else if let Some(pos) = line.find("silence_end:") {
            let val_str = line[pos + 12..].split_whitespace().next().unwrap_or("");
            if let Ok(end_v) = val_str.parse::<f64>() {
                if let Some(st) = cur_start.take() {
                    if end_v > st + 0.05 {
                        silences.push((st, end_v.min(dur)));
                    }
                }
            }
        }
    }
    silences
}

pub fn compute_kept_segments(clip_dur: f64, silences: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if silences.is_empty() {
        return vec![(0.0, clip_dur)];
    }
    let mut kept = Vec::new();
    let mut cursor = 0.0_f64;
    let pad = 0.06_f64;
    for &(s, e) in silences {
        let seg_end = (s + pad).min(clip_dur);
        if seg_end > cursor + 0.12 {
            kept.push((cursor, seg_end));
        }
        cursor = (e - pad).max(cursor);
    }
    if clip_dur > cursor + 0.12 {
        kept.push((cursor, clip_dur));
    }
    if kept.is_empty() {
        vec![(0.0, clip_dur)]
    } else {
        kept
    }
}

pub fn cleanup_temp_work_dirs() {
    let wd = work_dir();
    let Ok(entries) = std::fs::read_dir(&wd) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "_sfx_library" || name == "_desktop_app_profile" || name == ".gitkeep" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
}

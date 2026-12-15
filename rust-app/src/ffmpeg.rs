use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::models::ProjectMeta;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

static NVENC_CACHE: OnceLock<bool> = OnceLock::new();

pub fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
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

pub fn extract_pcm_samples(path: &str, sample_rate: u32) -> Vec<f32> {
    let Ok(ffmpeg) = find_ffmpeg() else {
        return Vec::new();
    };
    let mut cmd = Command::new(ffmpeg);
    no_window(&mut cmd);
    cmd.args([
        "-i",
        path,
        "-vn",
        "-ac",
        "1",
        "-ar",
        &sample_rate.to_string(),
        "-f",
        "s16le",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    if !out.status.success() || out.stdout.len() < 2 {
        return Vec::new();
    }
    let mut samples = Vec::with_capacity(out.stdout.len() / 2);
    for chunk in out.stdout.chunks_exact(2) {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]);
        samples.push(s as f32 / 32768.0);
    }
    samples
}

pub fn extract_waveform_peaks(path: &str, num_bins: usize) -> Vec<f32> {
    let bins = num_bins.clamp(60, 1400);
    let samples = extract_pcm_samples(path, 8000);
    if samples.is_empty() {
        return vec![0.0; bins];
    }
    let step = (samples.len() / bins).max(1);
    let mut peaks = Vec::with_capacity(bins);
    let mut max_p = 1e-4_f32;
    for i in 0..bins {
        let s = i * step;
        if s >= samples.len() {
            peaks.push(0.0);
            continue;
        }
        let e = ((i + 1) * step).min(samples.len());
        let mut p = 0.0_f32;
        for &v in &samples[s..e] {
            let av = v.abs();
            if av > p {
                p = av;
            }
        }
        if p > max_p {
            max_p = p;
        }
        peaks.push(p);
    }
    for v in &mut peaks {
        *v = (*v / max_p).clamp(0.0, 1.0);
    }
    peaks
}

pub fn detect_music_beats(music_path: &str) -> Vec<f64> {
    let sr = 11025_usize;
    let samples = extract_pcm_samples(music_path, sr as u32);
    if samples.len() < sr {
        return Vec::new();
    }
    let hop = sr / 25; // 40ms energy bins
    let n_bins = samples.len() / hop;
    let mut energy = Vec::with_capacity(n_bins);
    for i in 0..n_bins {
        let slice = &samples[i * hop..(i + 1) * hop];
        let rms = (slice.iter().map(|&x| x * x).sum::<f32>() / slice.len() as f32).sqrt();
        energy.push(rms);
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
    no_window(&mut cmd);
    cmd.args([
        "-ss",
        &format!("{clip_start:.3}"),
        "-t",
        &format!("{dur:.3}"),
        "-i",
        video_path,
        "-vn",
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

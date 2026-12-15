use std::f32::consts::PI;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::ffmpeg::{background_cmd, detect_music_beats, find_ffmpeg, work_dir};
use crate::models::SfxMarker;

pub const SFX_CATALOG: &[(&str, &str)] = &[
    ("whoosh", "Whoosh (свист перехода)"),
    ("pop", "Pop (текст/акцент)"),
    ("riser", "Riser (нарастание)"),
    ("boom", "Boom (удар баса)"),
    ("braaam", "Braaam (кино-бас AAA)"),
    ("sub_drop", "Sub-Drop (глубокий дроп)"),
    ("impact_hit", "Impact Hit (резкий удар)"),
    ("heartbeat", "Heartbeat (пульс напряжения)"),
    ("glitch", "Glitch (цифровой сбой)"),
    ("shutter", "Shutter (затвор камеры)"),
];

#[derive(Debug, Clone)]
pub struct MusicalAnalysis {
    pub root_hz: f32,
    pub key_label: String,
    pub bpm: f32,
}

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

// Krumhansl-Schmuckler pitch-class key profiles
const MAJOR_PROFILE: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn goertzel_power(samples: &[f32], sr: f32, target_hz: f32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let omega = 2.0 * PI * target_hz / sr;
    let coeff = 2.0 * omega.cos();
    let mut s1 = 0.0_f32;
    let mut s2 = 0.0_f32;
    for &x in samples {
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0)
}

/// Analyzes pitch class distribution & BPM directly from mono PCM samples (pure offline helper).
pub fn analyze_key_and_bpm_from_samples(samples: &[f32], sr: f32, beats: &[f64]) -> MusicalAnalysis {
    let mut chroma = [0.0_f32; 12];
    if !samples.is_empty() {
        let chunk_len = samples.len().min(32768);
        let slice = &samples[..chunk_len];
        for pc in 0..12 {
            // Check octaves 2, 3, 4 (MIDI 36..71 -> 65Hz..500Hz bass/harmonic region)
            let mut sum_p = 0.0_f32;
            for oct in [2_i32, 3, 4] {
                let midi = (oct + 1) * 12 + pc as i32;
                let freq = 440.0 * 2.0_f32.powf((midi - 69) as f32 / 12.0);
                sum_p += goertzel_power(slice, sr, freq).sqrt();
            }
            chroma[pc] = sum_p;
        }
    }

    let chroma_sum: f32 = chroma.iter().sum();
    let (best_pc, is_minor) = if chroma_sum <= 1e-5 {
        (9_usize, true) // fallback A minor
    } else {
        let mut best_score = f32::NEG_INFINITY;
        let mut best = (9_usize, true);
        for root in 0..12 {
            let mut maj_sc = 0.0_f32;
            let mut min_sc = 0.0_f32;
            for i in 0..12 {
                let c = chroma[(root + i) % 12];
                maj_sc += c * MAJOR_PROFILE[i];
                min_sc += c * MINOR_PROFILE[i];
            }
            if maj_sc > best_score {
                best_score = maj_sc;
                best = (root, false);
            }
            if min_sc > best_score {
                best_score = min_sc;
                best = (root, true);
            }
        }
        best
    };

    // Sub-bass tonic frequency in 41.2 Hz (E1) .. 77.8 Hz (D#2) range for trailer brass/sub-drops
    let midi_bass = 28 + ((best_pc as i32 + 8) % 12);
    let root_hz = ((440.0 * 2.0_f32.powf((midi_bass - 69) as f32 / 12.0)) * 10.0).round() / 10.0;
    let key_label = format!(
        "{} {}",
        NOTE_NAMES[best_pc],
        if is_minor { "Minor" } else { "Major" }
    );

    let bpm = if beats.len() >= 4 {
        let mut ints: Vec<f64> = beats
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|&d| (0.28..=1.2).contains(&d))
            .collect();
        ints.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        if let Some(&med) = ints.get(ints.len() / 2) {
            ((60.0 / med) as f32).round().clamp(70.0, 175.0)
        } else {
            120.0
        }
    } else {
        120.0
    };

    MusicalAnalysis {
        root_hz,
        key_label,
        bpm,
    }
}

pub fn detect_music_key_and_bpm(music_path: &str) -> Result<MusicalAnalysis, String> {
    let ffmpeg = find_ffmpeg()?;
    let sr = 16000_usize;
    let mut cmd = Command::new(ffmpeg);
    background_cmd(&mut cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-threads",
        "1",
        "-t",
        "45",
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

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Ошибка запуска анализатора тональности: {e}"))?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Не удалось прочитать аудиопоток".to_string());
    };

    let mut raw = Vec::new();
    let _ = stdout.read_to_end(&mut raw);
    let _ = child.wait();

    let mut samples = Vec::with_capacity(raw.len() / 2);
    for ch in raw.chunks_exact(2) {
        samples.push(i16::from_le_bytes([ch[0], ch[1]]) as f32 / 32768.0);
    }

    let beats = detect_music_beats(music_path);
    Ok(analyze_key_and_bpm_from_samples(&samples, sr as f32, &beats))
}

fn write_wav_mono(path: &Path, samples: &[f32], sr: u32) -> Result<PathBuf, String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut w = BufWriter::new(file);
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = sr * 2;
    w.write_all(b"RIFF").map_err(|e| e.to_string())?;
    w.write_all(&(36 + data_bytes).to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(b"WAVEfmt ").map_err(|e| e.to_string())?;
    w.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&sr.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&byte_rate.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&2u16.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&16u16.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(b"data").map_err(|e| e.to_string())?;
    w.write_all(&data_bytes.to_le_bytes()).map_err(|e| e.to_string())?;
    for &s in samples {
        let pcm = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        w.write_all(&pcm.to_le_bytes()).map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())?;
    Ok(path.to_path_buf())
}

fn next_rand(seed: &mut u64) -> f32 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    let bits = ((*seed >> 33) as u32) as f32 / (u32::MAX as f32);
    bits * 2.0 - 1.0
}

fn synth_sfx_samples(name: &str, root_hz: Option<f32>, bpm: Option<f32>) -> Vec<f32> {
    let sr = 48000_usize;
    let mut seed = 42_u64;
    let mut samples: Vec<f32> = Vec::new();
    let f_base = root_hz.filter(|&f| f >= 30.0 && f <= 160.0);
    let beat_sec = bpm.filter(|&b| b >= 60.0).map(|b| 60.0 / b).unwrap_or(0.5);

    match name {
        "whoosh" => {
            let dur = (beat_sec * 1.1).clamp(0.38, 0.75);
            let n = (sr as f32 * dur) as usize;
            let mut lp = 0.0_f32;
            let sweep_base = f_base.map(|f| f * 3.0).unwrap_or(160.0);
            samples.reserve(n);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let noise = next_rand(&mut seed);
                lp = lp * 0.86 + noise * 0.14;
                let env = (PI * (t / dur)).sin().powf(1.8);
                let sweep = (2.0 * PI * (sweep_base + 520.0 * (PI * t / dur).sin()) * t).sin() * 0.24;
                samples.push((lp * 2.1 + sweep) * env * 0.85);
            }
        }
        "pop" => {
            let dur = 0.14_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            let tail = f_base.map(|f| f * 4.0).unwrap_or(180.0);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = tail * 4.0 * (-t * 18.0).exp() + tail;
                phase += 2.0 * PI * freq / sr as f32;
                let env = (-t * 28.0).exp() * (1.0 - (-t * 400.0).exp());
                samples.push(phase.sin() * env * 0.92);
            }
        }
        "riser" => {
            let dur = (beat_sec * 3.0).clamp(1.0, 2.2);
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            let mut lp = 0.0_f32;
            let f_start = f_base.map(|f| f * 2.0).unwrap_or(120.0);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let frac = t / dur;
                let freq = f_start * 8.0_f32.powf(frac);
                phase += 2.0 * PI * freq / sr as f32;
                lp = lp * 0.8 + next_rand(&mut seed) * 0.2;
                let env = frac.powf(2.2) * ((dur - t) / 0.04).clamp(0.0, 1.0);
                samples.push((0.55 * phase.sin() + 0.35 * lp) * env * 0.85);
            }
        }
        "boom" => {
            let dur = 0.95_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            let f_end = f_base.unwrap_or(34.0);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = 115.0 * (-t * 7.5).exp() + f_end;
                phase += 2.0 * PI * freq / sr as f32;
                let click = next_rand(&mut seed) * (-t * 55.0).exp() * 0.4;
                let env = (-t * 4.2).exp() * (1.0 - (-t * 350.0).exp());
                samples.push(((phase.sin() * 1.4 + click) * env).tanh() * 0.92);
            }
        }
        "braaam" => {
            let dur = 2.1_f32;
            let n = (sr as f32 * dur) as usize;
            let mut lp = 0.0_f32;
            let f0 = f_base.unwrap_or(54.0);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                // Root + Octave + Perfect Fifth + 3rd Octave harmonic shimmer
                let harm = (2.0 * PI * f0 * t).sin()
                    + 0.72 * (2.0 * PI * (f0 * 2.005) * t).sin()
                    + 0.55 * (2.0 * PI * (f0 * 2.996) * t).sin()
                    + 0.35 * (2.0 * PI * (f0 * 4.01) * t).sin();
                lp = lp * 0.84 + next_rand(&mut seed) * 0.16;
                let env = (1.0 - (-t * 18.0).exp()) * (-(t - 0.35).max(0.0) * 1.45).exp();
                samples.push((harm * 0.65 + lp * 0.35 * 1.6).tanh() * env * 0.92);
            }
        }
        "sub_drop" => {
            let dur = 1.65_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            let f_end = f_base.map(|f| (f * 0.75).max(28.0)).unwrap_or(32.0);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = 135.0 * (-t * 4.8).exp() + f_end;
                phase += 2.0 * PI * freq / sr as f32;
                let env = (1.0 - (-t * 120.0).exp()) * (-t * 1.85).exp();
                samples.push((phase.sin() * 1.35).tanh() * env * 0.94);
            }
        }
        "impact_hit" => {
            let dur = 0.75_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            let f_end = f_base.unwrap_or(42.0);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = 160.0 * (-t * 14.0).exp() + f_end;
                phase += 2.0 * PI * freq / sr as f32;
                let crack = next_rand(&mut seed) * (-t * 48.0).exp() * 0.55;
                let body = phase.sin() * (-t * 5.2).exp();
                let env = 1.0 - (-t * 500.0).exp();
                samples.push(((body * 1.3 + crack) * env).tanh() * 0.92);
            }
        }
        "heartbeat" => {
            let dur = (beat_sec * 2.5).clamp(0.9, 1.5);
            let n = (sr as f32 * dur) as usize;
            let f_hb = f_base.unwrap_or(58.0);
            let p2_t = (beat_sec * 0.45).clamp(0.20, 0.36);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let p1 = (-((t - 0.14) / 0.055).powi(2)).exp() * (2.0 * PI * f_hb * t).sin();
                let p2 = 0.75 * (-((t - p2_t) / 0.055).powi(2)).exp() * (2.0 * PI * (f_hb * 0.86) * t).sin();
                samples.push(((p1 + p2) * 1.7).tanh() * 0.90);
            }
        }
        "glitch" => {
            let dur = (beat_sec * 0.6).clamp(0.22, 0.42);
            let n = (sr as f32 * dur) as usize;
            let rate = (bpm.unwrap_or(120.0) / 60.0) * 16.0;
            let pitch = f_base.map(|f| f * 8.0).unwrap_or(420.0);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let gate = if ((t * rate).floor() as i32) % 2 == 0 { 1.0 } else { 0.0 };
                let carrier = (2.0 * PI * (pitch + 900.0 * (2.0 * PI * rate * 0.5 * t).sin()) * t)
                    .sin()
                    .signum();
                let env = (-t * 5.0).exp() * gate;
                samples.push((0.5 * carrier + 0.4 * next_rand(&mut seed)) * env * 0.72);
            }
        }
        _ => {
            let dur = 0.22_f32;
            let n = (sr as f32 * dur) as usize;
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let nval = next_rand(&mut seed);
                let c1 = if t >= 0.015 { (-((t - 0.025) / 0.008).powi(2)).exp() } else { 0.0 };
                let c2 = if t >= 0.075 { 0.75 * (-((t - 0.085) / 0.010).powi(2)).exp() } else { 0.0 };
                let tone = (2.0 * PI * 1600.0 * t).sin() * 0.35;
                samples.push((nval * 0.85 + tone) * (c1 + c2) * 0.9);
            }
        }
    }
    samples
}

pub fn ensure_sfx_file(name: &str) -> Result<PathBuf, String> {
    let sfx_dir = work_dir().join("_sfx_library");
    let out_path = sfx_dir.join(format!("{name}.wav"));
    if out_path.is_file() && out_path.metadata().map(|m| m.len() > 1000).unwrap_or(false) {
        return Ok(out_path);
    }
    let samples = synth_sfx_samples(name, None, None);
    write_wav_mono(&out_path, &samples, 48000)
}

pub fn ensure_tuned_sfx_file(name: &str, root_hz: f32, bpm: f32) -> Result<PathBuf, String> {
    let hz_tag = (root_hz.round() as u32).clamp(28, 220);
    let bpm_tag = (bpm.round() as u32).clamp(60, 200);
    let sfx_dir = work_dir().join("_sfx_library");
    let out_path = sfx_dir.join(format!("tuned_{name}_{hz_tag}hz_{bpm_tag}bpm.wav"));
    if out_path.is_file() && out_path.metadata().map(|m| m.len() > 1000).unwrap_or(false) {
        return Ok(out_path);
    }
    let samples = synth_sfx_samples(name, Some(root_hz), Some(bpm));
    write_wav_mono(&out_path, &samples, 48000)
}

pub fn generate_auto_foley_markers(
    clip_start: f64,
    clip_end: f64,
    has_banner: bool,
    beats: &[f64],
    peaks: &[f32],
    total_dur: f64,
) -> Vec<SfxMarker> {
    let mut markers = Vec::new();
    let dur = (clip_end - clip_start).max(1.0);

    // 1. Opening Hook Hit
    markers.push(SfxMarker {
        id: "foley_intro".to_string(),
        name: "impact_hit".to_string(),
        time: (clip_start + 0.05).min(clip_end),
        volume: 0.72,
    });

    // 2. Title / Banner Pop
    if has_banner && dur >= 1.5 {
        markers.push(SfxMarker {
            id: "foley_pop".to_string(),
            name: "pop".to_string(),
            time: (clip_start + 0.28).min(clip_end),
            volume: 0.65,
        });
    }

    // 3. Peak Energy Drops snapped to beats if available
    let mut best_peak_t = clip_start + dur * 0.45;
    if !peaks.is_empty() && total_dur > 0.1 {
        let mut max_p = 0.0_f32;
        for (i, &pk) in peaks.iter().enumerate() {
            let t = (i as f64 / peaks.len() as f64) * total_dur;
            if t > clip_start + 2.0 && t < clip_end - 1.2 && pk > max_p {
                max_p = pk;
                best_peak_t = t;
            }
        }
    }
    if let Some(&b) = beats.iter().min_by(|a, b| {
        ((**a - best_peak_t).abs())
            .partial_cmp(&((**b - best_peak_t).abs()))
            .unwrap_or(std::cmp::Ordering::Equal)
    }) {
        if b > clip_start + 1.8 && b < clip_end - 0.8 {
            best_peak_t = b;
        }
    }

    if dur >= 4.0 && best_peak_t > clip_start + 1.6 {
        markers.push(SfxMarker {
            id: "foley_riser".to_string(),
            name: "riser".to_string(),
            time: (best_peak_t - 1.35).max(clip_start + 0.35),
            volume: 0.60,
        });
        markers.push(SfxMarker {
            id: "foley_drop".to_string(),
            name: "sub_drop".to_string(),
            time: best_peak_t,
            volume: 0.78,
        });
    }

    markers
}

pub fn play_sfx_preview(name: &str, root_hz: f32, bpm: f32) {
    let name_owned = name.to_string();
    std::thread::spawn(move || {
        let path_res = if root_hz > 20.0 {
            ensure_tuned_sfx_file(&name_owned, root_hz, bpm.max(60.0))
        } else {
            ensure_sfx_file(&name_owned)
        };
        let Ok(path) = path_res else {
            return;
        };
        let Ok((_stream, handle)) = rodio::OutputStream::try_default() else {
            return;
        };
        let Ok(file) = File::open(path) else {
            return;
        };
        if let Ok(sink) = rodio::Sink::try_new(&handle) {
            if let Ok(dec) = rodio::Decoder::new(std::io::BufReader::new(file)) {
                sink.append(dec);
                sink.sleep_until_end();
            }
        }
    });
}

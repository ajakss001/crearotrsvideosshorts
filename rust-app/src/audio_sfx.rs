use std::f32::consts::PI;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use crate::ffmpeg::work_dir;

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

pub fn ensure_sfx_file(name: &str) -> Result<PathBuf, String> {
    let sfx_dir = work_dir().join("_sfx_library");
    let out_path = sfx_dir.join(format!("{name}.wav"));
    if out_path.is_file() && out_path.metadata().map(|m| m.len() > 1000).unwrap_or(false) {
        return Ok(out_path);
    }

    let sr = 48000_usize;
    let mut seed = 42_u64;
    let mut samples: Vec<f32> = Vec::new();

    match name {
        "whoosh" => {
            let dur = 0.55_f32;
            let n = (sr as f32 * dur) as usize;
            let mut lp = 0.0_f32;
            samples.reserve(n);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let noise = next_rand(&mut seed);
                lp = lp * 0.86 + noise * 0.14;
                let env = (PI * (t / dur)).sin().powf(1.8);
                let sweep = (2.0 * PI * (160.0 + 520.0 * (PI * t / dur).sin()) * t).sin() * 0.22;
                samples.push((lp * 2.1 + sweep) * env * 0.85);
            }
        }
        "pop" => {
            let dur = 0.14_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = 760.0 * (-t * 18.0).exp() + 180.0;
                phase += 2.0 * PI * freq / sr as f32;
                let env = (-t * 28.0).exp() * (1.0 - (-t * 400.0).exp());
                samples.push(phase.sin() * env * 0.92);
            }
        }
        "riser" => {
            let dur = 1.4_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            let mut lp = 0.0_f32;
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let frac = t / dur;
                let freq = 120.0 * 6.5_f32.powf(frac);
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
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = 115.0 * (-t * 7.5).exp() + 34.0;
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
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let f0 = 54.0_f32;
                let harm = (2.0 * PI * f0 * t).sin()
                    + 0.72 * (2.0 * PI * (f0 * 2.005) * t).sin()
                    + 0.55 * (2.0 * PI * (f0 * 3.01) * t).sin()
                    + 0.35 * (2.0 * PI * (f0 * 4.98) * t).sin();
                lp = lp * 0.84 + next_rand(&mut seed) * 0.16;
                let env = (1.0 - (-t * 18.0).exp()) * (-(t - 0.35).max(0.0) * 1.45).exp();
                samples.push((harm * 0.65 + lp * 0.35 * 1.6).tanh() * env * 0.92);
            }
        }
        "sub_drop" => {
            let dur = 1.65_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = 135.0 * (-t * 4.8).exp() + 32.0;
                phase += 2.0 * PI * freq / sr as f32;
                let env = (1.0 - (-t * 120.0).exp()) * (-t * 1.85).exp();
                samples.push((phase.sin() * 1.35).tanh() * env * 0.94);
            }
        }
        "impact_hit" => {
            let dur = 0.75_f32;
            let n = (sr as f32 * dur) as usize;
            let mut phase = 0.0_f32;
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let freq = 160.0 * (-t * 14.0).exp() + 42.0;
                phase += 2.0 * PI * freq / sr as f32;
                let crack = next_rand(&mut seed) * (-t * 48.0).exp() * 0.55;
                let body = phase.sin() * (-t * 5.2).exp();
                let env = 1.0 - (-t * 500.0).exp();
                samples.push(((body * 1.3 + crack) * env).tanh() * 0.92);
            }
        }
        "heartbeat" => {
            let dur = 1.25_f32;
            let n = (sr as f32 * dur) as usize;
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let p1 = (-((t - 0.14) / 0.055).powi(2)).exp() * (2.0 * PI * 58.0 * t).sin();
                let p2 = 0.75 * (-((t - 0.36) / 0.055).powi(2)).exp() * (2.0 * PI * 50.0 * t).sin();
                samples.push(((p1 + p2) * 1.7).tanh() * 0.90);
            }
        }
        "glitch" => {
            let dur = 0.28_f32;
            let n = (sr as f32 * dur) as usize;
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let gate = if ((t * 42.0).floor() as i32) % 2 == 0 { 1.0 } else { 0.0 };
                let carrier = (2.0 * PI * (420.0 + 900.0 * (2.0 * PI * 24.0 * t).sin()) * t).sin().signum();
                let env = (-t * 5.0).exp() * gate;
                samples.push((0.5 * carrier + 0.4 * next_rand(&mut seed)) * env * 0.72);
            }
        }
        _ => {
            // shutter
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

    write_wav_mono(&out_path, &samples, sr as u32)
}

pub fn play_sfx_preview(name: &str) {
    let name_owned = name.to_string();
    std::thread::spawn(move || {
        let Ok(path) = ensure_sfx_file(&name_owned) else {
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

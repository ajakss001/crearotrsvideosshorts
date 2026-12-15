use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::audio_sfx::{ensure_sfx_file, ensure_tuned_sfx_file};
use crate::ffmpeg::{background_cmd, find_ffmpeg, nvenc_available, output_dir, work_dir};
use crate::models::{
    AspectRatio, ClipItem, EffectsSettings, HookMatrixSettings, PublishPackOptions, SubtitleWord,
};
use crate::renderer::{
    build_limiter_filter, build_lumetri_filters, build_voice_mastering_filters,
    render_clip_internal, run_ffmpeg_with_progress, sanitize_name, RenderConfig, RenderControl,
};
use crate::subtitles::{generate_banner_ass, generate_subtitles_ass};

pub fn extract_best_thumbnails(
    video_path: &str,
    clip_start: f64,
    clip_end: f64,
    banner_fx: Option<&EffectsSettings>,
    out_dir: &Path,
    count: usize,
) -> Result<Vec<PathBuf>, String> {
    let ffmpeg = find_ffmpeg()?;
    std::fs::create_dir_all(out_dir).map_err(|e| format!("Ошибка папки обложек: {e}"))?;

    let dur = (clip_end - clip_start).max(0.5);
    let w = 160_usize;
    let h = 90_usize;
    let sample_fps = 2.0_f64;
    let frame_bytes = w * h;

    let mut cmd = Command::new(&ffmpeg);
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

    let mut scored: Vec<(f64, f32)> = Vec::new();
    if let Ok(mut child) = cmd.spawn() {
        if let Some(mut stdout) = child.stdout.take() {
            let mut curr = vec![0_u8; frame_bytes];
            let mut prev = vec![0_u8; frame_bytes];
            let mut has_prev = false;
            let mut idx = 0_usize;

            while stdout.read_exact(&mut curr).is_ok() {
                let t_abs = clip_start + (idx as f64 / sample_fps);
                let mut sum_l = 0.0_f64;
                let mut sum_sq = 0.0_f64;
                let mut grad = 0.0_f32;
                for y in 0..h - 1 {
                    let row = y * w;
                    for x in 0..w - 1 {
                        let c = curr[row + x] as f32;
                        sum_l += c as f64;
                        sum_sq += (c * c) as f64;
                        grad += (curr[row + x + 1] as f32 - c).abs()
                            + (curr[row + w + x] as f32 - c).abs();
                    }
                }
                let mean = sum_l / frame_bytes as f64;
                let std = (sum_sq / frame_bytes as f64 - mean * mean).max(0.0).sqrt() as f32;
                let sharp = grad / frame_bytes as f32;
                let luma_ok = if mean > 18.0 && mean < 238.0 { 1.0 } else { 0.35 };
                let blur_pen = if has_prev {
                    let mut mad = 0.0_f32;
                    for k in 0..frame_bytes {
                        mad += (curr[k] as f32 - prev[k] as f32).abs();
                    }
                    let mad_avg = mad / frame_bytes as f32;
                    if mad_avg > 38.0 { 0.6 } else { 1.0 }
                } else {
                    1.0
                };
                scored.push((t_abs, sharp * (0.4 + std / 42.0) * luma_ok * blur_pen));
                std::mem::swap(&mut curr, &mut prev);
                has_prev = true;
                idx += 1;
            }
            drop(stdout);
        }
        let _ = child.wait();
    }

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let min_gap = ((dur / (count.max(1) as f64 + 1.0)).max(0.4)).min(3.5);
    let mut picks: Vec<f64> = Vec::new();
    for (t, _) in scored {
        if picks.iter().all(|&p| (p - t).abs() >= min_gap) {
            picks.push(t);
            if picks.len() >= count.max(1) {
                break;
            }
        }
    }
    while picks.len() < count.max(1) {
        let frac = (picks.len() + 1) as f64 / (count.max(1) + 1) as f64;
        picks.push(clip_start + dur * frac);
    }

    let banner_ass = if let Some(fx) = banner_fx.filter(|f| !f.banner_text.trim().is_empty()) {
        let p = out_dir.join("_thumb_banner.ass");
        let _ = generate_banner_ass(fx, 1.0, &p, 1080, 1920);
        Some(p)
    } else {
        None
    };

    let mut result_paths = Vec::new();
    for (i, t) in picks.into_iter().enumerate() {
        let name = format!("thumb_{:02}.png", i + 1);
        let out_png = out_dir.join(&name);
        let mut vf = vec![
            "scale=1080:1920:force_original_aspect_ratio=increase".to_string(),
            "crop=1080:1920".to_string(),
            "cas=strength=0.25".to_string(),
        ];
        if banner_ass.is_some() {
            vf.push("ass=_thumb_banner.ass".to_string());
        }
        let mut tcmd = Command::new(&ffmpeg);
        background_cmd(&mut tcmd);
        tcmd.args([
            "-y",
            "-nostdin",
            "-loglevel",
            "error",
            "-threads",
            "2",
            "-ss",
            &format!("{t:.3}"),
            "-i",
            video_path,
            "-frames:v",
            "1",
            "-vf",
            &vf.join(","),
            &name,
        ])
        .current_dir(out_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if tcmd.status().map(|s| s.success()).unwrap_or(false) && out_png.is_file() {
            result_paths.push(out_png);
        }
    }

    if let Some(ass) = banner_ass {
        let _ = std::fs::remove_file(ass);
    }
    Ok(result_paths)
}

pub fn render_publish_pack(
    job_id: &str,
    clip: &ClipItem,
    cfg: &RenderConfig,
    opts: &PublishPackOptions,
    ctrl: &RenderControl,
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<Vec<String>, String> {
    let mut aspects: Vec<(AspectRatio, &str, String)> = Vec::new();
    if opts.export_9x16 {
        aspects.push((AspectRatio::Vertical9x16, "9x16", "01_TikTok_Shorts_9x16.mp4".to_string()));
    }
    if opts.export_16x9 {
        aspects.push((AspectRatio::Horizontal16x9, "16x9", "02_YouTube_16x9.mp4".to_string()));
    }
    if opts.export_1x1 {
        aspects.push((AspectRatio::Square1x1, "1x1", "03_Square_1x1.mp4".to_string()));
    }
    if aspects.is_empty() && !opts.export_thumbnails {
        return Err("Выберите хотя бы один формат или обложки для пакета публикации.".to_string());
    }

    let folder_name = format!("pack_{}", &job_id[..6.min(job_id.len())]);
    let pack_out_dir = output_dir().join(&folder_name);
    std::fs::create_dir_all(&pack_out_dir).map_err(|e| format!("Ошибка создания папки пакета: {e}"))?;

    let mut rel_outputs = Vec::new();
    let clip_start = clip.start.max(0.0);
    let clip_end = clip.end.min(cfg.project.duration);
    let clip_dur = (clip_end - clip_start).max(0.2);

    if !aspects.is_empty() {
        let ffmpeg = find_ffmpeg()?;
        let pack_work = work_dir().join(job_id).join("pack");
        std::fs::create_dir_all(&pack_work).map_err(|e| e.to_string())?;

        let target_fps = if cfg.crop.upscale_4k { 60 } else { cfg.crop.fps.max(30) };
        let gop = target_fps * 2;
        let speed = cfg.effects.speed.clamp(0.5, 2.0);
        let out_duration = (clip_dur / speed as f64).max(0.2);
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

        let mut filter_parts = Vec::new();
        let n_out = aspects.len();
        if n_out > 1 {
            let splits: String = (0..n_out).map(|i| format!("[vin_{i}]")).collect();
            filter_parts.push(format!("[0:v]split={n_out}{splits}"));
        }

        let x_ratio = (cfg.crop.x_offset + 1.0) * 0.5;
        let y_ratio = (cfg.crop.y_offset + 1.0) * 0.5;
        let zoom = cfg.crop.zoom.max(1.0);
        let lumetri = build_lumetri_filters(&cfg.effects, &pack_work);

        for (i, (ar, tag, _)) in aspects.iter().enumerate() {
            let (base_w, base_h, out_w, out_h) = ar.dims(cfg.crop.upscale_4k);
            let vin = if n_out > 1 { format!("[vin_{i}]") } else { "[0:v]".to_string() };
            let mut vf = vec![
                format!(
                    "{vin}scale=w='if(gte(iw/ih,{base_w}/{base_h}),-2,{base_w})':h='if(gte(iw/ih,{base_w}/{base_h}),{base_h},-2)'"
                ),
            ];
            if zoom > 1.01 {
                vf.push(format!("scale=w='trunc(iw*{zoom:.3}/2)*2':h='trunc(ih*{zoom:.3}/2)*2'"));
            }
            vf.push(format!(
                "crop={base_w}:{base_h}:x='(iw-{base_w})*{x_ratio:.4}':y='(ih-{base_h})*{y_ratio:.4}'"
            ));
            if cfg.crop.mirror {
                vf.push("hflip".to_string());
            }
            if (speed - 1.0).abs() > 0.01 {
                vf.push(format!("setpts=PTS/{speed:.4}"));
            }
            vf.push(format!("fps={target_fps}:round=near"));
            if cfg.effects.color_grade {
                vf.push("eq=contrast=1.05:brightness=0.02:gamma=1.05:saturation=1.14".to_string());
            }
            vf.extend(lumetri.clone());
            if cfg.crop.upscale_4k {
                vf.push(format!("scale={out_w}:{out_h}:flags=lanczos+accurate_rnd+full_chroma_int"));
            }
            if cfg.subtitles.enabled && !clip_words.is_empty() {
                let s_name = format!("subs_{tag}.ass");
                generate_subtitles_ass(&clip_words, &cfg.subtitles, &pack_work.join(&s_name), base_w, base_h)?;
                vf.push(format!("ass={s_name}"));
            }
            if !cfg.effects.banner_text.trim().is_empty() {
                let b_name = format!("banner_{tag}.ass");
                generate_banner_ass(&cfg.effects, out_duration, &pack_work.join(&b_name), base_w, base_h)?;
                vf.push(format!("ass={b_name}"));
            }
            if cfg.effects.anti_compression {
                vf.push("gradfun=strength=1.2:radius=16,noise=alls=3:allf=t+u,cas=strength=0.22".to_string());
            }
            vf.push(format!("setpts=N/({target_fps}*TB),format=yuv420p[vout_{i}]"));
            filter_parts.push(vf.join(","));
        }

        // Single shared audio chain
        let voice_vol = cfg.audio.voice_volume;
        let voice_muted = !cfg.project.has_audio || voice_vol <= 0.005;
        let mut a_cur = if voice_muted {
            filter_parts.push(format!(
                "anullsrc=channel_layout=stereo:sample_rate=44100:d={out_duration:.3}[asilent]"
            ));
            "[asilent]".to_string()
        } else {
            let mut cur = "[0:a]".to_string();
            if (speed - 1.0).abs() > 0.01 {
                filter_parts.push(format!("{cur}atempo={speed:.4}[aspeed]"));
                cur = "[aspeed]".to_string();
            }
            let master = build_voice_mastering_filters(&cfg.audio);
            if !master.is_empty() {
                filter_parts.push(format!("{cur}{}[amast]", master.join(",")));
                cur = "[amast]".to_string();
            }
            if (voice_vol - 1.0).abs() > 0.01 {
                filter_parts.push(format!("{cur}volume={voice_vol:.3}[avol]"));
                cur = "[avol]".to_string();
            }
            if cfg.audio.loudnorm {
                filter_parts.push(format!("{cur}loudnorm=I=-14:TP=-1.0:LRA=11,aresample=48000,asetpts=N/SR/TB[avoice]"));
                cur = "[avoice]".to_string();
            }
            cur
        };

        let music_path = cfg.audio.music_path.as_ref().map(PathBuf::from).filter(|p| p.is_file());
        let mut next_in = 1_usize;
        if let Some(ref _mp) = music_path {
            let m_idx = next_in;
            next_in += 1;
            filter_parts.push(format!("[{m_idx}:a]volume={:.3}[amusic]", cfg.audio.music_volume));
            if cfg.audio.ducking && !voice_muted {
                filter_parts.push(format!(
                    "{a_cur}asplit=2[am1][amsc];[amusic][amsc]sidechaincompress=threshold=0.04:ratio=4:attack=25:release=250[amduck];[am1][amduck]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amix]"
                ));
            } else {
                filter_parts.push(format!(
                    "{a_cur}[amusic]amix=inputs=2:duration=first:dropout_transition=2:normalize=0[amix]"
                ));
            }
            a_cur = "[amix]".to_string();
        }

        let mut active_sfx = Vec::new();
        for mk in &cfg.audio.sfx_markers {
            if mk.time >= clip_start - 0.05 && mk.time <= clip_end + 0.05 {
                let rel = ((mk.time - clip_start).max(0.0) / speed as f64).min(out_duration);
                let sfx_res = if cfg.audio.tuned_sfx_root_hz > 20.0 {
                    ensure_tuned_sfx_file(&mk.name, cfg.audio.tuned_sfx_root_hz, cfg.audio.tuned_sfx_bpm.max(60.0))
                } else {
                    ensure_sfx_file(&mk.name)
                };
                if let Ok(wav) = sfx_res {
                    active_sfx.push((wav, rel, mk.volume));
                }
            }
        }
        if !active_sfx.is_empty() {
            let mut mix = vec![a_cur];
            for (k, (_, rt, vol)) in active_sfx.iter().enumerate() {
                let s_idx = next_in;
                next_in += 1;
                let dms = (rt * 1000.0).round().max(0.0) as u64;
                filter_parts.push(format!("[{s_idx}:a]aresample=48000,adelay={dms}:all=1,volume={vol:.2}[psfx{k}]"));
                mix.push(format!("[psfx{k}]"));
            }
            filter_parts.push(format!(
                "{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0[asfx]",
                mix.join(""),
                mix.len()
            ));
            a_cur = "[asfx]".to_string();
        }

        if let Some(lim) = build_limiter_filter(&cfg.audio) {
            filter_parts.push(format!("{a_cur}{lim}[ashared]"));
            a_cur = "[ashared]".to_string();
        }
        if n_out > 1 {
            let asplits: String = (0..n_out).map(|i| format!("[aout_{i}]")).collect();
            filter_parts.push(format!("{a_cur}asplit={n_out}{asplits}"));
        } else {
            filter_parts.push(format!("{a_cur}acopy[aout_0]"));
        }

        let filter_graph = filter_parts.join(";");
        let _ = std::fs::write(pack_work.join("pack_filter.txt"), &filter_graph);

        let use_nvenc = cfg.crop.upscale_4k && nvenc_available();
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
        args.extend(["-filter_complex".into(), filter_graph]);

        for (i, (_, _, out_fname)) in aspects.iter().enumerate() {
            args.extend([
                "-map".into(),
                format!("[vout_{i}]"),
                "-map".into(),
                format!("[aout_{i}]"),
                "-fps_mode".into(),
                "cfr".into(),
                "-r".into(),
                target_fps.to_string(),
                "-video_track_timescale".into(),
                (target_fps * 1000).to_string(),
            ]);
            if use_nvenc {
                args.extend(["-c:v".into(), "h264_nvenc".into(), "-preset".into(), "p5".into(), "-cq".into(), "18".into()]);
            } else {
                args.extend(["-c:v".into(), "libx264".into(), "-preset".into(), "fast".into(), "-crf".into(), "19".into()]);
            }
            args.extend([
                "-g".into(),
                gop.to_string(),
                "-bf".into(),
                "2".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "192k".into(),
                "-movflags".into(),
                "+faststart".into(),
                out_fname.clone(),
            ]);
        }
        args.extend(["-progress".into(), "pipe:1".into(), "-nostats".into()]);

        on_progress(10.0, "1-Проход рендер всех форматов...");
        let first_check = pack_work.join(&aspects[0].2);
        run_ffmpeg_with_progress(
            &ffmpeg,
            &args,
            &pack_work,
            &first_check,
            out_duration,
            10.0,
            72.0,
            "Пакет форматов (1 проход)",
            ctrl,
            on_progress,
        )?;

        for (_, _, out_fname) in &aspects {
            let src_f = pack_work.join(out_fname);
            let dst_f = pack_out_dir.join(out_fname);
            std::fs::rename(&src_f, &dst_f)
                .or_else(|_| std::fs::copy(&src_f, &dst_f).map(|_| ()))
                .map_err(|e| format!("Не удалось переместить {out_fname}: {e}"))?;
            rel_outputs.push(format!("{folder_name}/{out_fname}"));
        }
    }

    if opts.export_thumbnails {
        on_progress(86.0, "Подбор 3 лучших обложек PNG...");
        let bfx = if opts.burn_banner_on_thumbs { Some(&cfg.effects) } else { None };
        let thumbs = extract_best_thumbnails(&cfg.project.path, clip_start, clip_end, bfx, &pack_out_dir, 3)?;
        for tp in thumbs {
            if let Some(nm) = tp.file_name().map(|s| s.to_string_lossy().to_string()) {
                rel_outputs.push(format!("{folder_name}/{nm}"));
            }
        }
    }

    Ok(rel_outputs)
}

pub fn render_hook_matrix(
    job_id: &str,
    clip: &ClipItem,
    cfg: &RenderConfig,
    matrix: &HookMatrixSettings,
    ctrl: &RenderControl,
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<Vec<String>, String> {
    if matrix.variants.is_empty() {
        return Err("Добавьте хотя бы 1 вариант хука в Хук-Матрицу.".to_string());
    }

    let total = matrix.variants.len();
    let short_id = &job_id[..6.min(job_id.len())];
    let mut outputs = Vec::new();

    for (idx, var) in matrix.variants.iter().enumerate() {
        if ctrl.is_cancelled() {
            return Err("Экспорт Хук-Матрицы отменён".to_string());
        }
        let mut v_cfg = cfg.clone();
        v_cfg.effects.banner_text = var.banner_text.clone();
        v_cfg.effects.hook_vfx = var.hook_vfx.clone();
        v_cfg.effects.banner_style = var.banner_style.clone();

        if matrix.micro_uniquify {
            let k = idx as f32;
            let spd_delta = 1.0 + 0.005 * (k + 1.0);
            v_cfg.effects.speed = (v_cfg.effects.speed * spd_delta).clamp(0.5, 2.0);
            let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
            v_cfg.effects.lumetri.exposure = (v_cfg.effects.lumetri.exposure + 0.012 * sign).clamp(-0.35, 0.35);
            v_cfg.effects.lumetri.saturation = (v_cfg.effects.lumetri.saturation + 0.025 * sign).clamp(0.0, 2.0);
            v_cfg.effects.film_grain = v_cfg.effects.film_grain.max(0.06 + 0.01 * k);
            v_cfg.metadata_comment = Some(format!("MorozovStudio_AB_{short_id}_{}", idx + 1));
        }

        let fname = format!(
            "{short_id}_VAR{}_{}.mp4",
            idx + 1,
            sanitize_name(&var.label)
        );
        let out_path = output_dir().join(&fname);
        let bp = (idx as f32 / total as f32) * 100.0;
        let sp = 100.0 / total as f32;
        let mut sub_cb = |p: f32, msg: &str| {
            on_progress(bp + (p / 100.0) * sp, &format!("[Вариант {}/{total}] {msg}", idx + 1));
        };

        render_clip_internal(
            job_id,
            100 + idx,
            clip,
            &v_cfg,
            Some(&out_path),
            false,
            false,
            Some(ctrl),
            &mut sub_cb,
        )?;
        outputs.push(fname);
    }

    Ok(outputs)
}

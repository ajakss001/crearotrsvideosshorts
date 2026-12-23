use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::audio_sfx::{ensure_sfx_file, ensure_tuned_sfx_file};
use crate::ffmpeg::{find_ffmpeg, nvenc_available, output_dir, work_dir};
use crate::models::{
    AspectRatio, BannerStyle, CapcutFilter, CropSettings, EffectsSettings, LumetriPreset,
    TextAnimation, AudioSettings,
};
use crate::nle_models::{MediaKind, NleClipColor, NleSequence, NleTextClip, NleVideoClip};
use crate::renderer::{
    build_limiter_filter, build_lumetri_filters, build_voice_mastering_filters,
    run_ffmpeg_with_progress, RenderControl, RenderJobState,
};

fn fmt_ass_time(sec: f64) -> String {
    let cs = (sec.max(0.0) * 100.0).round() as u64;
    let c = cs % 100;
    let s = (cs / 100) % 60;
    let m = (cs / 6000) % 60;
    let h = cs / 360000;
    format!("{h}:{m:02}:{s:02}.{c:02}")
}

fn ass_color_bgr(rgb: [u8; 3]) -> String {
    format!("&H00{:02X}{:02X}{:02X}&", rgb[2], rgb[1], rgb[0])
}

fn esc_ass_text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('{', "(")
        .replace('}', ")")
        .replace('\r', "")
        .replace('\n', "\\N")
}

pub fn generate_nle_titles_ass(
    text_clips: &[NleTextClip],
    out_path: &Path,
    play_res_x: u32,
    play_res_y: u32,
) -> Result<(), String> {
    let mut lines = vec![
        "\u{FEFF}[Script Info]".to_string(),
        "ScriptType: v4.00+".to_string(),
        format!("PlayResX: {play_res_x}"),
        format!("PlayResY: {play_res_y}"),
        "WrapStyle: 0".to_string(),
        "ScaledBorderAndShadow: yes".to_string(),
        String::new(),
        "[V4+ Styles]".to_string(),
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding".to_string(),
        "Style: NleDefault,Segoe UI,56,&H00FFFFFF&,&H00FFFFFF&,&H00000000&,&H80000000&,-1,0,0,0,100,100,0,0,1,4,2,5,30,30,30,1".to_string(),
        String::new(),
        "[Events]".to_string(),
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text".to_string(),
    ];

    for tc in text_clips {
        let raw = tc.text.trim();
        if raw.is_empty() || tc.timeline_end <= tc.timeline_start + 0.05 {
            continue;
        }
        let body = if tc.uppercase { raw.to_uppercase() } else { raw.to_string() };
        let px = (tc.x_pct.clamp(0.05, 0.95) * play_res_x as f32).round() as i32;
        let py = (tc.y_pct.clamp(0.05, 0.95) * play_res_y as f32).round() as i32;
        let fs = ((tc.font_size as f32) * (tc.scale_pct as f32 / 100.0)).round().clamp(16.0, 220.0) as i32;
        let font = if tc.font.trim().is_empty() { "Segoe UI" } else { tc.font.trim() };
        let alpha_hex = ((1.0 - tc.opacity.clamp(0.0, 1.0)) * 255.0).round() as u8;

        let (prim, outl, bstyle_tag) = match tc.style {
            BannerStyle::WhiteBox => (ass_color_bgr([18, 18, 22]), ass_color_bgr([255, 255, 255]), "\\3a&H00&\\bord10"),
            BannerStyle::YellowBox => (ass_color_bgr([18, 18, 22]), ass_color_bgr([255, 230, 0]), "\\3a&H00&\\bord10"),
            BannerStyle::RedBox => (ass_color_bgr([255, 255, 255]), ass_color_bgr([220, 42, 54]), "\\3a&H00&\\bord10"),
            BannerStyle::CinemaGlass => (ass_color_bgr(tc.color), "&H0016161C&".to_string(), "\\3a&H38&\\bord10"),
            BannerStyle::NeonGlow => (ass_color_bgr(tc.color), ass_color_bgr([10, 132, 255]), "\\blur4\\bord5"),
            BannerStyle::CleanText => (ass_color_bgr(tc.color), ass_color_bgr(tc.stroke_color), "\\bord4"),
        };

        let anim_tag = match tc.animation {
            TextAnimation::PopIn => "\\fscx70\\fscy70\\t(0,180,\\fscx108\\fscy108)\\t(180,280,\\fscx100\\fscy100)",
            TextAnimation::FadeZoom => "\\fad(220,220)\\fscx92\\fscy92\\t(0,450,\\fscx100\\fscy100)",
            TextAnimation::SlideUp => "\\fad(180,180)",
            TextAnimation::GlitchIn => "\\fad(80,120)\\t(0,90,\\fscx112)\\t(90,180,\\fscx100)",
            TextAnimation::CinemaTracking => "\\fad(260,260)\\fsp6\\t(0,600,\\fsp1)",
            TextAnimation::Typewriter => "\\fad(120,180)",
            TextAnimation::None => "",
        };

        let rot_tag = if tc.rotation_deg.abs() > 0.2 {
            format!("\\frz{:.1}", -tc.rotation_deg)
        } else {
            String::new()
        };

        let ov = format!(
            "{{\\an5\\pos({px},{py})\\fn{font}\\fs{fs}\\c{prim}\\3c{outl}\\alpha&H{alpha_hex:02X}&{bstyle_tag}{rot_tag}{anim_tag}}}"
        );
        lines.push(format!(
            "Dialogue: 0,{},{},NleDefault,,0,0,0,,{}{}",
            fmt_ass_time(tc.timeline_start),
            fmt_ass_time(tc.timeline_end),
            ov,
            esc_ass_text(&body)
        ));
    }

    if let Some(p) = out_path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    std::fs::write(out_path, lines.join("\r\n")).map_err(|e| format!("Ошибка записи титров ASS: {e}"))
}

pub fn build_clip_color_filters(c: &NleClipColor) -> Vec<String> {
    let (pe, pc, ps, pt, psh, pv): (f32, f32, f32, f32, f32, f32) = match c.preset {
        LumetriPreset::None => (0.0, 1.0, 1.0, 0.0, 0.0, 0.0),
        LumetriPreset::CrispClean => (0.02, 1.06, 1.08, 0.0, 0.25, 0.0),
        LumetriPreset::MoodyDark => (-0.03, 1.14, 0.90, -0.04, 0.15, 0.16),
        LumetriPreset::TealOrange => (0.0, 1.08, 1.14, 0.05, 0.15, 0.08),
        LumetriPreset::WarmFilm => (0.02, 1.05, 1.12, 0.08, 0.10, 0.05),
    };
    let exp = (pe + c.exposure).clamp(-0.4, 0.4);
    let con = (pc * c.contrast).clamp(0.55, 1.65);
    let sat = (ps * c.saturation).clamp(0.0, 2.2);
    let temp = (pt + c.temperature).clamp(-0.3, 0.3);
    let sharp = psh.max(c.sharpness).clamp(0.0, 1.0);
    let vig = pv.max(c.vignette).clamp(0.0, 0.5);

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
    match c.capcut_filter {
        CapcutFilter::WarmSunset => out.push("eq=contrast=1.06:saturation=1.22,colorbalance=rs=0.05:gs=0.01:bs=-0.04".to_string()),
        CapcutFilter::ColdIce => out.push("eq=contrast=1.08:saturation=0.92,colorbalance=rs=-0.04:gs=0.01:bs=0.06".to_string()),
        CapcutFilter::BwNoir => out.push("hue=s=0,eq=contrast=1.22:brightness=-0.02".to_string()),
        CapcutFilter::VhsRgb => out.push("eq=contrast=1.08:saturation=0.88,chromashift=cbh=4:crh=-4".to_string()),
        CapcutFilter::FilmGrain => out.push("noise=alls=9:allf=t+u".to_string()),
        CapcutFilter::None => {}
    }
    out
}

pub fn render_nle_sequence_internal(
    job_id: &str,
    nle: &NleSequence,
    crop: &CropSettings,
    master_fx: &EffectsSettings,
    master_audio: &AudioSettings,
    out_override: Option<&Path>,
    ctrl: Option<&RenderControl>,
    on_progress: &mut dyn FnMut(f32, &str),
) -> Result<(String, f64), String> {
    let ffmpeg = find_ffmpeg()?;
    let total_dur = nle.total_duration();
    if total_dur < 0.2 {
        return Err("Таймлайн монтажа пуст. Добавьте хотя бы 1 видео, фото или титр.".to_string());
    }

    let nle_work = work_dir().join(job_id).join("nle");
    std::fs::create_dir_all(&nle_work).map_err(|e| e.to_string())?;

    let (base_w, base_h, out_w, out_h) = crop.aspect_ratio.dims(crop.upscale_4k);
    let target_fps = if crop.upscale_4k { 60 } else { crop.fps.max(30) };
    let gop = target_fps * 2;

    let mut ordered_v: Vec<&NleVideoClip> = nle
        .video_clips
        .iter()
        .filter(|c| {
            let vis = if c.track == 0 { nle.track_v1_visible } else { nle.track_v2_visible };
            vis && nle.find_asset(&c.asset_id).map(|a| Path::new(&a.path).is_file()).unwrap_or(false)
        })
        .collect();
    ordered_v.sort_by(|a, b| {
        a.track.cmp(&b.track).then_with(|| {
            a.timeline_start
                .partial_cmp(&b.timeline_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });

    let mut args = vec!["-y".to_string(), "-nostdin".to_string()];
    let mut filter_parts = Vec::new();
    let mut next_in = 0_usize;

    // Input mapping for each active video clip (per-clip -ss/-t keeps 5GB sources super fast)
    let mut v_inputs: Vec<(usize, &NleVideoClip, MediaKind, bool)> = Vec::new();
    for vc in ordered_v {
        let Some(asset) = nle.find_asset(&vc.asset_id) else {
            continue;
        };
        let tl_dur = vc.timeline_duration();
        let src_len = (vc.source_end - vc.source_start).max(0.1);
        if asset.kind == MediaKind::Image {
            args.extend([
                "-loop".into(),
                "1".into(),
                "-t".into(),
                format!("{tl_dur:.3}"),
                "-i".into(),
                asset.path.clone(),
            ]);
        } else {
            args.extend([
                "-ss".into(),
                format!("{:.3}", vc.source_start.max(0.0)),
                "-t".into(),
                format!("{src_len:.3}"),
                "-i".into(),
                asset.path.clone(),
            ]);
        }
        v_inputs.push((next_in, vc, asset.kind, asset.has_audio));
        next_in += 1;
    }

    // Input mapping for active standalone audio clips (A1 / A2)
    let mut a_inputs: Vec<(usize, &crate::nle_models::NleAudioClip)> = Vec::new();
    for ac in &nle.audio_clips {
        let muted_tr = if ac.track == 0 { nle.track_a1_muted } else { nle.track_a2_muted };
        if muted_tr || ac.muted || ac.volume <= 0.005 {
            continue;
        }
        let Some(asset) = nle.find_asset(&ac.asset_id) else {
            continue;
        };
        if !Path::new(&asset.path).is_file() {
            continue;
        }
        let src_len = (ac.source_end - ac.source_start).max(0.1);
        args.extend([
            "-ss".into(),
            format!("{:.3}", ac.source_start.max(0.0)),
            "-t".into(),
            format!("{src_len:.3}"),
            "-i".into(),
            asset.path.clone(),
        ]);
        a_inputs.push((next_in, ac));
        next_in += 1;
    }

    // Input mapping for global SFX markers
    let mut sfx_inputs: Vec<(usize, f64, f32)> = Vec::new();
    for mk in &master_audio.sfx_markers {
        if mk.time >= 0.0 && mk.time <= total_dur {
            let wav_res = if master_audio.tuned_sfx_root_hz > 20.0 {
                ensure_tuned_sfx_file(&mk.name, master_audio.tuned_sfx_root_hz, master_audio.tuned_sfx_bpm.max(60.0))
            } else {
                ensure_sfx_file(&mk.name)
            };
            if let Ok(wav) = wav_res {
                args.extend(["-i".into(), wav.to_string_lossy().to_string()]);
                sfx_inputs.push((next_in, mk.time, mk.volume));
                next_in += 1;
            }
        }
    }

    // Master black canvas
    filter_parts.push(format!(
        "color=c=black:s={base_w}x{base_h}:r={target_fps}:d={total_dur:.3}[vc0]"
    ));
    let mut cur_v = "[vc0]".to_string();

    for (k, &(in_idx, vc, kind, _)) in v_inputs.iter().enumerate() {
        let sc = vc.transform.scale.clamp(0.05, 4.0);
        let spd = vc.speed.clamp(0.25, 4.0);
        let tl_st = vc.timeline_start.max(0.0);
        let tl_dur = vc.timeline_duration();
        let tl_en = (tl_st + tl_dur).min(total_dur + 0.05);

        let mut vf = Vec::new();
        if vc.track == 0 && kind == MediaKind::Video {
            vf.push(format!(
                "scale={base_w}:{base_h}:force_original_aspect_ratio=increase,crop={base_w}:{base_h}"
            ));
        } else {
            vf.push(format!(
                "scale={base_w}:{base_h}:force_original_aspect_ratio=decrease"
            ));
        }
        if (sc - 1.0).abs() > 0.01 {
            vf.push(format!(
                "scale=w='max(4,trunc(iw*{sc:.3}/2)*2)':h='max(4,trunc(ih*{sc:.3}/2)*2)'"
            ));
        }
        if vc.transform.flip_h {
            vf.push("hflip".to_string());
        }
        if vc.transform.flip_v {
            vf.push("vflip".to_string());
        }
        vf.extend(build_clip_color_filters(&vc.color));
        if kind != MediaKind::Image && (spd - 1.0).abs() > 0.01 {
            vf.push(format!("setpts=PTS/{spd:.4}"));
        }

        let op = vc.transform.opacity.clamp(0.0, 1.0);
        let need_rgba = op < 0.995
            || vc.fade_in > 0.01
            || vc.fade_out > 0.01
            || vc.transform.rotation_deg.abs() > 0.5;
        if need_rgba {
            vf.push("format=rgba".to_string());
            if vc.transform.rotation_deg.abs() > 0.5 {
                let rad = vc.transform.rotation_deg.to_radians();
                vf.push(format!(
                    "rotate={rad:.4}:c=none:ow=rotw({rad:.4}):oh=roth({rad:.4})"
                ));
            }
            if op < 0.995 {
                vf.push(format!("colorchannelmixer=aa={op:.3}"));
            }
            if vc.fade_in > 0.01 && tl_dur > 0.1 {
                let d = (vc.fade_in as f64).min(tl_dur * 0.48);
                vf.push(format!("fade=t=in:st=0:d={d:.3}:alpha=1"));
            }
            if vc.fade_out > 0.01 && tl_dur > 0.1 {
                let d = (vc.fade_out as f64).min(tl_dur * 0.48);
                let st = (tl_dur - d).max(0.0);
                vf.push(format!("fade=t=out:st={st:.3}:d={d:.3}:alpha=1"));
            }
        } else {
            vf.push("format=yuva420p".to_string());
        }
        vf.push(format!("fps={target_fps}:round=near,setpts=PTS-STARTPTS+{tl_st:.3}/TB"));
        let clip_lbl = format!("[vl_{k}]");
        filter_parts.push(format!("[{in_idx}:v]{}{clip_lbl}", vf.join(",")));

        let dx = (vc.transform.pos_x * base_w as f32).round() as i32;
        let dy = (vc.transform.pos_y * base_h as f32).round() as i32;
        let next_v = format!("[vc_{}]", k + 1);

        if let Some(bmode) = vc.transform.blend_mode.ffmpeg_mode() {
            // Place positioned layer onto a matching black canvas so blend never errors on size/format mismatch
            filter_parts.push(format!(
                "color=c=black:s={base_w}x{base_h}:r={target_fps}:d={total_dur:.3}[vbg_b_{k}];\
                 [vbg_b_{k}]{clip_lbl}overlay=x='(W-w)/2+{dx}':y='(H-h)/2+{dy}':eof_action=pass:shortest=0,format=yuv420p[vbl_{k}];\
                 {cur_v}format=yuv420p[vbase_b_{k}];\
                 [vbase_b_{k}][vbl_{k}]blend=all_mode={bmode}:all_opacity={op:.2}:enable='between(t,{tl_st:.3},{tl_en:.3})'{next_v}"
            ));
        } else {
            filter_parts.push(format!(
                "{cur_v}{clip_lbl}overlay=x='(W-w)/2+{dx}':y='(H-h)/2+{dy}':enable='between(t,{tl_st:.3},{tl_en:.3})':eof_action=pass:shortest=0{next_v}"
            ));
        }
        cur_v = next_v;
    }

    // Master Post-Processing (Titles + Global Lumetri/LUT + Bloom + Grain + 4K + Anti-Compression)
    let mut post = Vec::new();
    let has_titles = nle.track_t1_visible && nle.text_clips.iter().any(|t| !t.text.trim().is_empty());
    if has_titles {
        generate_nle_titles_ass(&nle.text_clips, &nle_work.join("nle_titles.ass"), base_w, base_h)?;
    }

    if nle.master_apply_global_grade {
        post.extend(build_lumetri_filters(master_fx, &nle_work));
        if master_fx.film_grain > 0.02 {
            post.push(format!("noise=alls={}:allf=t+u", (2.0 + master_fx.film_grain * 16.0).round() as i32));
        }
        if master_fx.chromatic_aberration > 0.02 {
            let px = (master_fx.chromatic_aberration * 7.0).round().max(1.0) as i32;
            post.push(format!("chromashift=cbh={px}:crh=-{px}"));
        }
    }
    if crop.upscale_4k {
        let cas = (crop.upscale_sharpness * 0.45 * 100.0).round() / 100.0;
        post.push(format!("scale={out_w}:{out_h}:flags=lanczos+accurate_rnd+full_chroma_int"));
        if cas > 0.02 {
            post.push(format!("cas=strength={cas:.2}"));
        }
    }
    if crop.aspect_ratio == AspectRatio::Cinema239 {
        post.push("drawbox=x=0:y=0:w=iw:h=trunc(ih*0.128):color=black@1:t=fill,drawbox=x=0:y=ih-trunc(ih*0.128):w=iw:h=trunc(ih*0.128):color=black@1:t=fill".to_string());
    }
    if has_titles {
        post.push("ass=nle_titles.ass".to_string());
    }
    if master_fx.anti_compression {
        post.push("gradfun=strength=1.2:radius=16,noise=alls=3:allf=t+u,cas=strength=0.22".to_string());
    }
    post.push(format!("setpts=N/({target_fps}*TB),format=yuv420p"));
    filter_parts.push(format!("{cur_v}{}[vout]", post.join(",")));

    // Master Multi-Track Audio Bus
    filter_parts.push(format!(
        "anullsrc=channel_layout=stereo:sample_rate=48000:d={total_dur:.3}[asil]"
    ));
    let mut mix_labels = vec!["[asil]".to_string()];

    for (k, &(in_idx, vc, kind, has_audio)) in v_inputs.iter().enumerate() {
        if kind == MediaKind::Image || !has_audio || vc.muted || vc.volume <= 0.005 {
            continue;
        }
        let spd = vc.speed.clamp(0.5, 2.0);
        let delay_ms = (vc.timeline_start * 1000.0).round().max(0.0) as u64;
        let dur = vc.timeline_duration();
        let mut af = vec!["aresample=48000".to_string()];
        if (spd - 1.0).abs() > 0.01 {
            af.push(format!("atempo={spd:.4}"));
        }
        if (vc.volume - 1.0).abs() > 0.01 {
            af.push(format!("volume={:.3}", vc.volume));
        }
        if vc.fade_in > 0.01 && dur > 0.1 {
            af.push(format!("afade=t=in:st=0:d={:.3}", (vc.fade_in as f64).min(dur * 0.45)));
        }
        if vc.fade_out > 0.01 && dur > 0.1 {
            let d = (vc.fade_out as f64).min(dur * 0.45);
            af.push(format!("afade=t=out:st={:.3}:d={d:.3}", (dur - d).max(0.0)));
        }
        af.push(format!("adelay={delay_ms}:all=1"));
        let lbl = format!("[ava_{k}]");
        filter_parts.push(format!("[{in_idx}:a]{}{lbl}", af.join(",")));
        mix_labels.push(lbl);
    }

    for (k, &(in_idx, ac)) in a_inputs.iter().enumerate() {
        let spd = ac.speed.clamp(0.5, 2.0);
        let delay_ms = (ac.timeline_start * 1000.0).round().max(0.0) as u64;
        let dur = ac.timeline_duration();
        let mut af = vec!["aresample=48000".to_string()];
        if (spd - 1.0).abs() > 0.01 {
            af.push(format!("atempo={spd:.4}"));
        }
        af.push(format!("volume={:.3}", ac.volume));
        if ac.fade_in > 0.01 && dur > 0.1 {
            af.push(format!("afade=t=in:st=0:d={:.3}", (ac.fade_in as f64).min(dur * 0.45)));
        }
        if ac.fade_out > 0.01 && dur > 0.1 {
            let d = (ac.fade_out as f64).min(dur * 0.45);
            af.push(format!("afade=t=out:st={:.3}:d={d:.3}", (dur - d).max(0.0)));
        }
        af.push(format!("adelay={delay_ms}:all=1"));
        let lbl = format!("[aaa_{k}]");
        filter_parts.push(format!("[{in_idx}:a]{}{lbl}", af.join(",")));
        mix_labels.push(lbl);
    }

    for (k, &(in_idx, sfx_t, sfx_vol)) in sfx_inputs.iter().enumerate() {
        let delay_ms = (sfx_t * 1000.0).round().max(0.0) as u64;
        let lbl = format!("[asx_{k}]");
        filter_parts.push(format!(
            "[{in_idx}:a]aresample=48000,volume={sfx_vol:.2},adelay={delay_ms}:all=1{lbl}"
        ));
        mix_labels.push(lbl);
    }

    let mut master_chain = build_voice_mastering_filters(master_audio);
    if master_audio.loudnorm {
        master_chain.push("loudnorm=I=-14:TP=-1.0:LRA=11".to_string());
    }
    if let Some(lim) = build_limiter_filter(master_audio) {
        master_chain.push(lim);
    }
    let post_a = if master_chain.is_empty() {
        String::new()
    } else {
        format!(",{}", master_chain.join(","))
    };
    filter_parts.push(format!(
        "{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0{post_a}[aout]",
        mix_labels.join(""),
        mix_labels.len()
    ));

    let filter_graph = filter_parts.join(";");
    let _ = std::fs::write(nle_work.join("nle_filter.txt"), &filter_graph);

    let short_id = &job_id[..6.min(job_id.len())];
    let out_name = format!("{short_id}_NLE_MASTER.mp4");
    let temp_out = nle_work.join(&out_name);
    let use_nvenc = crop.upscale_4k && nvenc_available();

    args.extend([
        "-filter_complex".into(),
        filter_graph,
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
        "-c:v".into(),
        if use_nvenc { "h264_nvenc" } else { "libx264" }.into(),
        "-preset".into(),
        if use_nvenc { "p5" } else { "fast" }.into(),
        "-crf".into(),
        if crop.upscale_4k { "17" } else { "19" }.into(),
        "-g".into(),
        gop.to_string(),
        "-bf".into(),
        "2".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        if crop.upscale_4k { "256k" } else { "192k" }.into(),
        "-movflags".into(),
        "+faststart".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        out_name.clone(),
    ]);

    let local_ctrl;
    let eff_ctrl = match ctrl {
        Some(c) => c,
        None => {
            local_ctrl = RenderControl::default();
            &local_ctrl
        }
    };

    run_ffmpeg_with_progress(
        &ffmpeg,
        &args,
        &nle_work,
        &temp_out,
        total_dur,
        8.0,
        90.0,
        "Экспорт монтажа",
        eff_ctrl,
        on_progress,
    )?;

    let final_path: PathBuf = match out_override {
        Some(p) => {
            if let Some(par) = p.parent() {
                let _ = std::fs::create_dir_all(par);
            }
            p.to_path_buf()
        }
        None => output_dir().join(&out_name),
    };
    std::fs::rename(&temp_out, &final_path)
        .or_else(|_| std::fs::copy(&temp_out, &final_path).map(|_| ()))
        .map_err(|e| format!("Не удалось сохранить итоговый ролик: {e}"))?;

    Ok((
        final_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        total_dur,
    ))
}

pub fn spawn_nle_render_job(
    nle: NleSequence,
    crop: CropSettings,
    master_fx: EffectsSettings,
    master_audio: AudioSettings,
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

        let result = render_nle_sequence_internal(
            &job_id,
            &nle,
            &crop,
            &master_fx,
            &master_audio,
            None,
            Some(&ctrl),
            &mut cb,
        );
        if let Ok(mut st) = state_arc.lock() {
            st.running = false;
            match result {
                Ok((fname, _)) => {
                    st.progress = 100.0;
                    st.message = format!("Готово! Сохранено: {fname}");
                    st.outputs = vec![fname];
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

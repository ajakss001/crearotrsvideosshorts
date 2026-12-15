use std::path::Path;

use crate::models::{BannerStyle, EffectsSettings, SubtitleStyle, SubtitleWord, TextAnimation};

fn format_ass_time(seconds: f64) -> String {
    let total_cs = (seconds.max(0.0) * 100.0).round() as u64;
    let cs = total_cs % 100;
    let total_sec = total_cs / 100;
    let sec = total_sec % 60;
    let total_min = total_sec / 60;
    let min = total_min % 60;
    let hrs = total_min / 60;
    format!("{hrs}:{min:02}:{sec:02}.{cs:02}")
}

fn escape_ass_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('{', "\\{")
        .replace('}', "\\}")
        .replace('\r', " ")
        .replace('\n', " ")
}

fn rgb_to_ass_bgr(rgb: [u8; 3]) -> String {
    format!("&H00{:02X}{:02X}{:02X}&", rgb[2], rgb[1], rgb[0])
}

fn wrap_text(text: &str, max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(current);
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(text.to_string());
    }
    lines
}

fn build_typewriter_chars(text: &str, total_reveal_ms: i32, start_ms: i32) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let step_ms = (total_reveal_ms as f32 / chars.len().max(1) as f32).max(12.0);
    let mut out = String::new();
    for (idx, ch) in chars.iter().enumerate() {
        if *ch == ' ' {
            out.push(' ');
        } else {
            let t0 = start_ms + (idx as f32 * step_ms).round() as i32;
            let t1 = t0 + ((step_ms * 1.1).round() as i32).clamp(18, 55);
            let s = ch.to_string();
            out.push_str(&format!("{{\\alpha&HFF&\\t({t0},{t1},\\alpha&H00&)}}{}", escape_ass_text(&s)));
        }
    }
    out
}

pub fn generate_banner_ass(
    fx: &EffectsSettings,
    duration: f64,
    out_path: &Path,
    play_res_x: u32,
    play_res_y: u32,
) -> Result<(), String> {
    let raw = fx.banner_text.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean_text = if fx.banner_uppercase {
        raw.to_uppercase()
    } else {
        raw
    };

    let text_col = rgb_to_ass_bgr(fx.banner_color);
    let stroke_col = rgb_to_ass_bgr(fx.banner_stroke_color);

    let (primary, outline_col, back_col, _border_style, outline_sz, shadow_sz, style_extra) =
        match fx.banner_style {
            BannerStyle::WhiteBox => ("&H00111111&".to_string(), "&H00FFFFFF&".to_string(), "&H00FFFFFF&".to_string(), 3, 14, 0, ""),
            BannerStyle::YellowBox => ("&H00111111&".to_string(), "&H0000E6FF&".to_string(), "&H0000E6FF&".to_string(), 3, 14, 0, ""),
            BannerStyle::RedBox => ("&H00FFFFFF&".to_string(), "&H00382EE6&".to_string(), "&H00382EE6&".to_string(), 3, 14, 0, ""),
            BannerStyle::CinemaGlass => (text_col.clone(), "&H55121215&".to_string(), "&H55121215&".to_string(), 3, 16, 0, ""),
            BannerStyle::NeonGlow => (
                text_col.clone(),
                stroke_col.clone(),
                "&H00FFE500&".to_string(),
                1,
                fx.banner_stroke_width.max(3),
                if fx.banner_shadow { 2 } else { 0 },
                "\\blur4",
            ),
            BannerStyle::CleanText => (
                text_col,
                stroke_col,
                "&H90000000&".to_string(),
                1,
                fx.banner_stroke_width.max(0),
                if fx.banner_shadow { 3 } else { 0 },
                "",
            ),
        };

    let box_px = (play_res_x as f32 * fx.banner_width_pct).max(320.0);
    let mut font_sz = fx.banner_font_size;
    if play_res_y < play_res_x {
        font_sz = ((font_sz as f32 * (play_res_y as f32 / 1920.0) * 1.25).round() as i32).max(22);
    }

    let chars_for_sz = |sz: i32| -> usize {
        let adv = (sz as f32 * 0.58 + fx.banner_letter_spacing.max(0) as f32 * 0.6).max(12.0);
        (box_px / adv).floor().max(10.0) as usize
    };

    let mut lines = wrap_text(&clean_text, chars_for_sz(font_sz));
    if fx.banner_auto_fit && lines.len() > 3 {
        while lines.len() > 4 && font_sz > 22 {
            font_sz -= 3;
            lines = wrap_text(&clean_text, chars_for_sz(font_sz));
        }
    }

    let x_px = ((fx.banner_x_pct * play_res_x as f32).clamp(40.0, play_res_x as f32 - 40.0)).round() as i32;
    let y_px = ((fx.banner_y_pct * play_res_y as f32).clamp(40.0, play_res_y as f32 - 40.0)).round() as i32;
    let rot_tag = if fx.banner_rotation.abs() > 0.2 {
        format!("\\frz{:.1}", -fx.banner_rotation)
    } else {
        String::new()
    };

    let sc = fx.banner_scale_pct.clamp(50, 200);
    let scale_tag = format!("\\fscx{sc}\\fscy{sc}");
    let end_ts = format_ass_time(duration.max(0.25));

    let mut move_tag = format!("\\pos({x_px},{y_px})");
    let anim_tags: String;
    let wrapped_ass: String;

    if fx.banner_animation == TextAnimation::Typewriter {
        let total_chars: usize = lines.iter().map(|l| l.chars().count()).sum::<usize>().max(1);
        let total_ms = ((duration * 650.0).max(500.0)).min((total_chars as f64 * 48.0).max(550.0)) as i32;
        let mut cursor = 0_usize;
        let mut ass_lines = Vec::with_capacity(lines.len());
        for l in &lines {
            let lchars = l.chars().count();
            let line_ms = ((total_ms as f32 * (lchars as f32 / total_chars as f32)).round() as i32).max(80);
            let start_off = (total_ms as f32 * (cursor as f32 / total_chars as f32)).round() as i32;
            ass_lines.push(build_typewriter_chars(l, line_ms, start_off));
            cursor += lchars;
        }
        wrapped_ass = ass_lines.join("\\N");
        anim_tags = format!("{scale_tag}\\fad(40,160)");
    } else {
        wrapped_ass = lines.iter().map(|l| escape_ass_text(l)).collect::<Vec<_>>().join("\\N");
        anim_tags = match fx.banner_animation {
            TextAnimation::FadeZoom => {
                let s0 = ((sc as f32 * 0.90).round() as i32).max(40);
                let s1 = ((sc as f32 * 1.04).round() as i32).min(220);
                format!("\\fscx{s0}\\fscy{s0}\\t(0,750,\\fscx{s1}\\fscy{s1})\\fad(320,260)")
            }
            TextAnimation::PopIn => {
                let s0 = ((sc as f32 * 0.35).round() as i32).max(25);
                let sov = ((sc as f32 * 1.16).round() as i32).min(240);
                format!("\\fscx{s0}\\fscy{s0}\\t(0,170,\\fscx{sov}\\fscy{sov})\\t(170,310,\\fscx{sc}\\fscy{sc})\\fad(60,140)")
            }
            TextAnimation::SlideUp => {
                let sy = (y_px + 70).min(play_res_y as i32 - 20);
                move_tag = format!("\\move({x_px},{sy},{x_px},{y_px},0,280)");
                format!("{scale_tag}\\fad(180,180)")
            }
            TextAnimation::GlitchIn => {
                let sa = ((sc as f32 * 1.18).round() as i32).min(240);
                let sb = ((sc as f32 * 0.92).round() as i32).max(40);
                format!("{scale_tag}\\blur6\\fscx{sa}\\t(0,70,\\blur0\\fscx{sb})\\t(70,150,\\blur4\\fscx{sa})\\t(150,240,\\blur0\\fscx{sc})\\fad(40,140)")
            }
            TextAnimation::CinemaTracking => {
                let sp0 = fx.banner_letter_spacing.max(2);
                let sp1 = (sp0 + 12).min(28);
                format!("{scale_tag}\\fsp{sp0}\\t(0,1800,\\fsp{sp1})\\fad(380,350)")
            }
            _ => format!("{scale_tag}\\fad(100,100)"),
        };
    }

    let content = format!(
        "\u{FEFF}[Script Info]\n\
         Title: ShortCut Studio Banner\n\
         ScriptType: v4.00+\n\
         PlayResX: {play_res_x}\n\
         PlayResY: {play_res_y}\n\
         WrapStyle: 0\n\
         ScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Banner,{font},{font_sz},{primary},&H000000FF,{outline_col},{back_col},-1,0,0,0,100,100,{sp},0,1,{outline_sz},{shadow_sz},5,40,40,40,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
         Dialogue: 1,0:00:00.00,{end_ts},Banner,,0,0,0,,{{\\an5{move_tag}{rot_tag}{style_extra}{anim_tags}}}{wrapped_ass}\n",
        font = fx.banner_font,
        sp = fx.banner_letter_spacing,
    );

    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_path, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn generate_title_card_ass(
    text: &str,
    duration: f64,
    out_path: &Path,
    play_res_x: u32,
    play_res_y: u32,
    font_name: &str,
) -> Result<(), String> {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase();
    let font_sz = if play_res_x >= play_res_y { 64 } else { 54 };
    let max_chars = ((play_res_x as f32 * 0.78) / (font_sz as f32 * 0.68).max(16.0)).floor().max(12.0) as usize;
    let lines = wrap_text(&clean, max_chars);
    let wrapped = lines.iter().map(|l| escape_ass_text(l)).collect::<Vec<_>>().join("\\N");
    let cx = play_res_x / 2;
    let cy = play_res_y / 2;
    let end_ts = format_ass_time(duration.max(0.5));
    let zoom_ms = ((duration * 920.0).round() as i32).max(900);

    let content = format!(
        "\u{FEFF}[Script Info]\n\
         Title: ShortCut Studio AAA Title Card\n\
         ScriptType: v4.00+\n\
         PlayResX: {play_res_x}\n\
         PlayResY: {play_res_y}\n\
         WrapStyle: 0\n\
         ScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: TitleCard,{font_name},{font_sz},&H00F5F5F7,&H000000FF,&H00000000,&H99000000,-1,0,0,0,100,100,10,0,1,2,3,5,60,60,60,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
         Dialogue: 2,0:00:00.00,{end_ts},TitleCard,,0,0,0,,{{\\an5\\pos({cx},{cy})\\fsp8\\fscx95\\fscy95\\t(0,{zoom_ms},\\fsp16\\fscx105\\fscy105)\\fad(420,420)}}{wrapped}\n"
    );

    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_path, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn generate_subtitles_ass(
    words: &[SubtitleWord],
    style: &SubtitleStyle,
    out_path: &Path,
    play_res_x: u32,
    play_res_y: u32,
) -> Result<(), String> {
    if words.is_empty() {
        return Ok(());
    }
    let max_w = style.words_per_group.clamp(1, 8);
    let mut groups: Vec<Vec<&SubtitleWord>> = Vec::new();
    let mut cur: Vec<&SubtitleWord> = Vec::new();
    for w in words {
        let txt = w.word.trim();
        if txt.is_empty() {
            continue;
        }
        if let Some(prev) = cur.last() {
            let gap = w.start - prev.end;
            let ends = prev.word.trim_end().ends_with(['.', '!', '?', '…']);
            if cur.len() >= max_w || gap > 0.45 || ends {
                groups.push(cur);
                cur = Vec::new();
            }
        }
        cur.push(w);
    }
    if !cur.is_empty() {
        groups.push(cur);
    }

    let mut font_sz = style.font_size;
    if play_res_y < play_res_x {
        font_sz = ((font_sz as f32 * (play_res_y as f32 / 1920.0) * 1.25).round() as i32).max(24);
    }
    let accent = rgb_to_ass_bgr(style.highlight_color);
    let x_px = ((style.x_pct * play_res_x as f32).clamp(40.0, play_res_x as f32 - 40.0)).round() as i32;
    let y_px = ((style.y_pct * play_res_y as f32).clamp(60.0, play_res_y as f32 - 60.0)).round() as i32;

    let mut events = Vec::new();
    for grp in groups {
        for (idx, active_w) in grp.iter().enumerate() {
            let st = active_w.start;
            let mut en = active_w.end;
            if idx + 1 < grp.len() && grp[idx + 1].start - en > 0.0 && grp[idx + 1].start - en < 0.15 {
                en = grp[idx + 1].start;
            }
            if en <= st {
                en = st + 0.05;
            }
            let mut parts = Vec::with_capacity(grp.len());
            for (j, item) in grp.iter().enumerate() {
                let txt = if style.uppercase {
                    item.word.trim().to_uppercase()
                } else {
                    item.word.trim().to_string()
                };
                let esc = escape_ass_text(&txt);
                if j == idx {
                    let anim = if style.pop_animation {
                        "\\t(0,65,\\fscx118\\fscy118)\\t(65,150,\\fscx100\\fscy100)"
                    } else {
                        ""
                    };
                    parts.push(format!("{{\\c{accent}{anim}}}{esc}{{\\r}}"));
                } else {
                    parts.push(esc);
                }
            }
            let line = format!("{{\\an5\\pos({x_px},{y_px})\\fs{font_sz}}}{}", parts.join(" "));
            events.push(format!(
                "Dialogue: 0,{},{},Default,,0,0,0,,{line}",
                format_ass_time(st),
                format_ass_time(en)
            ));
        }
    }

    let content = format!(
        "\u{FEFF}[Script Info]\n\
         Title: ShortCut Studio Subtitles\n\
         ScriptType: v4.00+\n\
         PlayResX: {play_res_x}\n\
         PlayResY: {play_res_y}\n\
         WrapStyle: 0\n\
         ScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,{font},{font_sz},&H00FFFFFF,&H000000FF,&H00000000,&H99000000,-1,0,0,0,100,100,{sp},0,1,7,4,5,40,40,40,1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n{}\n",
        events.join("\n"),
        font = style.font_name,
        sp = style.letter_spacing,
    );

    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_path, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(())
}

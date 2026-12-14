"""CapCut / Premiere / AE style ASS subtitle and free-position banner generator (UTF-8 BOM)."""

from __future__ import annotations

import re
import textwrap
from pathlib import Path

from .models import SubtitleStyle, WordItem

ACCENT_BGR_MAP = {
    "yellow": "&H0000E6FF&",
    "red": "&H004D2EFF&",
    "green": "&H0076E600&",
    "white": "&H00FFFFFF&",
}


def _hex_to_ass_bgr(hex_color: str, fallback: str = "&H00FFFFFF&") -> str:
    """Convert #RRGGBB hex color into ASS &H00BBGGRR& color string."""
    s = (hex_color or "").strip().lstrip("#")
    if len(s) != 6 or not all(c in "0123456789abcdefABCDEF" for c in s):
        return fallback
    rr, gg, bb = s[0:2], s[2:4], s[4:6]
    return f"&H00{bb.upper()}{gg.upper()}{rr.upper()}&"


def _build_typewriter_ass_chars(text: str, total_reveal_ms: int, start_ms: int = 0) -> str:
    """Wrap each character with staggered alpha fade-in for true letter-by-letter reveal."""
    if not text:
        return ""
    n = len(text)
    step_ms = max(12.0, float(total_reveal_ms) / max(1, n))
    out: list[str] = []
    for idx, ch in enumerate(text):
        t0 = start_ms + int(round(idx * step_ms))
        t1 = t0 + max(18, min(55, int(round(step_ms * 1.1))))
        esc = _escape_ass_text(ch)
        if ch == " ":
            out.append(" ")
        else:
            out.append(f"{{\\alpha&HFF&\\t({t0},{t1},\\alpha&H00&)}}{esc}")
    return "".join(out)

POSITION_MAP = {
    "bottom": (2, 290, 0.82),
    "center": (5, 0, 0.50),
    "top": (8, 240, 0.16),
    "custom": (5, 0, 0.82),
}

_EMOJI_MAP = {
    "fire": "🔥",
    "огонь": "🔥",
    "жесть": "🔥",
    "top": "🔥",
    "топ": "🔥",
    "money": "💰",
    "cash": "💸",
    "деньги": "💰",
    "прибыль": "💰",
    "dollar": "💵",
    "ai": "🤖",
    "ии": "🤖",
    "нейро": "🤖",
    "game": "🎮",
    "игр": "🎮",
    "gaming": "🎮",
    "win": "🏆",
    "побед": "🏆",
    "fast": "⚡",
    "быстр": "⚡",
    "шок": "😱",
    "crazy": "🤯",
    "insane": "🤯",
    "rocket": "🚀",
    "прорыв": "🚀",
    "секрет": "🤫",
    "secret": "🤫",
    "warning": "⚠️",
    "ошибк": "❌",
    "mistake": "❌",
}


def _format_ass_time(seconds: float) -> str:
    """Format seconds into ASS H:MM:SS.cc timestamp."""
    total_cs = max(0, int(round(seconds * 100)))
    cs = total_cs % 100
    total_sec = total_cs // 100
    sec = total_sec % 60
    total_min = total_sec // 60
    minutes = total_min % 60
    hours = total_min // 60
    return f"{hours}:{minutes:02d}:{sec:02d}.{cs:02d}"


def _escape_ass_text(text: str) -> str:
    """Escape characters that have special meaning in ASS override blocks."""
    return (
        text.replace("\\", "\\\\")
        .replace("{", "\\{")
        .replace("}", "\\}")
        .replace("\r", " ")
        .replace("\n", " ")
    )


def _maybe_add_emoji(word_text: str) -> str:
    low = re.sub(r"[^a-zA-Zа-яА-ЯёЁ0-9]", "", word_text.lower())
    for key, emoji in _EMOJI_MAP.items():
        if key in low and emoji not in word_text:
            return f"{word_text} {emoji}"
    return word_text


def group_words(words: list[WordItem], max_words: int = 3) -> list[list[WordItem]]:
    """Group consecutive words into dynamic phrase chunks."""
    if not words:
        return []

    max_words = max(1, min(8, max_words))
    groups: list[list[WordItem]] = []
    current: list[WordItem] = []

    for w in words:
        text = w.word.strip()
        if not text:
            continue
        if current:
            prev = current[-1]
            gap = w.start - prev.end
            char_len = sum(len(item.word) + 1 for item in current) + len(text)
            ends_sentence = prev.word.rstrip().endswith((".", "!", "?", "…"))
            if (
                len(current) >= max_words
                or gap > 0.45
                or ends_sentence
                or (len(current) >= 2 and char_len > 28)
            ):
                groups.append(current)
                current = []
        current.append(w)

    if current:
        groups.append(current)

    return groups


def _preset_style_params(style: SubtitleStyle) -> tuple[str, int, str, int, int, str, bool]:
    """Return (font_name, font_size, accent_bgr, outline, shadow, extra_tags, force_upper)."""
    vp = style.viral_preset
    font_name = style.font_name
    font_size = style.font_size
    accent_bgr = ACCENT_BGR_MAP.get(style.highlight_color, "&H0000E6FF&")
    outline = 7
    shadow = 4
    extra_tags = ""
    force_upper = False

    if vp == "hormozi":
        font_name = "Montserrat ExtraBold"
        accent_bgr = "&H0000E6FF&" if style.highlight_color == "yellow" else accent_bgr
        outline = 8
        shadow = 4
        force_upper = True
    elif vp == "mrbeast":
        font_name = "Impact"
        outline = 10
        shadow = 5
        force_upper = True
    elif vp == "neon_glow":
        accent_bgr = "&H00FFE500&" if style.highlight_color == "white" else accent_bgr
        outline = 6
        shadow = 2
        extra_tags = "\\3c&H00FFE500&\\blur3"
    elif vp == "pop_bounce":
        outline = 7
        shadow = 4

    return font_name, font_size, accent_bgr, outline, shadow, extra_tags, force_upper


def generate_ass_subtitles(
    words: list[WordItem],
    style: SubtitleStyle,
    output_path: Path,
    *,
    play_res_x: int = 1080,
    play_res_y: int = 1920,
) -> Path:
    """Write a CapCut-style karaoke .ass subtitle file encoded as UTF-8 with BOM."""
    _, _, default_y_pct = POSITION_MAP.get(style.position, (2, 290, 0.82))
    base_x_pct = style.x_pct
    base_y_pct = style.y_pct if style.position == "custom" else default_y_pct
    font_name, base_font_size, accent_bgr, outline_w, shadow_w, extra_tags, force_upper = _preset_style_params(style)

    # Scale base font gracefully for horizontal 16:9 / 2.39:1 canvas so subtitles remain readable without crowding
    if play_res_y < play_res_x:
        base_font_size = max(24, int(round(base_font_size * (play_res_y / 1920.0) * 1.25)))

    overrides_map = {ov.group_index: ov for ov in style.segment_overrides}
    spacing_px = int(getattr(style, "letter_spacing", 0) or 0)
    text_anim = getattr(style, "text_animation", "pop") or "pop"

    header = (
        "[Script Info]\n"
        "Title: ShortCut Studio Subtitles\n"
        "ScriptType: v4.00+\n"
        f"PlayResX: {play_res_x}\n"
        f"PlayResY: {play_res_y}\n"
        "WrapStyle: 0\n"
        "ScaledBorderAndShadow: yes\n\n"
        "[V4+ Styles]\n"
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, "
        "OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, "
        "ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, "
        "Alignment, MarginL, MarginR, MarginV, Encoding\n"
        f"Style: Default,{font_name},{base_font_size},"
        "&H00FFFFFF,&H000000FF,&H00000000,&H99000000,"
        f"-1,0,0,0,100,100,{spacing_px},0,1,{outline_w},{shadow_w},5,40,40,40,1\n\n"
        "[Events]\n"
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    )

    events: list[str] = []
    groups = group_words(words, max_words=style.words_per_group)
    box_px = max(320.0, float(play_res_x) * float(style.box_width_pct))

    for g_idx, grp in enumerate(groups):
        ov = overrides_map.get(g_idx)
        gx_pct = ov.x_pct if ov else base_x_pct
        gy_pct = ov.y_pct if ov else base_y_pct
        g_font = (ov.font_size if ov and ov.font_size else base_font_size)
        if ov and ov.font_size and play_res_y < play_res_x:
            g_font = max(24, int(round(ov.font_size * (play_res_y / 1920.0) * 1.25)))
        g_rot = ov.rotation if ov else style.rotation

        # Auto-fit font size when phrase is long relative to box width
        phrase_len = sum(len(item.word.strip()) + 1 for item in grp)
        if style.auto_fit and phrase_len > 0:
            est_width = phrase_len * g_font * 0.56
            if est_width > box_px * 1.9:
                g_font = max(22, int(round(g_font * (box_px * 1.85 / est_width))))

        x_px = int(round(max(40.0, min(play_res_x - 40.0, gx_pct * play_res_x))))
        y_px = int(round(max(60.0, min(play_res_y - 60.0, gy_pct * play_res_y))))
        max_chars_line = max(10, int(box_px / max(14.0, g_font * 0.60)))

        # Decide line break indices so line wraps cleanly inside box_width_pct
        break_after: set[int] = set()
        running_chars = 0
        for j, item in enumerate(grp):
            w_txt = item.word.strip()
            if j > 0 and running_chars + len(w_txt) + 1 > max_chars_line:
                break_after.add(j - 1)
                running_chars = len(w_txt)
            else:
                running_chars += len(w_txt) + 1

        for idx, active_word in enumerate(grp):
            evt_start = active_word.start
            evt_end = active_word.end
            if idx + 1 < len(grp):
                next_start = grp[idx + 1].start
                if 0.0 < next_start - evt_end < 0.15:
                    evt_end = next_start
            if evt_end <= evt_start:
                evt_end = evt_start + 0.05

            word_dur_ms = max(120, int(round((evt_end - evt_start) * 1000)))

            parts: list[str] = []
            for j, item in enumerate(grp):
                raw_w = item.word.strip()
                if force_upper:
                    raw_w = raw_w.upper()
                if style.auto_emoji:
                    raw_w = _maybe_add_emoji(raw_w)
                escaped = _escape_ass_text(raw_w)

                if j == idx:
                    if text_anim == "typewriter":
                        revealed = _build_typewriter_ass_chars(raw_w, total_reveal_ms=min(word_dur_ms, 280))
                        parts.append(f"{{\\c{accent_bgr}}}{revealed}{{\\r}}")
                    else:
                        if style.viral_preset == "pop_bounce":
                            anim = "\\t(0,55,\\fscx124\\fscy124)\\t(55,120,\\fscx95\\fscy95)\\t(120,175,\\fscx100\\fscy100)"
                        elif text_anim == "none":
                            anim = ""
                        elif style.pop_animation or text_anim == "pop":
                            anim = "\\t(0,65,\\fscx118\\fscy118)\\t(65,150,\\fscx100\\fscy100)"
                        else:
                            anim = ""
                        tag = f"{{\\c{accent_bgr}{anim}}}"
                        parts.append(f"{tag}{escaped}{{\\r}}")
                elif text_anim == "typewriter" and j > idx:
                    parts.append(f"{{\\alpha&HFF&}}{escaped}{{\\r}}")
                else:
                    parts.append(escaped)

                if j in break_after and j + 1 < len(grp):
                    parts.append("\\N")
                elif j + 1 < len(grp):
                    parts.append(" ")

            pos_tag = f"\\an5\\pos({x_px},{y_px})\\fs{g_font}"
            if abs(g_rot) > 0.2:
                pos_tag += f"\\frz{-g_rot:.1f}"
            fade_tag = "\\fad(120,80)" if (text_anim == "fade_up" and idx == 0) else ("\\fad(75,55)" if idx == 0 else "")
            line_text = f"{{{pos_tag}{extra_tags}{fade_tag}}}{''.join(parts)}"
            events.append(
                f"Dialogue: 0,{_format_ass_time(evt_start)},{_format_ass_time(evt_end)},"
                f"Default,,0,0,0,,{line_text}"
            )

    content = header + "\n".join(events) + "\n"
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(content, encoding="utf-8-sig")
    return output_path


def generate_banner_ass(
    text: str,
    banner_style: str,
    duration: float,
    output_path: Path,
    *,
    play_res_x: int = 1080,
    play_res_y: int = 1920,
    font_name: str = "Montserrat ExtraBold",
    animation: str = "fade_zoom",
    color_hex: str = "#FFFFFF",
    stroke_hex: str = "#000000",
    stroke_width: int = 4,
    letter_spacing: int = 0,
    scale_pct: int = 100,
    uppercase: bool = False,
    shadow: bool = True,
    x_pct: float = 0.5,
    y_pct: float = 0.14,
    width_pct: float = 0.86,
    font_size: int = 44,
    rotation: float = 0.0,
    auto_fit: bool = True,
) -> Path:
    """Write a CapCut-style animated banner .ass file (custom font, letter-by-letter reveal, scale, spacing, stroke)."""
    styles_map = {
        "white_box": ("&H00111111&", "&H00FFFFFF&", "&H00FFFFFF&", 3, 14, 0, ""),
        "yellow_box": ("&H00111111&", "&H0000E6FF&", "&H0000E6FF&", 3, 14, 0, ""),
        "red_box": ("&H00FFFFFF&", "&H00382EE6&", "&H00382EE6&", 3, 14, 0, ""),
        "clean_text": (
            _hex_to_ass_bgr(color_hex, "&H00FFFFFF&"),
            _hex_to_ass_bgr(stroke_hex, "&H00000000&"),
            "&H90000000&",
            1,
            max(0, int(stroke_width)),
            3 if shadow else 0,
            "",
        ),
        "cinema_glass": (
            _hex_to_ass_bgr(color_hex, "&H00F5F5F7&"),
            "&H55121215&",
            "&H55121215&",
            3,
            16,
            0,
            "",
        ),
        "neon_glow": (
            _hex_to_ass_bgr(color_hex, "&H00FFFFFF&"),
            _hex_to_ass_bgr(stroke_hex, "&H00FFE500&"),
            "&H00FFE500&",
            1,
            max(3, int(stroke_width)),
            2 if shadow else 0,
            "\\blur4",
        ),
    }
    primary, outline_col, back_col, border_style, outline_sz, shadow_sz, style_extra = styles_map.get(
        banner_style, styles_map["white_box"]
    )

    clean_text = " ".join(text.strip().split())
    if uppercase:
        clean_text = clean_text.upper()

    box_px = max(320.0, float(play_res_x) * float(width_pct))
    font_sz = int(font_size)
    if play_res_y < play_res_x:
        font_sz = max(22, int(round(font_sz * (play_res_y / 1920.0) * 1.25)))

    def _wrap_for_size(sz: int) -> list[str]:
        chars_per_line = max(10, int(box_px / max(12.0, sz * 0.58 + max(0, letter_spacing) * 0.6)))
        return textwrap.wrap(clean_text, width=chars_per_line, break_long_words=True) or [clean_text]

    lines = _wrap_for_size(font_sz)
    if auto_fit and len(lines) > 3:
        while len(lines) > 4 and font_sz > 22:
            font_sz -= 3
            lines = _wrap_for_size(font_sz)

    x_px = int(round(max(40.0, min(play_res_x - 40.0, x_pct * play_res_x))))
    y_px = int(round(max(40.0, min(play_res_y - 40.0, y_pct * play_res_y))))
    rot_tag = f"\\frz{-rotation:.1f}" if abs(rotation) > 0.2 else ""
    sc = max(50, min(200, int(scale_pct)))
    scale_tag = f"\\fscx{sc}\\fscy{sc}"
    end_ts = _format_ass_time(max(0.25, duration))

    anim_tags = ""
    move_tag = f"\\pos({x_px},{y_px})"

    if animation == "typewriter":
        total_ms = int(min(max(500.0, duration * 650.0), max(550, len(clean_text) * 48)))
        char_cursor = 0
        ass_lines: list[str] = []
        total_chars = max(1, sum(len(l) for l in lines))
        for line in lines:
            line_ms = max(80, int(round(total_ms * (len(line) / float(total_chars)))))
            start_off = int(round(total_ms * (char_cursor / float(total_chars))))
            ass_lines.append(_build_typewriter_ass_chars(line, line_ms, start_ms=start_off))
            char_cursor += len(line)
        wrapped_ass = "\\N".join(ass_lines)
        anim_tags = f"{scale_tag}\\fad(40,160)"
    else:
        wrapped_ass = "\\N".join(_escape_ass_text(line) for line in lines)
        if animation == "fade_zoom":
            sc0 = max(40, int(round(sc * 0.90)))
            sc1 = min(220, int(round(sc * 1.04)))
            anim_tags = f"\\fscx{sc0}\\fscy{sc0}\\t(0,750,\\fscx{sc1}\\fscy{sc1})\\fad(320,260)"
        elif animation == "pop_in":
            sc0 = max(25, int(round(sc * 0.35)))
            sc_ov = min(240, int(round(sc * 1.16)))
            anim_tags = f"\\fscx{sc0}\\fscy{sc0}\\t(0,170,\\fscx{sc_ov}\\fscy{sc_ov})\\t(170,310,\\fscx{sc}\\fscy{sc})\\fad(60,140)"
        elif animation == "slide_up":
            move_tag = f"\\move({x_px},{min(play_res_y - 20, y_px + 70)},{x_px},{y_px},0,280)"
            anim_tags = f"{scale_tag}\\fad(180,180)"
        elif animation == "glitch_in":
            sc_a = min(240, int(round(sc * 1.18)))
            sc_b = max(40, int(round(sc * 0.92)))
            anim_tags = (
                f"{scale_tag}\\blur6\\fscx{sc_a}\\t(0,70,\\blur0\\fscx{sc_b})"
                f"\\t(70,150,\\blur4\\fscx{sc_a})\\t(150,240,\\blur0\\fscx{sc})\\fad(40,140)"
            )
        elif animation == "cinema_tracking":
            sp0 = max(2, int(letter_spacing))
            sp1 = min(28, sp0 + 12)
            anim_tags = f"{scale_tag}\\fsp{sp0}\\t(0,1800,\\fsp{sp1})\\fad(380,350)"
        else:  # none
            anim_tags = f"{scale_tag}\\fad(100,100)"

    content = (
        "[Script Info]\n"
        "Title: ShortCut Studio Free Banner\n"
        "ScriptType: v4.00+\n"
        f"PlayResX: {play_res_x}\n"
        f"PlayResY: {play_res_y}\n"
        "WrapStyle: 0\n"
        "ScaledBorderAndShadow: yes\n\n"
        "[V4+ Styles]\n"
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, "
        "OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, "
        "ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, "
        "Alignment, MarginL, MarginR, MarginV, Encoding\n"
        f"Style: Banner,{font_name},{font_sz},{primary},&H000000FF,{outline_col},{back_col},"
        f"-1,0,0,0,100,100,{int(letter_spacing)},0,{border_style},{outline_sz},{shadow_sz},5,40,40,40,1\n\n"
        "[Events]\n"
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
        f"Dialogue: 1,0:00:00.00,{end_ts},Banner,,0,0,0,,{{\\an5{move_tag}{rot_tag}{style_extra}{anim_tags}}}{wrapped_ass}\n"
    )
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(content, encoding="utf-8-sig")
    return output_path


def generate_title_card_ass(
    text: str,
    duration: float,
    output_path: Path,
    *,
    play_res_x: int = 1080,
    play_res_y: int = 1920,
    font_name: str = "Georgia",
) -> Path:
    """Generate an AAA cinematic full-screen Title Card .ass overlay (wide tracking + slow zoom)."""
    clean_text = " ".join(text.strip().split()).upper()
    font_sz = 64 if play_res_x >= play_res_y else 56
    chars_per_line = max(12, int((play_res_x * 0.78) / max(16.0, font_sz * 0.68)))
    lines = textwrap.wrap(clean_text, width=chars_per_line, break_long_words=True) or [clean_text]
    wrapped = "\\N".join(_escape_ass_text(line) for line in lines)

    x_px = play_res_x // 2
    y_px = play_res_y // 2
    end_ts = _format_ass_time(max(0.5, duration))
    zoom_ms = max(900, int(round(duration * 920)))

    content = (
        "[Script Info]\n"
        "Title: ShortCut Studio AAA Title Card\n"
        "ScriptType: v4.00+\n"
        f"PlayResX: {play_res_x}\n"
        f"PlayResY: {play_res_y}\n"
        "WrapStyle: 0\n"
        "ScaledBorderAndShadow: yes\n\n"
        "[V4+ Styles]\n"
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, "
        "OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, "
        "ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, "
        "Alignment, MarginL, MarginR, MarginV, Encoding\n"
        f"Style: TitleCard,{font_name},{font_sz},&H00F5F5F7,&H000000FF,&H00000000,&H99000000,"
        "-1,0,0,0,100,100,10,0,1,2,3,5,60,60,60,1\n\n"
        "[Events]\n"
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
        f"Dialogue: 2,0:00:00.00,{end_ts},TitleCard,,0,0,0,,"
        f"{{\\an5\\pos({x_px},{y_px})\\fsp8\\fscx95\\fscy95\\t(0,{zoom_ms},\\fsp16\\fscx105\\fscy105)\\fad(420,420)}}{wrapped}\n"
    )
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(content, encoding="utf-8-sig")
    return output_path

"""CapCut-style word-level ASS subtitle generator (UTF-8 with BOM)."""

from __future__ import annotations

from pathlib import Path

from .models import SubtitleStyle, WordItem

ACCENT_BGR_MAP = {
    "yellow": "&H0000E6FF&",
    "red": "&H004D2EFF&",
    "green": "&H0076E600&",
    "white": "&H00FFFFFF&",
}

POSITION_MAP = {
    "bottom": (2, 290),
    "center": (5, 0),
    "top": (8, 240),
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


def group_words(words: list[WordItem], max_words: int = 3) -> list[list[WordItem]]:
    """Group consecutive words into dynamic 2-4 word display chunks."""
    if not words:
        return []

    max_words = max(1, min(6, max_words))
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
                or (len(current) >= 2 and char_len > 24)
            ):
                groups.append(current)
                current = []
        current.append(w)

    if current:
        groups.append(current)

    return groups


def generate_ass_subtitles(
    words: list[WordItem],
    style: SubtitleStyle,
    output_path: Path,
) -> Path:
    """Write a CapCut-style karaoke .ass subtitle file encoded as UTF-8 with BOM."""
    alignment, margin_v = POSITION_MAP.get(style.position, (2, 290))
    accent_bgr = ACCENT_BGR_MAP.get(style.highlight_color, "&H0000E6FF&")

    header = (
        "[Script Info]\n"
        "Title: ShortCut Studio Subtitles\n"
        "ScriptType: v4.00+\n"
        "PlayResX: 1080\n"
        "PlayResY: 1920\n"
        "WrapStyle: 2\n"
        "ScaledBorderAndShadow: yes\n\n"
        "[V4+ Styles]\n"
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, "
        "OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, "
        "ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, "
        "Alignment, MarginL, MarginR, MarginV, Encoding\n"
        f"Style: Default,{style.font_name},{style.font_size},"
        "&H00FFFFFF,&H000000FF,&H00000000,&H99000000,"
        f"-1,0,0,0,100,100,0,0,1,7,4,{alignment},60,60,{margin_v},1\n\n"
        "[Events]\n"
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    )

    events: list[str] = []
    groups = group_words(words, max_words=style.words_per_group)

    for grp in groups:
        for idx, active_word in enumerate(grp):
            evt_start = active_word.start
            evt_end = active_word.end
            # Bridge tiny pauses inside the same phrase to prevent flicker
            if idx + 1 < len(grp):
                next_start = grp[idx + 1].start
                if 0.0 < next_start - evt_end < 0.15:
                    evt_end = next_start
            if evt_end <= evt_start:
                evt_end = evt_start + 0.05

            parts: list[str] = []
            for j, item in enumerate(grp):
                escaped = _escape_ass_text(item.word.strip())
                if j == idx:
                    if style.pop_animation:
                        tag = (
                            f"{{\\c{accent_bgr}"
                            f"\\t(0,65,\\fscx118\\fscy118)"
                            f"\\t(65,150,\\fscx100\\fscy100)}}"
                        )
                    else:
                        tag = f"{{\\c{accent_bgr}}}"
                    parts.append(f"{tag}{escaped}{{\\r}}")
                else:
                    parts.append(escaped)

            fade_prefix = "{\\fad(75,55)}" if idx == 0 else ""
            line_text = f"{fade_prefix}{' '.join(parts)}"
            events.append(
                f"Dialogue: 0,{_format_ass_time(evt_start)},{_format_ass_time(evt_end)},"
                f"Default,,0,0,0,,{line_text}"
            )

    content = header + "\n".join(events) + "\n"
    output_path.parent.mkdir(parents=True, exist_ok=True)
    # UTF-8 with BOM is mandatory so FFmpeg/libass renders Cyrillic cleanly on Windows
    output_path.write_text(content, encoding="utf-8-sig")
    return output_path


def generate_banner_ass(
    text: str,
    banner_style: str,
    duration: float,
    output_path: Path,
) -> Path:
    """Write a CapCut-style top hook banner .ass file (UTF-8 with BOM) with safe line wrapping."""
    import textwrap

    styles_map = {
        "white_box": ("&H00111111", "&H00FFFFFF", "&H00FFFFFF", 3, 14, 0),
        "yellow_box": ("&H00111111", "&H0000E6FF", "&H0000E6FF", 3, 14, 0),
        "red_box": ("&H00FFFFFF", "&H00382EE6", "&H00382EE6", 3, 14, 0),
        "clean_text": ("&H00FFFFFF", "&H00000000", "&H80000000", 1, 6, 3),
    }
    primary, outline_col, back_col, border_style, outline_sz, shadow_sz = styles_map.get(
        banner_style, styles_map["white_box"]
    )
    clean_text = " ".join(text.strip().split())
    lines = textwrap.wrap(clean_text, width=25) or [clean_text]
    wrapped_ass = "\\N".join(_escape_ass_text(line) for line in lines)
    font_sz = 40 if len(clean_text) > 36 else 46
    end_ts = _format_ass_time(max(0.2, duration))

    content = (
        "[Script Info]\n"
        "Title: ShortCut Studio Top Banner\n"
        "ScriptType: v4.00+\n"
        "PlayResX: 1080\n"
        "PlayResY: 1920\n"
        "WrapStyle: 0\n"
        "ScaledBorderAndShadow: yes\n\n"
        "[V4+ Styles]\n"
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, "
        "OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, "
        "ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, "
        "Alignment, MarginL, MarginR, MarginV, Encoding\n"
        f"Style: Banner,Montserrat ExtraBold,{font_sz},{primary},&H000000FF,{outline_col},{back_col},"
        f"-1,0,0,0,100,100,0,0,{border_style},{outline_sz},{shadow_sz},8,80,80,140,1\n\n"
        "[Events]\n"
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
        f"Dialogue: 1,0:00:00.00,{end_ts},Banner,,0,0,0,,{{\\fad(120,120)}}{wrapped_ass}\n"
    )
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(content, encoding="utf-8-sig")
    return output_path

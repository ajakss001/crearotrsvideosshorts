use std::ops::RangeInclusive;

use egui::{
    Align, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect,
    Response, RichText, Rounding, Sense, Stroke, TextStyle, Vec2,
};

// 4-Level Apple / DaVinci / Premiere Dark Surface Hierarchy
pub const BG_STAGE: Color32 = Color32::from_rgb(10, 10, 12); // #0A0A0C (Strictly monitor backdrop)
pub const BG_MONITOR_EMPTY: Color32 = Color32::from_rgb(17, 17, 21); // #111115
pub const BG_PANEL: Color32 = Color32::from_rgb(20, 20, 24); // #141418 (TopBar, Sidebars, Timeline, Status)
pub const BG_CARD: Color32 = Color32::from_rgb(26, 26, 32); // #1A1A20 (Section & clip cards)
pub const BG_INPUT: Color32 = Color32::from_rgb(28, 28, 34); // #1C1C22 (Inputs, segmented track, tiles)
pub const BG_GHOST_HOVER: Color32 = Color32::from_rgb(36, 36, 44); // #24242C (Flat button hover)
pub const BG_HOVER: Color32 = Color32::from_rgb(42, 42, 51); // #2A2A33
pub const BG_ACTIVE_TILE: Color32 = Color32::from_rgb(46, 46, 56); // #2E2E38 (Lifted active tile — no white fill)

// Single Accent Color (#0A84FF Apple Pro Blue)
pub const ACCENT: Color32 = Color32::from_rgb(10, 132, 255);

// Hairline Borders (premultiplied white at 6%, 9%, 13% opacity)
pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(16, 16, 16, 16);
pub const BORDER_DIVIDER: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
pub const BORDER_DASH: Color32 = Color32::from_rgba_premultiplied(32, 32, 32, 32);

// Text Hierarchy
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(245, 245, 247); // #F5F5F7
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(174, 174, 178); // #AEAEB2
pub const TEXT_MUTED: Color32 = Color32::from_rgb(142, 142, 147); // #8E8E93

// Semantic Status Dots
pub const STATUS_GREEN: Color32 = Color32::from_rgb(48, 209, 88);
pub const STATUS_AMBER: Color32 = Color32::from_rgb(255, 159, 10);
pub const STATUS_RED: Color32 = Color32::from_rgb(255, 69, 58);

// Unified Corner Radii
pub const RADIUS_CTRL: f32 = 6.0;
pub const RADIUS_CARD: f32 = 8.0;
pub const RADIUS_MONITOR: f32 = 10.0;

pub fn install_pro_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for p in [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(p) {
            fonts
                .font_data
                .insert("pro_ui".to_owned(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "pro_ui".to_owned());
            break;
        }
    }
    for p in [
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\lucon.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(p) {
            fonts
                .font_data
                .insert("pro_mono".to_owned(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "pro_mono".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply_pro_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.5);
    style.spacing.indent = 14.0;
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(14.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_CARD;
    visuals.faint_bg_color = BG_CARD;
    visuals.extreme_bg_color = BG_STAGE;
    visuals.window_rounding = Rounding::same(RADIUS_CARD);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_DIVIDER);
    visuals.menu_rounding = Rounding::same(RADIUS_CTRL);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.rounding = Rounding::same(RADIUS_CTRL);

    visuals.widgets.inactive.bg_fill = BG_INPUT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(RADIUS_CTRL);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_DIVIDER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = Rounding::same(RADIUS_CTRL);

    visuals.widgets.active.bg_fill = BG_ACTIVE_TILE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.rounding = Rounding::same(RADIUS_CTRL);

    visuals.selection.bg_fill = BG_ACTIVE_TILE;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    style.visuals = visuals;
    ctx.set_style(style);
}

pub fn format_timecode(seconds: f64) -> String {
    let clamped = seconds.max(0.0);
    let total_cs = (clamped * 100.0).round() as u64;
    let cs = total_cs % 100;
    let total_s = total_cs / 100;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h:02}:{m:02}:{s:02}.{cs:02}")
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| -> u8 {
        (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

pub fn ghost_button_tinted(ui: &mut egui::Ui, text: &str, base_color: Color32) -> Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), base_color));
    let pad_x = 11.0_f32;
    let w = (galley.size().x + pad_x * 2.0).max(28.0);
    let h = 28.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
    let pressed = resp.is_pointer_button_down_on();
    let p = ui.painter_at(rect);

    if pressed {
        p.rect_filled(rect, Rounding::same(RADIUS_CTRL), BG_ACTIVE_TILE);
        p.rect_stroke(
            rect,
            Rounding::same(RADIUS_CTRL),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 44)),
        );
    } else if hover_t > 0.01 {
        p.rect_filled(
            rect,
            Rounding::same(RADIUS_CTRL),
            Color32::from_rgba_unmultiplied(46, 46, 58, (235.0 * hover_t) as u8),
        );
        p.rect_stroke(
            rect,
            Rounding::same(RADIUS_CTRL),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(255, 255, 255, (40.0 * hover_t) as u8),
            ),
        );
    }

    let txt_col = if pressed {
        Color32::WHITE
    } else if base_color == TEXT_SECONDARY {
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t)
    } else {
        lerp_color(base_color, Color32::WHITE, 0.25 * hover_t)
    };
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, txt_col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn ghost_button(ui: &mut egui::Ui, text: &str) -> Response {
    ghost_button_tinted(ui, text, TEXT_SECONDARY)
}

pub fn secondary_button(ui: &mut egui::Ui, text: &str) -> Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), TEXT_PRIMARY));
    let pad_x = 12.0_f32;
    let w = (galley.size().x + pad_x * 2.0).max(56.0);
    let h = 28.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
    let pressed = resp.is_pointer_button_down_on();
    let p = ui.painter_at(rect);

    let (fill, stroke, txt_col) = if pressed {
        (
            Color32::from_rgb(56, 56, 68),
            Stroke::new(1.0_f32, ACCENT),
            Color32::WHITE,
        )
    } else {
        (
            lerp_color(BG_GHOST_HOVER, BG_ACTIVE_TILE, hover_t),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(255, 255, 255, (52.0 * hover_t).max(16.0) as u8),
            ),
            lerp_color(TEXT_PRIMARY, Color32::WHITE, hover_t),
        )
    };
    p.rect_filled(rect, Rounding::same(RADIUS_CTRL), fill);
    p.rect_stroke(rect, Rounding::same(RADIUS_CTRL), stroke);
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, txt_col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn ghost_toggle(ui: &mut egui::Ui, active: bool, text: &str) -> Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), TEXT_PRIMARY));
    let pad_x = 10.0_f32;
    let w = (galley.size().x + pad_x * 2.0).max(28.0);
    let h = 26.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
    let pressed = resp.is_pointer_button_down_on();
    let p = ui.painter_at(rect);

    let (fill, stroke, txt_col) = if active {
        let base_fill = if pressed { Color32::from_rgb(56, 56, 68) } else { BG_ACTIVE_TILE };
        (
            lerp_color(base_fill, Color32::from_rgb(54, 54, 66), hover_t),
            Stroke::new(1.0_f32, ACCENT),
            TEXT_PRIMARY,
        )
    } else if pressed {
        (
            BG_ACTIVE_TILE,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 44)),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(46, 46, 58, (220.0 * hover_t) as u8),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(255, 255, 255, (38.0 * hover_t) as u8),
            ),
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
        )
    };
    if fill.a() > 0 {
        p.rect_filled(rect, Rounding::same(RADIUS_CTRL), fill);
    }
    if stroke.width > 0.0 && stroke.color.a() > 0 {
        p.rect_stroke(rect, Rounding::same(RADIUS_CTRL), stroke);
    }
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, txt_col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn accent_cta_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> Response {
    let font = FontId::new(12.5, FontFamily::Proportional);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE));
    let w = (galley.size().x + 28.0).max(108.0);
    let h = 31.0_f32;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), sense);
    let hover_t = if enabled {
        ui.ctx().animate_bool_responsive(resp.id, resp.hovered())
    } else {
        0.0
    };
    let pressed = enabled && resp.is_pointer_button_down_on();
    let p = ui.painter_at(rect);

    let (fill, stroke, text_col) = if !enabled {
        (BG_ACTIVE_TILE, Stroke::NONE, TEXT_MUTED)
    } else if pressed {
        (
            Color32::from_rgb(0, 110, 224),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 64)),
            Color32::WHITE,
        )
    } else {
        (
            lerp_color(ACCENT, Color32::from_rgb(36, 152, 255), hover_t),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(255, 255, 255, (52.0 * hover_t) as u8),
            ),
            Color32::WHITE,
        )
    };
    p.rect_filled(rect, Rounding::same(7.0), fill);
    if stroke.width > 0.0 && stroke.color.a() > 0 {
        p.rect_stroke(rect, Rounding::same(7.0), stroke);
    }
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, text_col);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn section_card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(RADIUS_CARD))
        .inner_margin(Margin::symmetric(13.0, 11.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(
                    RichText::new(title)
                        .size(11.0)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);
            }
            body(ui);
        });
    ui.add_space(10.0);
}

pub fn collapsible_card(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    let mem_id = ui.make_persistent_id(format!("pro_card_{id}"));
    let mut open = ui.ctx().data_mut(|d| d.get_temp::<bool>(mem_id).unwrap_or(default_open));

    egui::Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(RADIUS_CARD))
        .inner_margin(Margin::symmetric(13.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let (hdr_rect, hdr_resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), 20.0),
                Sense::click(),
            );
            let hdr_resp = hdr_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if hdr_resp.clicked() {
                open = !open;
                ui.ctx().data_mut(|d| d.insert_temp(mem_id, open));
            }
            let p = ui.painter_at(hdr_rect);
            let arrow = if open { "▾" } else { "▸" };
            let col = if hdr_resp.hovered() { TEXT_PRIMARY } else { TEXT_MUTED };
            p.text(
                Pos2::new(hdr_rect.left(), hdr_rect.center().y),
                Align2::LEFT_CENTER,
                format!("{arrow}  {title}"),
                FontId::new(11.5, FontFamily::Proportional),
                col,
            );
            if open {
                ui.add_space(6.0);
                body(ui);
            }
        });
    ui.add_space(10.0);
}

pub fn with_tip(resp: Response, title: &str, desc: &str) -> Response {
    let t = title.to_string();
    let d = desc.to_string();
    resp.on_hover_ui(move |ui| {
        ui.set_max_width(280.0);
        if !t.is_empty() {
            ui.label(RichText::new(&t).strong().size(12.0).color(TEXT_PRIMARY));
        }
        if !d.is_empty() {
            ui.label(RichText::new(&d).size(11.5).color(TEXT_SECONDARY));
        }
    })
}

#[allow(dead_code)]
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    items: &[(T, &str)],
) -> bool {
    let mut changed = false;
    let n = items.len().max(1);
    let total_w = ui.available_width().max(120.0);
    let h = 30.0_f32;
    let (outer, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    let p = ui.painter_at(outer);

    p.rect_filled(outer, Rounding::same(RADIUS_CARD), BG_INPUT);
    p.rect_stroke(outer, Rounding::same(RADIUS_CARD), Stroke::new(1.0_f32, BORDER_SUBTLE));

    let pad = 3.0_f32;
    let inner_w = (outer.width() - pad * 2.0).max(40.0);
    let item_w = inner_w / n as f32;

    for (idx, (val, label)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(outer.left() + pad + idx as f32 * item_w, outer.top() + pad),
            Vec2::new(item_w, h - pad * 2.0),
        );
        let id = ui.make_persistent_id(("seg", outer.min.x as i32, outer.min.y as i32, idx));
        let resp = ui.interact(cell, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = *current == *val;

        if active {
            p.rect_filled(cell, Rounding::same(RADIUS_CTRL), BG_ACTIVE_TILE);
            p.rect_stroke(cell, Rounding::same(RADIUS_CTRL), Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28)));
        } else if resp.hovered() {
            p.rect_filled(cell, Rounding::same(RADIUS_CTRL), BG_GHOST_HOVER);
        }

        let txt_col = if active { TEXT_PRIMARY } else { TEXT_MUTED };
        p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::new(11.5, FontFamily::Proportional),
            txt_col,
        );

        if resp.clicked() && !active {
            *current = *val;
            changed = true;
        }
    }
    ui.add_space(4.0);
    changed
}

pub fn segmented_control_tips<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    items: &[(T, &str, &str)],
) -> bool {
    let mut changed = false;
    let n = items.len().max(1);
    let total_w = ui.available_width().max(120.0);
    let h = 30.0_f32;
    let (outer, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    let p = ui.painter_at(outer);

    p.rect_filled(outer, Rounding::same(RADIUS_CARD), BG_INPUT);
    p.rect_stroke(outer, Rounding::same(RADIUS_CARD), Stroke::new(1.0_f32, BORDER_SUBTLE));

    let pad = 3.0_f32;
    let inner_w = (outer.width() - pad * 2.0).max(40.0);
    let item_w = inner_w / n as f32;

    for (idx, (val, label, tip)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(outer.left() + pad + idx as f32 * item_w, outer.top() + pad),
            Vec2::new(item_w, h - pad * 2.0),
        );
        let id = ui.make_persistent_id(("segt", outer.min.x as i32, outer.min.y as i32, idx));
        let resp = ui
            .interact(cell, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let resp = if !tip.is_empty() {
            with_tip(resp, label, tip)
        } else {
            resp
        };
        let active = *current == *val;

        if active {
            p.rect_filled(cell, Rounding::same(RADIUS_CTRL), BG_ACTIVE_TILE);
            p.rect_stroke(
                cell,
                Rounding::same(RADIUS_CTRL),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
            );
        } else if resp.hovered() {
            p.rect_filled(cell, Rounding::same(RADIUS_CTRL), BG_GHOST_HOVER);
        }

        let txt_col = if active { TEXT_PRIMARY } else { TEXT_MUTED };
        p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::new(11.5, FontFamily::Proportional),
            txt_col,
        );

        if resp.clicked() && !active {
            *current = *val;
            changed = true;
        }
    }
    ui.add_space(4.0);
    changed
}

pub fn grid_selector<T: Clone + PartialEq>(
    ui: &mut egui::Ui,
    cols: usize,
    current: &mut T,
    items: &[(T, &str)],
) -> bool {
    let mut changed = false;
    let cols = cols.max(1);
    let gap = 6.0_f32;
    let avail_w = ui.available_width().max(100.0);
    let tile_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);
    let tile_h = 30.0_f32;

    for (row_idx, chunk) in items.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (col_idx, (val, label)) in chunk.iter().enumerate() {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(tile_w, tile_h), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let active = *current == *val;
                let fill = if active {
                    BG_ACTIVE_TILE
                } else if resp.hovered() {
                    BG_GHOST_HOVER
                } else {
                    BG_INPUT
                };
                let stroke = if active {
                    Stroke::new(1.0_f32, ACCENT)
                } else {
                    Stroke::new(1.0_f32, BORDER_SUBTLE)
                };
                let p = ui.painter_at(rect);
                p.rect_filled(rect, Rounding::same(RADIUS_CTRL), fill);
                p.rect_stroke(rect, Rounding::same(RADIUS_CTRL), stroke);
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    *label,
                    FontId::new(11.5, FontFamily::Proportional),
                    if active { TEXT_PRIMARY } else { TEXT_SECONDARY },
                );
                if resp.clicked() && !active {
                    *current = val.clone();
                    changed = true;
                }
                let _ = (row_idx, col_idx);
            }
        });
        ui.add_space(4.0);
    }
    changed
}

pub fn grid_selector_tips<T: Clone + PartialEq>(
    ui: &mut egui::Ui,
    cols: usize,
    current: &mut T,
    items: &[(T, &str, &str)],
) -> bool {
    let mut changed = false;
    let cols = cols.max(1);
    let gap = 6.0_f32;
    let avail_w = ui.available_width().max(100.0);
    let tile_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);
    let tile_h = 30.0_f32;

    for chunk in items.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (val, label, tip) in chunk {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(tile_w, tile_h), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let resp = if !tip.is_empty() {
                    with_tip(resp, label, tip)
                } else {
                    resp
                };
                let active = *current == *val;
                let fill = if active {
                    BG_ACTIVE_TILE
                } else if resp.hovered() {
                    BG_GHOST_HOVER
                } else {
                    BG_INPUT
                };
                let stroke = if active {
                    Stroke::new(1.0_f32, ACCENT)
                } else {
                    Stroke::new(1.0_f32, BORDER_SUBTLE)
                };
                let p = ui.painter_at(rect);
                p.rect_filled(rect, Rounding::same(RADIUS_CTRL), fill);
                p.rect_stroke(rect, Rounding::same(RADIUS_CTRL), stroke);
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    *label,
                    FontId::new(11.5, FontFamily::Proportional),
                    if active { TEXT_PRIMARY } else { TEXT_SECONDARY },
                );
                if resp.clicked() && !active {
                    *current = val.clone();
                    changed = true;
                }
            }
        });
        ui.add_space(4.0);
    }
    changed
}

pub fn pro_slider_f32(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut f32,
    range: RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).abs().max(1e-6);

    let formatted = if suffix.is_empty() {
        format!("{:.prec$}", *val, prec = decimals)
    } else {
        format!("{:.prec$}{suffix}", *val, prec = decimals)
    };

    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.0).color(TEXT_SECONDARY));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(formatted)
                    .monospace()
                    .size(11.5)
                    .color(TEXT_PRIMARY),
            );
        });
    });

    let avail_w = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, 16.0), Sense::click_and_drag());
    let mut changed = false;

    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let pad = 6.0_f32;
            let track_w = (rect.width() - pad * 2.0).max(10.0);
            let frac = ((pos.x - (rect.left() + pad)) / track_w).clamp(0.0, 1.0);
            let next = (min + frac * span).clamp(min, max);
            if (next - *val).abs() > 1e-6 {
                *val = next;
                changed = true;
            }
        }
    }

    let p = ui.painter_at(rect);
    let pad = 6.0_f32;
    let y = rect.center().y;
    let x0 = rect.left() + pad;
    let x1 = rect.right() - pad;
    let tw = (x1 - x0).max(1.0);

    let norm = ((*val - min) / span).clamp(0.0, 1.0);
    let thumb_x = x0 + norm * tw;

    // Track background
    let track_rect = Rect::from_min_max(Pos2::new(x0, y - 1.75), Pos2::new(x1, y + 1.75));
    p.rect_filled(track_rect, Rounding::same(2.0), Color32::from_rgb(44, 44, 54));

    // Accent fill (from zero center if signed range, else from start)
    let fill_start_x = if min < 0.0 && max > 0.0 {
        let zero_norm = (-min / span).clamp(0.0, 1.0);
        x0 + zero_norm * tw
    } else {
        x0
    };
    let (fx0, fx1) = if thumb_x >= fill_start_x {
        (fill_start_x, thumb_x)
    } else {
        (thumb_x, fill_start_x)
    };
    if (fx1 - fx0).abs() > 0.5 {
        p.rect_filled(
            Rect::from_min_max(Pos2::new(fx0, y - 1.75), Pos2::new(fx1, y + 1.75)),
            Rounding::same(2.0),
            ACCENT,
        );
    }

    // Crisp thumb circle
    let r = if resp.hovered() || resp.dragged() { 6.5 } else { 5.5 };
    p.circle_filled(Pos2::new(thumb_x, y), r, TEXT_PRIMARY);
    p.circle_stroke(Pos2::new(thumb_x, y), r, Stroke::new(1.0_f32, BG_STAGE));

    ui.add_space(4.0);
    changed
}

pub fn pro_slider_f32_tip(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut f32,
    range: RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
    tip_title: &str,
    tip_desc: &str,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).abs().max(1e-6);

    let formatted = if suffix.is_empty() {
        format!("{:.prec$}", *val, prec = decimals)
    } else {
        format!("{:.prec$}{suffix}", *val, prec = decimals)
    };

    ui.horizontal(|ui| {
        let lr = ui.label(RichText::new(label).size(12.0).color(TEXT_SECONDARY));
        if !tip_desc.is_empty() {
            let _ = with_tip(lr, tip_title, tip_desc);
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(formatted)
                    .monospace()
                    .size(11.5)
                    .color(TEXT_PRIMARY),
            );
        });
    });

    let avail_w = ui.available_width().max(80.0);
    let sense = if ui.is_enabled() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, 16.0), sense);
    let resp = if !tip_desc.is_empty() {
        with_tip(resp, tip_title, tip_desc)
    } else {
        resp
    };
    let mut changed = false;

    if ui.is_enabled() && (resp.clicked() || resp.dragged()) {
        if let Some(pos) = resp.interact_pointer_pos() {
            let pad = 6.0_f32;
            let track_w = (rect.width() - pad * 2.0).max(10.0);
            let frac = ((pos.x - (rect.left() + pad)) / track_w).clamp(0.0, 1.0);
            let next = (min + frac * span).clamp(min, max);
            if (next - *val).abs() > 1e-6 {
                *val = next;
                changed = true;
            }
        }
    }

    let p = ui.painter_at(rect);
    let pad = 6.0_f32;
    let y = rect.center().y;
    let x0 = rect.left() + pad;
    let x1 = rect.right() - pad;
    let tw = (x1 - x0).max(1.0);

    let norm = ((*val - min) / span).clamp(0.0, 1.0);
    let thumb_x = x0 + norm * tw;

    let track_rect = Rect::from_min_max(Pos2::new(x0, y - 1.75), Pos2::new(x1, y + 1.75));
    p.rect_filled(track_rect, Rounding::same(2.0), Color32::from_rgb(44, 44, 54));

    let fill_start_x = if min < 0.0 && max > 0.0 {
        let zero_norm = (-min / span).clamp(0.0, 1.0);
        x0 + zero_norm * tw
    } else {
        x0
    };
    let (fx0, fx1) = if thumb_x >= fill_start_x {
        (fill_start_x, thumb_x)
    } else {
        (thumb_x, fill_start_x)
    };
    if (fx1 - fx0).abs() > 0.5 {
        p.rect_filled(
            Rect::from_min_max(Pos2::new(fx0, y - 1.75), Pos2::new(fx1, y + 1.75)),
            Rounding::same(2.0),
            ACCENT,
        );
    }

    let r = if resp.hovered() || resp.dragged() { 6.5 } else { 5.5 };
    p.circle_filled(Pos2::new(thumb_x, y), r, TEXT_PRIMARY);
    p.circle_stroke(Pos2::new(thumb_x, y), r, Stroke::new(1.0_f32, BG_STAGE));

    ui.add_space(4.0);
    changed
}

pub fn pro_slider_i32_tip(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut i32,
    range: RangeInclusive<i32>,
    suffix: &str,
    tip_title: &str,
    tip_desc: &str,
) -> bool {
    let mut f = *val as f32;
    let min = *range.start();
    let max = *range.end();
    if pro_slider_f32_tip(ui, label, &mut f, (min as f32)..=(max as f32), suffix, 0, tip_title, tip_desc) {
        let next = (f.round() as i32).clamp(min, max);
        if next != *val {
            *val = next;
            return true;
        }
    }
    false
}

pub fn pro_slider_i32(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut i32,
    range: RangeInclusive<i32>,
    suffix: &str,
) -> bool {
    let mut f = *val as f32;
    let min = *range.start();
    let max = *range.end();
    if pro_slider_f32(ui, label, &mut f, (min as f32)..=(max as f32), suffix, 0) {
        let next = (f.round() as i32).clamp(min, max);
        if next != *val {
            *val = next;
            return true;
        }
    }
    false
}

pub fn pro_slider_u32(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut u32,
    range: RangeInclusive<u32>,
    suffix: &str,
) -> bool {
    let mut f = *val as f32;
    let min = *range.start();
    let max = *range.end();
    if pro_slider_f32(ui, label, &mut f, (min as f32)..=(max as f32), suffix, 0) {
        let next = (f.round() as u32).clamp(min, max);
        if next != *val {
            *val = next;
            return true;
        }
    }
    false
}

pub fn draw_dashed_rect(painter: &egui::Painter, rect: Rect, dash: f32, gap: f32, stroke: Stroke) {
    let draw_seg_h = |x0: f32, x1: f32, y: f32| {
        let mut x = x0;
        while x < x1 {
            let end = (x + dash).min(x1);
            painter.line_segment([Pos2::new(x, y), Pos2::new(end, y)], stroke);
            x += dash + gap;
        }
    };
    let draw_seg_v = |x: f32, y0: f32, y1: f32| {
        let mut y = y0;
        while y < y1 {
            let end = (y + dash).min(y1);
            painter.line_segment([Pos2::new(x, y), Pos2::new(x, end)], stroke);
            y += dash + gap;
        }
    };
    draw_seg_h(rect.left(), rect.right(), rect.top());
    draw_seg_h(rect.left(), rect.right(), rect.bottom());
    draw_seg_v(rect.left(), rect.top(), rect.bottom());
    draw_seg_v(rect.right(), rect.top(), rect.bottom());
}

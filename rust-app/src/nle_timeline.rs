use egui::{Align2, Color32, FontId, Pos2, Rect, Rounding, ScrollArea, Sense, Stroke, Vec2};

use crate::nle_models::{NleSelection, NleSequence};
use crate::theme::{
    with_tip, ACCENT, BG_CARD, BG_PANEL, BORDER_DIVIDER, BORDER_SUBTLE, RADIUS_CARD,
    STATUS_AMBER, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum NleDragMode {
    None,
    Playhead,
    Move(NleSelection),
    TrimLeft(NleSelection),
    TrimRight(NleSelection),
}

#[derive(Default)]
pub struct NleTimelineAction {
    pub seeked: bool,
    pub fast_scrub: bool,
    pub mutated: bool,
    pub selection_changed: bool,
}

pub struct NleTimelineWidget {
    pub zoom: f32,
    pub snap_enabled: bool,
    drag_mode: NleDragMode,
    drag_start_x: f32,
    drag_orig_tl_start: f64,
    drag_orig_src_start: f64,
    drag_orig_src_end: f64,
    snap_guide_t: Option<f64>,
}

impl Default for NleTimelineWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl NleTimelineWidget {
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            snap_enabled: true,
            drag_mode: NleDragMode::None,
            drag_start_x: 0.0,
            drag_orig_tl_start: 0.0,
            drag_orig_src_start: 0.0,
            drag_orig_src_end: 0.0,
            snap_guide_t: None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        nle: &mut NleSequence,
        current_time: &mut f64,
        selection: &mut NleSelection,
        on_before_mutate: &mut dyn FnMut(&NleSequence),
    ) -> NleTimelineAction {
        let mut act = NleTimelineAction::default();

        let ctrl_wheel = ui.input(|i| if i.modifiers.ctrl { i.raw_scroll_delta.y } else { 0.0 });
        if ctrl_wheel.abs() > 0.1 {
            let delta = if ctrl_wheel > 0.0 { 0.6 } else { -0.6 };
            self.zoom = (self.zoom + delta).clamp(1.0, 20.0);
        }

        let header_w = 78.0_f32;
        let ruler_h = 22.0_f32;
        let t1_h = 26.0_f32;
        let v2_h = 32.0_f32;
        let v1_h = 36.0_f32;
        let a1_h = 28.0_f32;
        let a2_h = 26.0_f32;
        let tl_h = ruler_h + t1_h + v2_h + v1_h + a1_h + a2_h; // 170.0

        let content_dur = nle.total_duration();
        let display_dur = (content_dur + 4.0).max(20.0);

        egui::Frame::none()
            .fill(BG_PANEL)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(RADIUS_CARD))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;

                    // Fixed Left Track Header Column (TC / T1 / V2 / V1 / A1 / A2)
                    let (hrect, _) =
                        ui.allocate_exact_size(Vec2::new(header_w, tl_h), Sense::hover());
                    let hp = ui.painter_at(hrect);
                    hp.rect_filled(hrect, Rounding::ZERO, BG_CARD);

                    let y_t1 = hrect.top() + ruler_h;
                    let y_v2 = y_t1 + t1_h;
                    let y_v1 = y_v2 + v2_h;
                    let y_a1 = y_v1 + v1_h;
                    let y_a2 = y_a1 + a1_h;

                    hp.text(
                        Pos2::new(hrect.left() + 10.0, hrect.top() + ruler_h * 0.5),
                        Align2::LEFT_CENTER,
                        "TC",
                        FontId::monospace(10.0),
                        TEXT_MUTED,
                    );

                    // Helper closure for interactive eye/mute buttons in track headers
                    let draw_hdr_toggle = |y: f32, h: f32, label: &str, col: Color32, glyph: &str, is_on: bool, tip_title: &str, tip_desc: &str| -> bool {
                        hp.rect_filled(
                            Rect::from_min_size(Pos2::new(hrect.left() + 2.0, y + 6.0), Vec2::new(3.0, h - 12.0)),
                            Rounding::same(1.5),
                            if is_on { col } else { Color32::from_rgb(60, 60, 70) },
                        );
                        hp.text(
                            Pos2::new(hrect.left() + 11.0, y + h * 0.5),
                            Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(11.5),
                            if is_on { TEXT_PRIMARY } else { TEXT_MUTED },
                        );
                        let br = Rect::from_center_size(Pos2::new(hrect.right() - 18.0, y + h * 0.5), Vec2::new(22.0, 18.0));
                        let id = ui.make_persistent_id(("nle_tr_btn", label));
                        let resp = ui.interact(br, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let resp = with_tip(resp, tip_title, tip_desc);
                        if resp.hovered() {
                            hp.rect_filled(br, Rounding::same(4.0), Color32::from_rgba_unmultiplied(255, 255, 255, 22));
                        }
                        hp.text(
                            br.center(),
                            Align2::CENTER_CENTER,
                            glyph,
                            FontId::proportional(11.0),
                            if is_on { TEXT_SECONDARY } else { Color32::from_rgb(100, 100, 110) },
                        );
                        resp.clicked()
                    };

                    if draw_hdr_toggle(y_t1, t1_h, "T1", Color32::from_rgb(255, 214, 10), if nle.track_t1_visible { "👁" } else { "—" }, nle.track_t1_visible, "Дорожка титров T1", "Включить или скрыть показ текстовых титров поверх ролика.") {
                        nle.track_t1_visible = !nle.track_t1_visible;
                    }
                    if draw_hdr_toggle(y_v2, v2_h, "V2", Color32::from_rgb(48, 209, 88), if nle.track_v2_visible { "👁" } else { "—" }, nle.track_v2_visible, "Дорожка наложений V2", "Второй слой: B-roll, фото, логотипы PNG и стикеры поверх V1.") {
                        nle.track_v2_visible = !nle.track_v2_visible;
                    }
                    if draw_hdr_toggle(y_v1, v1_h, "V1", ACCENT, if nle.track_v1_visible { "👁" } else { "—" }, nle.track_v1_visible, "Основная дорожка V1", "Главный видеоряд ролика. Кликните и тяните клип или его края для обрезки.") {
                        nle.track_v1_visible = !nle.track_v1_visible;
                    }
                    if draw_hdr_toggle(y_a1, a1_h, "A1", Color32::from_rgb(100, 210, 255), if !nle.track_a1_muted { "🔊" } else { "🔇" }, !nle.track_a1_muted, "Аудиодорожка A1", "Голос, озвучка или дополнительные звуковые эффекты. Клик — Mute.") {
                        nle.track_a1_muted = !nle.track_a1_muted;
                    }
                    if draw_hdr_toggle(y_a2, a2_h, "A2", Color32::from_rgb(191, 90, 242), if !nle.track_a2_muted { "🔊" } else { "🔇" }, !nle.track_a2_muted, "Музыкальная дорожка A2", "Фоновая музыка и саунддизайн. Клик — заглушить дорожку.") {
                        nle.track_a2_muted = !nle.track_a2_muted;
                    }

                    for y in [y_t1, y_v2, y_v1, y_a1, y_a2] {
                        hp.line_segment([Pos2::new(hrect.left(), y), Pos2::new(hrect.right(), y)], Stroke::new(1.0_f32, BORDER_SUBTLE));
                    }
                    hp.line_segment([hrect.right_top(), hrect.right_bottom()], Stroke::new(1.0_f32, BORDER_DIVIDER));

                    // Right scrollable multi-track lane area
                    let avail_w = ui.available_width().max(260.0);
                    let total_w = (avail_w * self.zoom.clamp(1.0, 20.0)).max(avail_w);

                    ScrollArea::horizontal()
                        .id_salt("nle_full_timeline_scroll")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(total_w, tl_h),
                                Sense::click_and_drag(),
                            );
                            let p = ui.painter_at(rect);

                            let ry_t1 = rect.top() + ruler_h;
                            let ry_v2 = ry_t1 + t1_h;
                            let ry_v1 = ry_v2 + v2_h;
                            let ry_a1 = ry_v1 + v1_h;
                            let ry_a2 = ry_a1 + a1_h;

                            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, ry_t1)), 0.0, BG_CARD);
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_t1), Pos2::new(rect.max.x, ry_v2)), 0.0, Color32::from_rgb(20, 20, 26));
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_v2), Pos2::new(rect.max.x, ry_v1)), 0.0, Color32::from_rgb(18, 18, 23));
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_v1), Pos2::new(rect.max.x, ry_a1)), 0.0, BG_PANEL);
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_a1), Pos2::new(rect.max.x, ry_a2)), 0.0, Color32::from_rgb(17, 17, 22));
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_a2), rect.max), 0.0, Color32::from_rgb(16, 16, 20));

                            for y in [ry_t1, ry_v2, ry_v1, ry_a1, ry_a2] {
                                p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0_f32, BORDER_SUBTLE));
                            }

                            let time_to_x = |t: f64| -> f32 {
                                rect.left() + ((t / display_dur) as f32) * rect.width()
                            };
                            let x_to_time = |x: f32| -> f64 {
                                (((x - rect.left()) / rect.width().max(1.0)) as f64 * display_dur)
                                    .clamp(0.0, display_dur)
                            };
                            let px_per_sec = rect.width() / display_dur as f32;

                            // Time Ruler
                            let intervals = [1_u32, 2, 5, 10, 15, 30, 60, 120, 300, 600];
                            let step_s = intervals.iter().copied().find(|&s| s as f32 * px_per_sec >= 68.0).unwrap_or(600);
                            let mut ts = 0_u32;
                            while (ts as f64) <= display_dur {
                                let x = time_to_x(ts as f64);
                                p.line_segment(
                                    [Pos2::new(x, rect.top() + 13.0), Pos2::new(x, ry_t1)],
                                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
                                );
                                p.text(
                                    Pos2::new(x + 4.0, rect.top() + 2.0),
                                    Align2::LEFT_TOP,
                                    format!("{:02}:{:02}", ts / 60, ts % 60),
                                    FontId::monospace(10.0),
                                    TEXT_MUTED,
                                );
                                ts += step_s;
                            }

                            // Helper to draw a clip block
                            let draw_block = |r: Rect, base_col: Color32, is_sel: bool, label: &str, muted: bool| {
                                let fill_a = if muted { 70 } else if is_sel { 205 } else { 150 };
                                let fill = Color32::from_rgba_unmultiplied(base_col.r(), base_col.g(), base_col.b(), fill_a);
                                p.rect_filled(r, Rounding::same(4.5), fill);
                                let brd = if is_sel { Stroke::new(1.8_f32, Color32::WHITE) } else { Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 55)) };
                                p.rect_stroke(r, Rounding::same(4.5), brd);
                                if is_sel {
                                    // Crisp left/right trim grip handles
                                    p.rect_filled(Rect::from_min_max(r.min, Pos2::new((r.min.x + 4.0).min(r.max.x), r.max.y)), Rounding::same(2.0), Color32::WHITE);
                                    p.rect_filled(Rect::from_min_max(Pos2::new((r.max.x - 4.0).max(r.min.x), r.min.y), r.max), Rounding::same(2.0), Color32::WHITE);
                                }
                                if r.width() > 30.0 {
                                    let short: String = label.chars().take(((r.width() - 12.0) / 6.5).max(3.0) as usize).collect();
                                    p.text(
                                        Pos2::new(r.left() + 8.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        short,
                                        FontId::proportional(10.5),
                                        Color32::WHITE,
                                    );
                                }
                            };

                            // Hit-test list built simultaneously while drawing
                            let mut hit_boxes: Vec<(Rect, NleSelection)> = Vec::new();

                            // T1 Text Clips
                            for (i, tc) in nle.text_clips.iter().enumerate() {
                                let x1 = time_to_x(tc.timeline_start);
                                let x2 = time_to_x(tc.timeline_end).max(x1 + 12.0);
                                let r = Rect::from_min_max(Pos2::new(x1, ry_t1 + 3.0), Pos2::new(x2, ry_v2 - 3.0));
                                let sel = *selection == NleSelection::Text(i);
                                draw_block(r, Color32::from_rgb(205, 165, 20), sel, &tc.text, !nle.track_t1_visible);
                                hit_boxes.push((r, NleSelection::Text(i)));
                            }

                            // V2 & V1 Video Clips
                            for (i, vc) in nle.video_clips.iter().enumerate() {
                                let (y0, y1, vis) = if vc.track == 1 {
                                    (ry_v2 + 3.0, ry_v1 - 3.0, nle.track_v2_visible)
                                } else {
                                    (ry_v1 + 3.0, ry_a1 - 3.0, nle.track_v1_visible)
                                };
                                let x1 = time_to_x(vc.timeline_start);
                                let x2 = time_to_x(vc.timeline_end()).max(x1 + 12.0);
                                let r = Rect::from_min_max(Pos2::new(x1, y0), Pos2::new(x2, y1));
                                let sel = *selection == NleSelection::Video(i);
                                let c = Color32::from_rgb(vc.color_tag[0], vc.color_tag[1], vc.color_tag[2]);
                                let lbl = if (vc.speed - 1.0).abs() > 0.05 {
                                    format!("{} ({:.1}×)", vc.name, vc.speed)
                                } else {
                                    vc.name.clone()
                                };
                                draw_block(r, c, sel, &lbl, !vis || vc.muted);
                                hit_boxes.push((r, NleSelection::Video(i)));
                            }

                            // A1 & A2 Audio Clips
                            for (i, ac) in nle.audio_clips.iter().enumerate() {
                                let (y0, y1, muted_tr, col) = if ac.track == 1 {
                                    (ry_a2 + 3.0, rect.bottom() - 3.0, nle.track_a2_muted, Color32::from_rgb(155, 76, 200))
                                } else {
                                    (ry_a1 + 3.0, ry_a2 - 3.0, nle.track_a1_muted, Color32::from_rgb(48, 152, 205))
                                };
                                let x1 = time_to_x(ac.timeline_start);
                                let x2 = time_to_x(ac.timeline_end()).max(x1 + 12.0);
                                let r = Rect::from_min_max(Pos2::new(x1, y0), Pos2::new(x2, y1));
                                let sel = *selection == NleSelection::Audio(i);
                                draw_block(r, col, sel, &ac.name, muted_tr || ac.muted);
                                hit_boxes.push((r, NleSelection::Audio(i)));
                            }

                            // Pointer interaction (select, move, trim edges, or scrub playhead)
                            if resp.drag_started() || resp.clicked() {
                                self.snap_guide_t = None;
                                if let Some(pos) = resp.interact_pointer_pos() {
                                    let mut picked: Option<(Rect, NleSelection)> = None;
                                    for &(br, sel) in hit_boxes.iter().rev() {
                                        if br.contains(pos) {
                                            picked = Some((br, sel));
                                            break;
                                        }
                                    }

                                    if let Some((br, sel)) = picked {
                                        if *selection != sel {
                                            *selection = sel;
                                            act.selection_changed = true;
                                        }
                                        if resp.drag_started() {
                                            on_before_mutate(nle);
                                            self.drag_start_x = pos.x;
                                            match sel {
                                                NleSelection::Video(i) => {
                                                    let c = &nle.video_clips[i];
                                                    self.drag_orig_tl_start = c.timeline_start;
                                                    self.drag_orig_src_start = c.source_start;
                                                    self.drag_orig_src_end = c.source_end;
                                                }
                                                NleSelection::Audio(i) => {
                                                    let c = &nle.audio_clips[i];
                                                    self.drag_orig_tl_start = c.timeline_start;
                                                    self.drag_orig_src_start = c.source_start;
                                                    self.drag_orig_src_end = c.source_end;
                                                }
                                                NleSelection::Text(i) => {
                                                    let c = &nle.text_clips[i];
                                                    self.drag_orig_tl_start = c.timeline_start;
                                                    self.drag_orig_src_start = c.timeline_start;
                                                    self.drag_orig_src_end = c.timeline_end;
                                                }
                                                NleSelection::None => {}
                                            }
                                            self.drag_mode = if (pos.x - br.left()).abs() <= 9.0 {
                                                NleDragMode::TrimLeft(sel)
                                            } else if (pos.x - br.right()).abs() <= 9.0 {
                                                NleDragMode::TrimRight(sel)
                                            } else {
                                                NleDragMode::Move(sel)
                                            };
                                        }
                                    } else {
                                        self.drag_mode = NleDragMode::Playhead;
                                        *current_time = x_to_time(pos.x);
                                        act.seeked = true;
                                    }
                                }
                            } else if resp.dragged() {
                                if let Some(pos) = resp.interact_pointer_pos() {
                                    let dt = ((pos.x - self.drag_start_x) / px_per_sec.max(1.0)) as f64;
                                    // Collect snap targets (playhead + clip edges)
                                    let snap_t = |val: f64, skip: NleSelection, targets: &[f64]| -> (f64, Option<f64>) {
                                        if !self.snap_enabled {
                                            return (val, None);
                                        }
                                        let _ = skip;
                                        for &tg in targets {
                                            if (tg - val).abs() <= 0.16 {
                                                return (tg, Some(tg));
                                            }
                                        }
                                        (val, None)
                                    };
                                    let mut snap_targets = vec![0.0, *current_time];
                                    for (i, c) in nle.video_clips.iter().enumerate() {
                                        if !matches!(self.drag_mode, NleDragMode::Move(NleSelection::Video(k)) if k == i) {
                                            snap_targets.push(c.timeline_start);
                                            snap_targets.push(c.timeline_end());
                                        }
                                    }

                                    match self.drag_mode {
                                        NleDragMode::Playhead => {
                                            *current_time = x_to_time(pos.x);
                                            act.seeked = true;
                                            act.fast_scrub = true;
                                        }
                                        NleDragMode::Move(sel) => {
                                            let raw_st = (self.drag_orig_tl_start + dt).max(0.0);
                                            let (st, snapped) = snap_t(raw_st, sel, &snap_targets);
                                            self.snap_guide_t = snapped;
                                            match sel {
                                                NleSelection::Video(i) if i < nle.video_clips.len() => {
                                                    nle.video_clips[i].timeline_start = (st * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                NleSelection::Audio(i) if i < nle.audio_clips.len() => {
                                                    nle.audio_clips[i].timeline_start = (st * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                NleSelection::Text(i) if i < nle.text_clips.len() => {
                                                    let dur = (self.drag_orig_src_end - self.drag_orig_src_start).max(0.2);
                                                    nle.text_clips[i].timeline_start = (st * 100.0).round() / 100.0;
                                                    nle.text_clips[i].timeline_end = ((st + dur) * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                _ => {}
                                            }
                                        }
                                        NleDragMode::TrimLeft(sel) => {
                                            match sel {
                                                NleSelection::Video(i) if i < nle.video_clips.len() => {
                                                    let spd = nle.video_clips[i].speed.clamp(0.25, 4.0) as f64;
                                                    let max_dt = (self.drag_orig_src_end - self.drag_orig_src_start) / spd - 0.2;
                                                    let min_dt = (-self.drag_orig_src_start / spd).max(-self.drag_orig_tl_start);
                                                    let cl = dt.clamp(min_dt, max_dt.max(min_dt));
                                                    nle.video_clips[i].timeline_start = ((self.drag_orig_tl_start + cl) * 100.0).round() / 100.0;
                                                    nle.video_clips[i].source_start = ((self.drag_orig_src_start + cl * spd) * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                NleSelection::Audio(i) if i < nle.audio_clips.len() => {
                                                    let spd = nle.audio_clips[i].speed.clamp(0.25, 4.0) as f64;
                                                    let max_dt = (self.drag_orig_src_end - self.drag_orig_src_start) / spd - 0.2;
                                                    let min_dt = (-self.drag_orig_src_start / spd).max(-self.drag_orig_tl_start);
                                                    let cl = dt.clamp(min_dt, max_dt.max(min_dt));
                                                    nle.audio_clips[i].timeline_start = ((self.drag_orig_tl_start + cl) * 100.0).round() / 100.0;
                                                    nle.audio_clips[i].source_start = ((self.drag_orig_src_start + cl * spd) * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                NleSelection::Text(i) if i < nle.text_clips.len() => {
                                                    let next = (self.drag_orig_src_start + dt).clamp(0.0, self.drag_orig_src_end - 0.25);
                                                    nle.text_clips[i].timeline_start = (next * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                _ => {}
                                            }
                                        }
                                        NleDragMode::TrimRight(sel) => {
                                            match sel {
                                                NleSelection::Video(i) if i < nle.video_clips.len() => {
                                                    let asset_dur = nle.find_asset(&nle.video_clips[i].asset_id).map(|a| {
                                                        if a.kind == crate::nle_models::MediaKind::Image { 300.0 } else { a.duration }
                                                    }).unwrap_or(600.0);
                                                    let spd = nle.video_clips[i].speed.clamp(0.25, 4.0) as f64;
                                                    let next = (self.drag_orig_src_end + dt * spd).clamp(self.drag_orig_src_start + 0.2, asset_dur.max(self.drag_orig_src_start + 0.2));
                                                    nle.video_clips[i].source_end = (next * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                NleSelection::Audio(i) if i < nle.audio_clips.len() => {
                                                    let asset_dur = nle.find_asset(&nle.audio_clips[i].asset_id).map(|a| a.duration).unwrap_or(600.0);
                                                    let spd = nle.audio_clips[i].speed.clamp(0.25, 4.0) as f64;
                                                    let next = (self.drag_orig_src_end + dt * spd).clamp(self.drag_orig_src_start + 0.2, asset_dur.max(self.drag_orig_src_start + 0.2));
                                                    nle.audio_clips[i].source_end = (next * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                NleSelection::Text(i) if i < nle.text_clips.len() => {
                                                    let next = (self.drag_orig_src_end + dt).max(self.drag_orig_src_start + 0.25);
                                                    nle.text_clips[i].timeline_end = (next * 100.0).round() / 100.0;
                                                    act.mutated = true;
                                                }
                                                _ => {}
                                            }
                                        }
                                        NleDragMode::None => {}
                                    }
                                }
                            } else if resp.drag_stopped() {
                                if self.drag_mode == NleDragMode::Playhead {
                                    act.seeked = true;
                                    act.fast_scrub = false;
                                }
                                self.drag_mode = NleDragMode::None;
                                self.snap_guide_t = None;
                            }

                            // Snap guide line
                            if let Some(st) = self.snap_guide_t {
                                let sx = time_to_x(st);
                                p.line_segment(
                                    [Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())],
                                    Stroke::new(1.3_f32, STATUS_AMBER),
                                );
                            }

                            // Playhead
                            let px = time_to_x(*current_time);
                            p.line_segment([Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())], Stroke::new(1.8_f32, ACCENT));
                            p.add(egui::Shape::convex_polygon(
                                vec![
                                    Pos2::new(px - 5.5, rect.top()),
                                    Pos2::new(px + 5.5, rect.top()),
                                    Pos2::new(px + 5.5, rect.top() + 5.0),
                                    Pos2::new(px, rect.top() + 10.0),
                                    Pos2::new(px - 5.5, rect.top() + 5.0),
                                ],
                                ACCENT,
                                Stroke::NONE,
                            ));
                        });
                });
            });

        act
    }
}

use egui::{Align2, Color32, FontId, Pos2, Rect, Rounding, ScrollArea, Sense, Stroke, Vec2};

use crate::models::{CameraCue, ClipItem, ReactionShot, SfxMarker};
use crate::theme::{
    ACCENT, BG_ACTIVE_TILE, BG_CARD, BG_INPUT, BG_PANEL, BORDER_DIVIDER, BORDER_SUBTLE,
    RADIUS_CARD, RADIUS_CTRL, STATUS_AMBER, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragKind {
    None,
    Playhead,
    InHandle,
    OutHandle,
}

pub struct TimelineWidget {
    pub zoom: f32,
    pub snap_to_beat: bool,
    drag_kind: DragKind,
}

impl TimelineWidget {
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            snap_to_beat: true,
            drag_kind: DragKind::None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        duration: f64,
        current_time: &mut f64,
        clips: &mut [ClipItem],
        active_clip_idx: Option<usize>,
        peaks: &[f32],
        beats: &[f64],
        sfx_markers: &[SfxMarker],
        camera_cues: &[CameraCue],
    ) -> (bool, bool, bool) {
        let mut seeked = false;
        let mut is_fast_scrub = false;
        let mut bounds_changed = false;

        let ctrl_wheel = ui.input(|i| if i.modifiers.ctrl { i.raw_scroll_delta.y } else { 0.0 });
        if ctrl_wheel.abs() > 0.1 {
            let delta = if ctrl_wheel > 0.0 { 0.5 } else { -0.5 };
            self.zoom = (self.zoom + delta).clamp(1.0, 16.0);
        }

        let header_w = 64.0_f32;
        let ruler_h = 22.0_f32;
        let v1_h = 30.0_f32;
        let a1_h = 38.0_f32;
        let t1_h = 26.0_f32;
        let tl_h = ruler_h + v1_h + a1_h + t1_h; // 116.0

        egui::Frame::none()
            .fill(BG_PANEL)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(RADIUS_CARD))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;

                    // Fixed left track headers column (TC / V1 / A1 / T1)
                    let (hrect, _) =
                        ui.allocate_exact_size(Vec2::new(header_w, tl_h), Sense::hover());
                    let hp = ui.painter_at(hrect);
                    hp.rect_filled(hrect, Rounding::ZERO, BG_CARD);

                    let y_v1 = hrect.top() + ruler_h;
                    let y_a1 = y_v1 + v1_h;
                    let y_t1 = y_a1 + a1_h;

                    hp.text(
                        Pos2::new(hrect.left() + 10.0, hrect.top() + ruler_h * 0.5),
                        Align2::LEFT_CENTER,
                        "TC",
                        FontId::monospace(10.0),
                        TEXT_MUTED,
                    );

                    // V1 + minimalist eye glyph
                    hp.text(
                        Pos2::new(hrect.left() + 10.0, y_v1 + v1_h * 0.5),
                        Align2::LEFT_CENTER,
                        "V1",
                        FontId::proportional(11.5),
                        TEXT_PRIMARY,
                    );
                    let eye_c = Pos2::new(hrect.right() - 16.0, y_v1 + v1_h * 0.5);
                    hp.circle_stroke(eye_c, 4.2, Stroke::new(1.0_f32, TEXT_MUTED));
                    hp.circle_filled(eye_c, 1.6, TEXT_MUTED);

                    // A1 + minimalist speaker bar glyph
                    hp.text(
                        Pos2::new(hrect.left() + 10.0, y_a1 + a1_h * 0.5),
                        Align2::LEFT_CENTER,
                        "A1",
                        FontId::proportional(11.5),
                        TEXT_PRIMARY,
                    );
                    let spk_x = hrect.right() - 19.0;
                    let spk_y = y_a1 + a1_h * 0.5;
                    for (k, hh) in [(0, 2.5_f32), (1, 5.0_f32), (2, 3.5_f32)] {
                        let bx = spk_x + k as f32 * 3.5;
                        hp.line_segment(
                            [Pos2::new(bx, spk_y - hh), Pos2::new(bx, spk_y + hh)],
                            Stroke::new(1.3_f32, TEXT_MUTED),
                        );
                    }

                    // T1 + minimalist diamond FX/Text glyph
                    hp.text(
                        Pos2::new(hrect.left() + 10.0, y_t1 + t1_h * 0.5),
                        Align2::LEFT_CENTER,
                        "T1",
                        FontId::proportional(11.5),
                        TEXT_SECONDARY,
                    );
                    let fx_c = Pos2::new(hrect.right() - 16.0, y_t1 + t1_h * 0.5);
                    hp.rect_filled(Rect::from_center_size(fx_c, Vec2::new(5.5, 5.5)), 1.5, TEXT_MUTED);

                    // Horizontal dividers & right vertical divider
                    for y in [y_v1, y_a1, y_t1] {
                        hp.line_segment(
                            [Pos2::new(hrect.left(), y), Pos2::new(hrect.right(), y)],
                            Stroke::new(1.0_f32, BORDER_SUBTLE),
                        );
                    }
                    hp.line_segment(
                        [hrect.right_top(), hrect.right_bottom()],
                        Stroke::new(1.0_f32, BORDER_DIVIDER),
                    );

                    // Scrollable right tracks area
                    let avail_w = ui.available_width().max(240.0);
                    let total_w = (avail_w * self.zoom.clamp(1.0, 16.0)).max(avail_w);

                    ScrollArea::horizontal()
                        .id_salt("native_timeline_scroll")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(total_w, tl_h), Sense::click_and_drag());
                            let p = ui.painter_at(rect);

                            let ry_v1 = rect.top() + ruler_h;
                            let ry_a1 = ry_v1 + v1_h;
                            let ry_t1 = ry_a1 + a1_h;

                            // Lane backgrounds (4-level surface clarity)
                            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, ry_v1)), 0.0, BG_CARD);
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_v1), Pos2::new(rect.max.x, ry_a1)), 0.0, BG_PANEL);
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_a1), Pos2::new(rect.max.x, ry_t1)), 0.0, Color32::from_rgb(18, 18, 22));
                            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, ry_t1), rect.max), 0.0, BG_PANEL);

                            for y in [ry_v1, ry_a1, ry_t1] {
                                p.line_segment(
                                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                                );
                            }

                            let clip_view = ui.clip_rect();
                            let min_x = clip_view.left() - 80.0;
                            let max_x = clip_view.right() + 80.0;

                            let time_to_x = |t: f64| -> f32 {
                                if duration <= 0.0 {
                                    rect.left()
                                } else {
                                    rect.left() + ((t / duration) as f32) * rect.width()
                                }
                            };
                            let x_to_time = |x: f32| -> f64 {
                                if duration <= 0.0 {
                                    0.0
                                } else {
                                    (((x - rect.left()) / rect.width().max(1.0)) as f64 * duration)
                                        .clamp(0.0, duration)
                                }
                            };

                            // Always render top time ruler (real duration OR 00:00..00:30 empty guide)
                            let ruler_dur = if duration > 0.0 { duration } else { 30.0 };
                            let px_per_sec = rect.width() / ruler_dur as f32;
                            let intervals = [1_u32, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];
                            let step_s = intervals
                                .iter()
                                .copied()
                                .find(|&s| (s as f32) * px_per_sec >= 72.0)
                                .unwrap_or(3600);
                            let mut t = 0_u32;
                            while (t as f64) <= ruler_dur {
                                let x = rect.left() + ((t as f64 / ruler_dur) as f32) * rect.width();
                                if x >= min_x && x <= max_x {
                                    p.line_segment(
                                        [Pos2::new(x, rect.top() + 14.0), Pos2::new(x, ry_v1)],
                                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
                                    );
                                    if x < rect.right() - 36.0 {
                                        let label = if t >= 3600 {
                                            format!("{:02}:{:02}:{:02}", t / 3600, (t % 3600) / 60, t % 60)
                                        } else {
                                            format!("{:02}:{:02}", t / 60, t % 60)
                                        };
                                        p.text(
                                            Pos2::new(x + 4.0, rect.top() + 3.0),
                                            Align2::LEFT_TOP,
                                            label,
                                            FontId::monospace(10.0),
                                            TEXT_MUTED,
                                        );
                                    }
                                }
                                t += step_s;
                            }

                            if duration > 0.0 {
                                // Beat-sync vertical guide lines
                                let active_start = active_clip_idx.and_then(|i| clips.get(i)).map(|c| c.start).unwrap_or(0.0);
                                for &b in beats {
                                    let bt = active_start + b;
                                    if bt <= duration {
                                        let bx = time_to_x(bt);
                                        if bx >= min_x && bx <= max_x {
                                            p.line_segment(
                                                [Pos2::new(bx, ry_v1), Pos2::new(bx, ry_t1)],
                                                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(10, 132, 255, 42)),
                                            );
                                        }
                                    }
                                }

                                // Other clips on V1
                                for (i, c) in clips.iter().enumerate() {
                                    if Some(i) == active_clip_idx {
                                        continue;
                                    }
                                    let x1 = time_to_x(c.start);
                                    let x2 = time_to_x(c.end).max(x1 + 4.0);
                                    let r = Rect::from_min_max(Pos2::new(x1, ry_v1 + 4.0), Pos2::new(x2, ry_a1 - 4.0));
                                    p.rect_filled(r, Rounding::same(4.0), BG_INPUT);
                                    p.rect_stroke(r, Rounding::same(4.0), Stroke::new(1.0_f32, BORDER_SUBTLE));
                                }

                                // Active clip on V1 with accent In/Out handles
                                if let Some(aidx) = active_clip_idx {
                                    if let Some(ac) = clips.get(aidx) {
                                        let ax1 = time_to_x(ac.start);
                                        let ax2 = time_to_x(ac.end).max(ax1 + 8.0);
                                        let clip_rect = Rect::from_min_max(
                                            Pos2::new(ax1, ry_v1 + 3.0),
                                            Pos2::new(ax2, ry_a1 - 3.0),
                                        );
                                        p.rect_filled(
                                            clip_rect,
                                            Rounding::same(4.0),
                                            Color32::from_rgba_unmultiplied(10, 132, 255, 44),
                                        );
                                        p.rect_stroke(
                                            clip_rect,
                                            Rounding::same(4.0),
                                            Stroke::new(1.5_f32, ACCENT),
                                        );
                                        p.rect_filled(
                                            Rect::from_min_max(
                                                Pos2::new(ax1 - 2.5, ry_v1 + 2.0),
                                                Pos2::new(ax1 + 2.5, ry_a1 - 2.0),
                                            ),
                                            Rounding::same(2.0),
                                            ACCENT,
                                        );
                                        p.rect_filled(
                                            Rect::from_min_max(
                                                Pos2::new(ax2 - 2.5, ry_v1 + 2.0),
                                                Pos2::new(ax2 + 2.5, ry_a1 - 2.0),
                                            ),
                                            Rounding::same(2.0),
                                            ACCENT,
                                        );

                                        // Smart Reaction Camera 2.0 strip along top edge of active clip
                                        if !camera_cues.is_empty() {
                                            for cue in camera_cues {
                                                let qx1 = time_to_x((ac.start + cue.start).min(ac.end));
                                                let qx2 = time_to_x((ac.start + cue.end).min(ac.end));
                                                if qx2 > qx1 + 2.0 {
                                                    let c_col = match cue.shot {
                                                        ReactionShot::WebcamFocus => STATUS_AMBER,
                                                        ReactionShot::GameplayFocus => ACCENT,
                                                        ReactionShot::Split => Color32::from_rgb(130, 130, 145),
                                                    };
                                                    p.rect_filled(
                                                        Rect::from_min_max(
                                                            Pos2::new(qx1 + 1.0, ry_v1 + 4.0),
                                                            Pos2::new(qx2 - 1.0, ry_v1 + 8.0),
                                                        ),
                                                        Rounding::same(1.5),
                                                        c_col,
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }

                                // Audio Waveform on A1
                                if !peaks.is_empty() {
                                    let n = peaks.len();
                                    let bar_w = (rect.width() / n as f32).max(1.0);
                                    let mid_y = ry_a1 + a1_h * 0.5;
                                    let active_bounds = active_clip_idx.and_then(|i| clips.get(i)).map(|c| (c.start, c.end));
                                    for (i, &pk) in peaks.iter().enumerate() {
                                        let x = rect.left() + (i as f32 / n as f32) * rect.width();
                                        if x < min_x || x > max_x {
                                            continue;
                                        }
                                        let bh = (pk * 14.0).max(1.5);
                                        let bt = (i as f64 / n as f64) * duration;
                                        let in_act = active_bounds.map(|(s, e)| bt >= s && bt <= e).unwrap_or(false);
                                        let col = if in_act {
                                            Color32::from_rgb(180, 214, 255)
                                        } else {
                                            Color32::from_rgba_unmultiplied(142, 142, 147, 105)
                                        };
                                        p.rect_filled(
                                            Rect::from_min_max(
                                                Pos2::new(x, mid_y - bh),
                                                Pos2::new(x + (bar_w - 0.3).max(1.0), mid_y + bh),
                                            ),
                                            0.5,
                                            col,
                                        );
                                    }
                                }

                                // SFX Markers on T1
                                for m in sfx_markers {
                                    let mx = time_to_x(m.time);
                                    if mx >= min_x && mx <= max_x {
                                        let r = Rect::from_center_size(
                                            Pos2::new(mx, ry_t1 + t1_h * 0.5),
                                            Vec2::new(46.0, 16.0),
                                        );
                                        p.rect_filled(r, Rounding::same(RADIUS_CTRL), BG_ACTIVE_TILE);
                                        p.rect_stroke(r, Rounding::same(RADIUS_CTRL), Stroke::new(1.0_f32, BORDER_SUBTLE));
                                        p.text(
                                            r.center(),
                                            Align2::CENTER_CENTER,
                                            m.name.to_uppercase(),
                                            FontId::proportional(8.5),
                                            TEXT_PRIMARY,
                                        );
                                    }
                                }

                                // Playhead (single accent color #0A84FF)
                                let px = time_to_x(*current_time);
                                p.line_segment(
                                    [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
                                    Stroke::new(1.8_f32, ACCENT),
                                );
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

                                // Pointer interaction (In/Out handles + Playhead scrubbing)
                                if resp.drag_started() || resp.clicked() {
                                    if let Some(pos) = resp.interact_pointer_pos() {
                                        self.drag_kind = DragKind::Playhead;
                                        if pos.y >= ry_v1 && pos.y <= ry_a1 {
                                            if let Some(aidx) = active_clip_idx {
                                                if let Some(ac) = clips.get(aidx) {
                                                    let ax1 = time_to_x(ac.start);
                                                    let ax2 = time_to_x(ac.end);
                                                    if (pos.x - ax1).abs() <= 10.0 {
                                                        self.drag_kind = DragKind::InHandle;
                                                    } else if (pos.x - ax2).abs() <= 10.0 {
                                                        self.drag_kind = DragKind::OutHandle;
                                                    }
                                                }
                                            }
                                        }
                                        if self.drag_kind == DragKind::Playhead {
                                            *current_time = x_to_time(pos.x);
                                            seeked = true;
                                        }
                                    }
                                } else if resp.dragged() {
                                    if let Some(pos) = resp.interact_pointer_pos() {
                                        let mut t_new = x_to_time(pos.x);
                                        if self.snap_to_beat && !beats.is_empty() && self.drag_kind != DragKind::Playhead {
                                            for &b in beats {
                                                let c1 = active_start + b;
                                                if (c1 - t_new).abs() < 0.18 {
                                                    t_new = c1;
                                                    break;
                                                }
                                                if (b - t_new).abs() < 0.18 {
                                                    t_new = b;
                                                    break;
                                                }
                                            }
                                        }
                                        match self.drag_kind {
                                            DragKind::Playhead => {
                                                *current_time = t_new;
                                                seeked = true;
                                                is_fast_scrub = true;
                                            }
                                            DragKind::InHandle => {
                                                if let Some(aidx) = active_clip_idx {
                                                    if let Some(ac) = clips.get_mut(aidx) {
                                                        ac.start = t_new.clamp(0.0, ac.end - 0.5);
                                                        bounds_changed = true;
                                                    }
                                                }
                                            }
                                            DragKind::OutHandle => {
                                                if let Some(aidx) = active_clip_idx {
                                                    if let Some(ac) = clips.get_mut(aidx) {
                                                        ac.end = t_new.clamp(ac.start + 0.5, duration);
                                                        bounds_changed = true;
                                                    }
                                                }
                                            }
                                            DragKind::None => {}
                                        }
                                    }
                                } else if resp.drag_stopped() {
                                    if self.drag_kind == DragKind::Playhead {
                                        seeked = true;
                                        is_fast_scrub = false;
                                    }
                                    self.drag_kind = DragKind::None;
                                }
                            } else {
                                // Empty-state subtle guide playhead at 00:00
                                let px = rect.left() + 1.0;
                                p.line_segment(
                                    [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
                                    Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(10, 132, 255, 110)),
                                );
                            }
                        });
                });
            });

        (seeked, is_fast_scrub, bounds_changed)
    }
}

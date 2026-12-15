use egui::{Color32, Pos2, Rect, ScrollArea, Sense, Stroke, Vec2};

use crate::models::{ClipItem, SfxMarker};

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
    ) -> (bool, bool, bool) {
        let mut seeked = false;
        let mut is_fast_scrub = false;
        let mut bounds_changed = false;

        let avail_w = ui.available_width().max(300.0);
        let total_w = (avail_w * self.zoom.clamp(1.0, 16.0)).max(avail_w);
        let tl_h = 116.0_f32;

        // Ctrl+Wheel Zoom inside timeline
        let ctrl_wheel = ui.input(|i| if i.modifiers.ctrl { i.raw_scroll_delta.y } else { 0.0 });
        if ctrl_wheel.abs() > 0.1 {
            let delta = if ctrl_wheel > 0.0 { 0.5 } else { -0.5 };
            self.zoom = (self.zoom + delta).clamp(1.0, 16.0);
        }

        ScrollArea::horizontal()
            .id_salt("native_timeline_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, tl_h), Sense::click_and_drag());
                let p = ui.painter_at(rect);

                // Lanes
                p.rect_filled(rect, 8.0, Color32::from_rgb(9, 9, 11));
                p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + 20.0)), 0.0, Color32::from_rgb(18, 18, 21));
                p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + 26.0), Pos2::new(rect.max.x, rect.min.y + 50.0)), 0.0, Color32::from_rgb(16, 16, 19));
                p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + 52.0), Pos2::new(rect.max.x, rect.min.y + 88.0)), 0.0, Color32::from_rgb(14, 14, 17));
                p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + 90.0), Pos2::new(rect.max.x, rect.max.y)), 0.0, Color32::from_rgb(18, 18, 21));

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
                        (((x - rect.left()) / rect.width().max(1.0)) as f64 * duration).clamp(0.0, duration)
                    }
                };

                if duration > 0.0 {
                    let clip_view = ui.clip_rect();
                    let min_x = clip_view.left() - 80.0;
                    let max_x = clip_view.right() + 80.0;

                    // Adaptive Ruler ticks for multi-hour videos + viewport culling
                    let px_per_sec = rect.width() / duration as f32;
                    let intervals = [1_u32, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];
                    let step_s = intervals
                        .iter()
                        .copied()
                        .find(|&s| (s as f32) * px_per_sec >= 70.0)
                        .unwrap_or(3600);
                    let mut t = 0_u32;
                    while (t as f64) <= duration {
                        let x = time_to_x(t as f64);
                        if x >= min_x && x <= max_x {
                            p.line_segment(
                                [Pos2::new(x, rect.min.y + 12.0), Pos2::new(x, rect.min.y + 20.0)],
                                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
                            );
                            if x < rect.max.x - 28.0 {
                                let label = if t >= 3600 {
                                    format!("{}:{:02}:{:02}", t / 3600, (t % 3600) / 60, t % 60)
                                } else {
                                    format!("{}:{:02}", t / 60, t % 60)
                                };
                                p.text(
                                    Pos2::new(x + 3.0, rect.min.y + 3.0),
                                    egui::Align2::LEFT_TOP,
                                    label,
                                    egui::FontId::monospace(10.0),
                                    Color32::from_rgb(142, 142, 147),
                                );
                            }
                        }
                        t += step_s;
                    }

                    // Beats (culled to visible viewport)
                    let active_start = active_clip_idx.and_then(|i| clips.get(i)).map(|c| c.start).unwrap_or(0.0);
                    for &b in beats {
                        let bt = active_start + b;
                        if bt <= duration {
                            let bx = time_to_x(bt);
                            if bx >= min_x && bx <= max_x {
                                p.line_segment(
                                    [Pos2::new(bx, rect.min.y + 18.0), Pos2::new(bx, rect.min.y + 88.0)],
                                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 48)),
                                );
                            }
                        }
                    }

                    // Other clips
                    for (i, c) in clips.iter().enumerate() {
                        if Some(i) == active_clip_idx {
                            continue;
                        }
                        let x1 = time_to_x(c.start);
                        let x2 = time_to_x(c.end).max(x1 + 3.0);
                        p.rect_filled(Rect::from_min_max(Pos2::new(x1, rect.min.y + 28.0), Pos2::new(x2, rect.min.y + 48.0)), 3.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18));
                    }

                    // Active clip + In/Out Handles
                    if let Some(aidx) = active_clip_idx {
                        if let Some(ac) = clips.get(aidx) {
                            let ax1 = time_to_x(ac.start);
                            let ax2 = time_to_x(ac.end).max(ax1 + 6.0);
                            let clip_rect = Rect::from_min_max(Pos2::new(ax1, rect.min.y + 27.0), Pos2::new(ax2, rect.min.y + 49.0));
                            p.rect_filled(clip_rect, 3.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40));
                            p.rect_stroke(clip_rect, 3.0, Stroke::new(1.4_f32, Color32::from_rgb(245, 245, 247)));
                            p.rect_filled(Rect::from_min_max(Pos2::new(ax1 - 3.0, rect.min.y + 25.0), Pos2::new(ax1 + 3.0, rect.min.y + 51.0)), 2.0, Color32::from_rgb(245, 245, 247));
                            p.rect_filled(Rect::from_min_max(Pos2::new(ax2 - 3.0, rect.min.y + 25.0), Pos2::new(ax2 + 3.0, rect.min.y + 51.0)), 2.0, Color32::from_rgb(245, 245, 247));
                        }
                    }

                    // Audio Waveform (culled to visible viewport)
                    if !peaks.is_empty() {
                        let n = peaks.len();
                        let bar_w = (rect.width() / n as f32).max(1.0);
                        let mid_y = rect.min.y + 70.0;
                        let active_bounds = active_clip_idx.and_then(|i| clips.get(i)).map(|c| (c.start, c.end));
                        for (i, &pk) in peaks.iter().enumerate() {
                            let x = rect.left() + (i as f32 / n as f32) * rect.width();
                            if x < min_x || x > max_x {
                                continue;
                            }
                            let bh = (pk * 15.0).max(1.5);
                            let bt = (i as f64 / n as f64) * duration;
                            let in_act = active_bounds.map(|(s, e)| bt >= s && bt <= e).unwrap_or(false);
                            let col = if in_act {
                                Color32::from_rgb(230, 230, 235)
                            } else {
                                Color32::from_rgba_unmultiplied(142, 142, 147, 100)
                            };
                            p.rect_filled(
                                Rect::from_min_max(Pos2::new(x, mid_y - bh), Pos2::new(x + (bar_w - 0.3).max(1.0), mid_y + bh)),
                                0.5,
                                col,
                            );
                        }
                    }

                    // SFX Markers
                    for m in sfx_markers {
                        let mx = time_to_x(m.time);
                        if mx >= min_x && mx <= max_x {
                            let r = Rect::from_center_size(Pos2::new(mx, rect.min.y + 102.0), Vec2::new(42.0, 16.0));
                            p.rect_filled(r, 4.0, Color32::from_rgb(56, 56, 60));
                            p.text(r.center(), egui::Align2::CENTER_CENTER, m.name.to_uppercase(), egui::FontId::proportional(8.5), Color32::from_rgb(245, 245, 247));
                        }
                    }

                    // Playhead
                    let px = time_to_x(*current_time);
                    p.line_segment([Pos2::new(px, rect.min.y), Pos2::new(px, rect.max.y)], Stroke::new(2.0_f32, Color32::WHITE));
                    p.add(egui::Shape::convex_polygon(
                        vec![Pos2::new(px - 6.0, rect.min.y), Pos2::new(px + 6.0, rect.min.y), Pos2::new(px, rect.min.y + 9.0)],
                        Color32::from_rgb(255, 69, 58),
                        Stroke::NONE,
                    ));

                    // Pointer interaction (In/Out handles + Playhead scrubbing)
                    if resp.drag_started() || resp.clicked() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            self.drag_kind = DragKind::Playhead;
                            if pos.y >= rect.min.y + 24.0 && pos.y <= rect.min.y + 54.0 {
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
                }

                // Border
                p.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 24)));
            });

        (seeked, is_fast_scrub, bounds_changed)
    }
}

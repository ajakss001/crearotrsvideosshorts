use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, ColorImage, Context, FontId, Pos2, Rect, Rounding, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};

use crate::ffmpeg::{background_cmd, find_ffmpeg};
use crate::models::{AspectRatio, BannerStyle, CapcutFilter, FeedPreviewMode};
use crate::nle_models::{MediaAsset, MediaKind, NleSelection, NleSequence, NleVideoClip};
use crate::theme::{
    draw_dashed_rect, ACCENT, BG_GHOST_HOVER, BG_INPUT, BG_MONITOR_EMPTY, BG_STAGE, BORDER_DASH,
    BORDER_DIVIDER, BORDER_SUBTLE, RADIUS_CTRL, RADIUS_MONITOR, STATUS_AMBER, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};

struct LayerDecodeReq {
    slot: u8, // 0 = V1, 1 = V2
    path: String,
    src_t: f64,
    w: usize,
    h: usize,
    fast: bool,
    gen: u64,
    ctx: Context,
}

struct DecodeState {
    pending: [Option<LayerDecodeReq>; 2],
    shutdown: bool,
}

pub struct NlePreviewEngine {
    pub current_time: f64,
    pub is_playing: bool,
    last_tick: Instant,
    last_play_fetch: Instant,
    latest_frames: Arc<Mutex<[Option<(String, Vec<u8>, usize, usize)>; 2]>>,
    layer_textures: [Option<(String, TextureHandle, usize, usize)>; 2],
    image_textures: HashMap<String, (TextureHandle, usize, usize)>,
    asset_thumbs: HashMap<String, TextureHandle>,
    sync: Arc<(Mutex<DecodeState>, Condvar)>,
    gens: [Arc<AtomicU64>; 2],
    active_child: Arc<Mutex<Option<Child>>>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Default for NlePreviewEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl NlePreviewEngine {
    pub fn new() -> Self {
        let latest_frames = Arc::new(Mutex::new([None, None]));
        let sync = Arc::new((
            Mutex::new(DecodeState {
                pending: [None, None],
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let gens = [Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0))];
        let active_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let sync_w = Arc::clone(&sync);
        let frames_w = Arc::clone(&latest_frames);
        let gens_w = [Arc::clone(&gens[0]), Arc::clone(&gens[1])];
        let child_w = Arc::clone(&active_child);

        let worker = std::thread::spawn(move || loop {
            let req = {
                let (lock, cvar) = &*sync_w;
                let Ok(mut st) = lock.lock() else {
                    break;
                };
                while st.pending[0].is_none() && st.pending[1].is_none() && !st.shutdown {
                    let Ok(next) = cvar.wait(st) else {
                        return;
                    };
                    st = next;
                }
                if st.shutdown {
                    break;
                }
                if let Some(r) = st.pending[0].take() {
                    r
                } else if let Some(r) = st.pending[1].take() {
                    r
                } else {
                    continue;
                }
            };

            let Ok(ffmpeg) = find_ffmpeg() else {
                continue;
            };
            let mut cmd = Command::new(ffmpeg);
            background_cmd(&mut cmd);
            let mut args = vec![
                "-nostdin".to_string(),
                "-loglevel".to_string(),
                "error".to_string(),
                "-threads".to_string(),
                "1".to_string(),
            ];
            if req.fast {
                args.push("-noaccurate_seek".to_string());
            }
            args.extend([
                "-ss".to_string(),
                format!("{:.3}", req.src_t.max(0.0)),
                "-i".to_string(),
                req.path.clone(),
                "-an".to_string(),
                "-sn".to_string(),
                "-dn".to_string(),
                "-frames:v".to_string(),
                "1".to_string(),
                "-vf".to_string(),
                format!(
                    "scale={}:{}:flags={}",
                    req.w,
                    req.h,
                    if req.fast { "bilinear" } else { "lanczos" }
                ),
                "-f".to_string(),
                "rawvideo".to_string(),
                "-pix_fmt".to_string(),
                "rgb24".to_string(),
                "pipe:1".to_string(),
            ]);
            cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::null());

            let Ok(mut child) = cmd.spawn() else {
                continue;
            };
            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                continue;
            };
            if let Ok(mut g) = child_w.lock() {
                *g = Some(child);
            }
            let need = req.w * req.h * 3;
            let mut buf = vec![0_u8; need];
            let ok = stdout.read_exact(&mut buf).is_ok();
            drop(stdout);
            let exit_ok = if let Ok(mut g) = child_w.lock() {
                if let Some(mut ch) = g.take() {
                    ch.wait().map(|s| s.success()).unwrap_or(false)
                } else {
                    false
                }
            } else {
                false
            };

            if ok && exit_ok {
                let latest = gens_w[req.slot as usize].load(Ordering::SeqCst) == req.gen;
                if let Ok(mut fg) = frames_w.lock() {
                    if latest || fg[req.slot as usize].is_none() {
                        fg[req.slot as usize] = Some((req.path, buf, req.w, req.h));
                    }
                }
                req.ctx.request_repaint();
            }
        });

        Self {
            current_time: 0.0,
            is_playing: false,
            last_tick: Instant::now(),
            last_play_fetch: Instant::now() - Duration::from_secs(1),
            latest_frames,
            layer_textures: [None, None],
            image_textures: HashMap::new(),
            asset_thumbs: HashMap::new(),
            sync,
            gens,
            active_child,
            stop_flag,
            worker: Some(worker),
        }
    }

    pub fn stop(&mut self) {
        self.is_playing = false;
        self.stop_flag.store(true, Ordering::SeqCst);
    }

    pub fn toggle_play(&mut self, nle: &NleSequence, loop_seq: bool, ctx: &Context) {
        if self.is_playing {
            self.stop();
            return;
        }
        let dur = nle.total_duration();
        if dur <= 0.05 {
            return;
        }
        if self.current_time >= dur - 0.05 && loop_seq {
            self.current_time = 0.0;
        }
        self.is_playing = true;
        self.stop_flag.store(false, Ordering::SeqCst);
        self.last_tick = Instant::now();
        self.last_play_fetch = Instant::now() - Duration::from_secs(1);
        self.request_at(nle, self.current_time, true, ctx);
    }

    pub fn tick(&mut self, nle: &NleSequence, loop_seq: bool, ctx: &Context) {
        if let Ok(mut fg) = self.latest_frames.lock() {
            for slot in 0..2 {
                if let Some((path, rgb, w, h)) = fg[slot].take() {
                    let img = ColorImage::from_rgb([w, h], &rgb);
                    let tex = ctx.load_texture(format!("nle_layer_{slot}"), img, TextureOptions::LINEAR);
                    self.layer_textures[slot] = Some((path, tex, w, h));
                }
            }
        }

        if self.is_playing {
            let now = Instant::now();
            let dt = now.duration_since(self.last_tick).as_secs_f64().min(0.15);
            self.last_tick = now;
            self.current_time += dt;
            let dur = nle.total_duration().max(0.1);
            if self.current_time >= dur {
                if loop_seq {
                    self.current_time = 0.0;
                } else {
                    self.current_time = dur;
                    self.is_playing = false;
                }
            }
            if self.last_play_fetch.elapsed() >= Duration::from_millis(65) {
                self.last_play_fetch = Instant::now();
                self.request_at(nle, self.current_time, true, ctx);
            }
            ctx.request_repaint();
        }
    }

    pub fn request_at(&mut self, nle: &NleSequence, t: f64, fast: bool, ctx: &Context) {
        self.current_time = t.max(0.0);
        for slot in [0_u8, 1_u8] {
            let vis = if slot == 0 { nle.track_v1_visible } else { nle.track_v2_visible };
            if !vis {
                continue;
            }
            let active = nle
                .video_clips
                .iter()
                .rev()
                .find(|c| c.track == slot && self.current_time >= c.timeline_start && self.current_time <= c.timeline_end());
            let Some(vc) = active else {
                continue;
            };
            let Some(asset) = nle.find_asset(&vc.asset_id) else {
                continue;
            };
            if asset.kind != MediaKind::Video || !Path::new(&asset.path).is_file() {
                continue;
            }
            let src_t = (vc.source_start + (self.current_time - vc.timeline_start) * vc.speed.clamp(0.25, 4.0) as f64)
                .clamp(0.0, (asset.duration - 0.05).max(0.0));
            let long_edge = if fast { 720_usize } else { 1080_usize };
            let sw = asset.width.max(2) as usize;
            let sh = asset.height.max(2) as usize;
            let (w, h) = if sw.max(sh) <= long_edge {
                (sw / 2 * 2, sh / 2 * 2)
            } else {
                let s = long_edge as f64 / sw.max(sh) as f64;
                (((sw as f64 * s).round() as usize / 2 * 2).max(2), ((sh as f64 * s).round() as usize / 2 * 2).max(2))
            };
            let gen = self.gens[slot as usize].fetch_add(1, Ordering::SeqCst) + 1;
            let (lock, cvar) = &*self.sync;
            if let Ok(mut st) = lock.lock() {
                st.pending[slot as usize] = Some(LayerDecodeReq {
                    slot,
                    path: asset.path.clone(),
                    src_t,
                    w,
                    h,
                    fast,
                    gen,
                    ctx: ctx.clone(),
                });
                cvar.notify_one();
            }
        }
    }

    pub fn get_or_load_image_tex(&mut self, path: &str, ctx: &Context) -> Option<(egui::TextureId, usize, usize)> {
        if let Some((tex, w, h)) = self.image_textures.get(path) {
            return Some((tex.id(), *w, *h));
        }
        let bytes = std::fs::read(path).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
        let (w, h) = img.dimensions();
        let cimg = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.into_raw());
        let tex = ctx.load_texture(format!("nle_img_{path}"), cimg, TextureOptions::LINEAR);
        let id = tex.id();
        self.image_textures.insert(path.to_string(), (tex, w as usize, h as usize));
        Some((id, w as usize, h as usize))
    }

    #[allow(dead_code)]
    pub fn get_asset_thumb(&mut self, asset: &MediaAsset, ctx: &Context) -> Option<egui::TextureId> {
        if let Some(tex) = self.asset_thumbs.get(&asset.id) {
            return Some(tex.id());
        }
        if asset.kind == MediaKind::Image {
            let bytes = std::fs::read(&asset.path).ok()?;
            let img = image::load_from_memory(&bytes).ok()?.thumbnail(96, 54).into_rgba8();
            let (w, h) = img.dimensions();
            let cimg = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.into_raw());
            let tex = ctx.load_texture(format!("nle_thumb_{}", asset.id), cimg, TextureOptions::LINEAR);
            let id = tex.id();
            self.asset_thumbs.insert(asset.id.clone(), tex);
            return Some(id);
        }
        None
    }

    fn compute_layer_tint(vc: &NleVideoClip, t: f64, bypass: bool) -> Color32 {
        let local_t = (t - vc.timeline_start).max(0.0);
        let dur = vc.timeline_duration();
        let mut alpha = vc.transform.opacity.clamp(0.0, 1.0);
        if vc.fade_in > 0.01 && local_t < vc.fade_in as f64 {
            alpha *= (local_t / vc.fade_in as f64).clamp(0.0, 1.0) as f32;
        }
        if vc.fade_out > 0.01 && dur - local_t < vc.fade_out as f64 {
            alpha *= ((dur - local_t) / vc.fade_out as f64).clamp(0.0, 1.0) as f32;
        }
        let a = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        if bypass {
            return Color32::from_rgba_unmultiplied(255, 255, 255, a);
        }
        let lum = (1.0 + vc.color.exposure * 0.65).clamp(0.55, 1.4);
        let (r_b, g_b, b_b) = if vc.color.capcut_filter == CapcutFilter::BwNoir {
            (0.95, 0.95, 0.95)
        } else {
            (
                (1.0 + vc.color.temperature * 0.35).clamp(0.75, 1.25),
                1.0,
                (1.0 - vc.color.temperature * 0.35).clamp(0.75, 1.25),
            )
        };
        Color32::from_rgba_unmultiplied(
            (255.0 * lum * r_b).clamp(60.0, 255.0) as u8,
            (255.0 * lum * g_b).clamp(60.0, 255.0) as u8,
            (255.0 * lum * b_b).clamp(60.0, 255.0) as u8,
            a,
        )
    }

    pub fn draw_nle_monitor(
        &mut self,
        ui: &mut egui::Ui,
        nle: &mut NleSequence,
        selection: &mut NleSelection,
        aspect: &AspectRatio,
        bypass: bool,
        show_safe_zone: bool,
        feed_mode: FeedPreviewMode,
        compression_sim: bool,
        anti_compression: bool,
        on_before_mutate: &mut dyn FnMut(&NleSequence),
    ) -> bool {
        let mut import_clicked = false;
        let avail = ui.available_size();
        let target_ar = match aspect {
            AspectRatio::Vertical9x16 => 9.0 / 16.0,
            AspectRatio::Square1x1 => 1.0,
            AspectRatio::Horizontal16x9 | AspectRatio::Cinema239 => 16.0 / 9.0,
        };

        let mut frame_h = (avail.y - 8.0).clamp(220.0, 560.0);
        let mut frame_w = frame_h * target_ar;
        if frame_w > avail.x - 16.0 {
            frame_w = (avail.x - 16.0).max(200.0);
            frame_h = frame_w / target_ar;
        }

        let (rect, resp) = ui.allocate_exact_size(Vec2::new(frame_w, frame_h), Sense::drag());
        let p = ui.painter_at(rect);
        let ctx = ui.ctx().clone();

        if nle.video_clips.is_empty() && nle.text_clips.is_empty() {
            p.rect_filled(rect, Rounding::same(RADIUS_MONITOR), BG_MONITOR_EMPTY);
            draw_dashed_rect(&p, rect.shrink(6.0), 7.0, 5.0, Stroke::new(1.2_f32, BORDER_DASH));
            let c = rect.center();
            p.text(Pos2::new(c.x, c.y - 24.0), Align2::CENTER_CENTER, "Пустой проект монтажа", FontId::proportional(15.0), TEXT_PRIMARY);
            p.text(Pos2::new(c.x, c.y + 0.0), Align2::CENTER_CENTER, "Закиньте видео, фото (PNG/JPG) или музыку", FontId::proportional(11.5), TEXT_MUTED);
            let br = Rect::from_center_size(Pos2::new(c.x, c.y + 42.0), Vec2::new(172.0, 32.0));
            let bresp = ui.interact(br, ui.make_persistent_id("nle_empty_import"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(br, Rounding::same(RADIUS_CTRL), if bresp.hovered() { BG_GHOST_HOVER } else { BG_INPUT });
            p.rect_stroke(br, Rounding::same(RADIUS_CTRL), Stroke::new(1.0_f32, if bresp.hovered() { ACCENT } else { BORDER_DIVIDER }));
            p.text(br.center(), Align2::CENTER_CENTER, "+ Добавить исходники", FontId::proportional(12.5), TEXT_PRIMARY);
            if bresp.clicked() {
                import_clicked = true;
            }
            return import_clicked;
        }

        // Solid black canvas backdrop
        p.rect_filled(rect, Rounding::same(RADIUS_MONITOR), BG_STAGE);

        let t_now = self.current_time;
        let mut selected_rect: Option<Rect> = None;

        // Render V1 then V2
        for slot in [0_u8, 1_u8] {
            let vis = if slot == 0 { nle.track_v1_visible } else { nle.track_v2_visible };
            if !vis {
                continue;
            }
            let Some((idx, vc)) = nle
                .video_clips
                .iter()
                .enumerate()
                .rev()
                .find(|(_, c)| c.track == slot && t_now >= c.timeline_start && t_now <= c.timeline_end())
                .map(|(i, c)| (i, c.clone()))
            else {
                continue;
            };
            let Some(asset) = nle.find_asset(&vc.asset_id).cloned() else {
                continue;
            };

            let tex_info = if asset.kind == MediaKind::Image {
                self.get_or_load_image_tex(&asset.path, &ctx)
            } else {
                self.layer_textures[slot as usize]
                    .as_ref()
                    .filter(|(p_str, _, _, _)| *p_str == asset.path)
                    .map(|(_, tex, w, h)| (tex.id(), *w, *h))
            };
            let Some((tex_id, tw, th)) = tex_info else {
                continue;
            };

            let src_ar = (tw.max(1) as f32) / (th.max(1) as f32);
            let dst_ar = frame_w / frame_h.max(1.0);
            let (fit_w, fit_h) = if slot == 0 && asset.kind == MediaKind::Video {
                if src_ar > dst_ar {
                    (frame_h * src_ar, frame_h)
                } else {
                    (frame_w, frame_w / src_ar)
                }
            } else if src_ar > dst_ar {
                (frame_w, frame_w / src_ar)
            } else {
                (frame_h * src_ar, frame_h)
            };

            let sc = vc.transform.scale.clamp(0.05, 4.0);
            let draw_size = Vec2::new(fit_w * sc, fit_h * sc);
            let cx = rect.center().x + vc.transform.pos_x * frame_w;
            let cy = rect.center().y + vc.transform.pos_y * frame_h;
            let draw_r = Rect::from_center_size(Pos2::new(cx, cy), draw_size);

            let mut uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
            if vc.transform.flip_h {
                uv = Rect::from_min_max(Pos2::new(uv.max.x, uv.min.y), Pos2::new(uv.min.x, uv.max.y));
            }
            if vc.transform.flip_v {
                uv = Rect::from_min_max(Pos2::new(uv.min.x, uv.max.y), Pos2::new(uv.max.x, uv.min.y));
            }

            let tint = Self::compute_layer_tint(&vc, t_now, bypass);
            p.image(tex_id, draw_r, uv, tint);

            if *selection == NleSelection::Video(idx) {
                selected_rect = Some(draw_r.intersect(rect.expand(4.0)));
            }
        }

        // Draw Transform Gizmo for selected video clip & handle direct drag
        if let Some(sr) = selected_rect {
            p.rect_stroke(sr, Rounding::ZERO, Stroke::new(1.4_f32, ACCENT));
            for corner in [sr.left_top(), sr.right_top(), sr.left_bottom(), sr.right_bottom()] {
                p.circle_filled(corner, 3.8, Color32::WHITE);
                p.circle_stroke(corner, 3.8, Stroke::new(1.0_f32, ACCENT));
            }
            if let NleSelection::Video(idx) = *selection {
                if resp.drag_started() {
                    on_before_mutate(nle);
                }
                if resp.dragged() && idx < nle.video_clips.len() {
                    let d = resp.drag_delta();
                    let vc = &mut nle.video_clips[idx];
                    vc.transform.pos_x = (vc.transform.pos_x + d.x / frame_w.max(1.0)).clamp(-1.5, 1.5);
                    vc.transform.pos_y = (vc.transform.pos_y + d.y / frame_h.max(1.0)).clamp(-1.5, 1.5);
                    if vc.transform.pos_x.abs() < 0.015 {
                        vc.transform.pos_x = 0.0;
                        p.line_segment([Pos2::new(rect.center().x, rect.top()), Pos2::new(rect.center().x, rect.bottom())], Stroke::new(1.0_f32, STATUS_AMBER));
                    }
                    if vc.transform.pos_y.abs() < 0.015 {
                        vc.transform.pos_y = 0.0;
                        p.line_segment([Pos2::new(rect.left(), rect.center().y), Pos2::new(rect.right(), rect.center().y)], Stroke::new(1.0_f32, STATUS_AMBER));
                    }
                }
            }
        }

        // Render active T1 text overlays (with direct drag-to-move)
        if nle.track_t1_visible {
            let mut txt_drag: Option<(usize, Vec2)> = None;
            for (i, tc) in nle.text_clips.iter().enumerate() {
                if t_now < tc.timeline_start || t_now > tc.timeline_end || tc.text.trim().is_empty() {
                    continue;
                }
                let txt = if tc.uppercase { tc.text.to_uppercase() } else { tc.text.clone() };
                let font_px = ((tc.font_size as f32 / 1920.0) * rect.height() * (tc.scale_pct as f32 / 100.0)).clamp(11.0, 48.0);
                let a = (tc.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                let tcol = match tc.style {
                    BannerStyle::WhiteBox | BannerStyle::YellowBox => Color32::from_rgba_unmultiplied(18, 18, 22, a),
                    _ => Color32::from_rgba_unmultiplied(tc.color[0], tc.color[1], tc.color[2], a),
                };
                let galley = p.layout_no_wrap(txt, FontId::proportional(font_px), tcol);
                let bx = rect.left() + tc.x_pct * rect.width();
                let by = rect.top() + tc.y_pct * rect.height();
                let br = Rect::from_center_size(Pos2::new(bx, by), galley.size() + Vec2::new(16.0, 10.0));
                let bg = match tc.style {
                    BannerStyle::WhiteBox => Some(Color32::from_rgba_unmultiplied(255, 255, 255, a)),
                    BannerStyle::YellowBox => Some(Color32::from_rgba_unmultiplied(255, 230, 0, a)),
                    BannerStyle::RedBox => Some(Color32::from_rgba_unmultiplied(230, 46, 56, a)),
                    BannerStyle::CinemaGlass => Some(Color32::from_rgba_unmultiplied(18, 18, 22, ((a as f32) * 0.78) as u8)),
                    _ => None,
                };
                if let Some(bgc) = bg {
                    p.rect_filled(br, Rounding::same(RADIUS_CTRL), bgc);
                }
                if *selection == NleSelection::Text(i) {
                    p.rect_stroke(br.expand(2.0), Rounding::same(RADIUS_CTRL), Stroke::new(1.3_f32, STATUS_AMBER));
                }
                p.galley(br.min + Vec2::new(8.0, 5.0), galley, Color32::WHITE);

                let tid = ui.make_persistent_id(("nle_txt_drag", &tc.id));
                let tresp = ui.interact(br, tid, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Move);
                if tresp.clicked() || tresp.drag_started() {
                    *selection = NleSelection::Text(i);
                }
                if tresp.dragged() {
                    txt_drag = Some((i, tresp.drag_delta()));
                }
            }
            if let Some((i, d)) = txt_drag {
                nle.text_clips[i].x_pct = (nle.text_clips[i].x_pct + d.x / frame_w.max(1.0)).clamp(0.06, 0.94);
                nle.text_clips[i].y_pct = (nle.text_clips[i].y_pct + d.y / frame_h.max(1.0)).clamp(0.05, 0.95);
            }
        }

        // Cinema Letterbox Bars
        if *aspect == AspectRatio::Cinema239 {
            let bh = rect.height() * 0.128;
            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + bh)), 0.0, Color32::BLACK);
            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - bh), rect.max), 0.0, Color32::BLACK);
        }

        // Safe Zone
        if show_safe_zone && *aspect == AspectRatio::Vertical9x16 {
            let fill = Color32::from_rgba_unmultiplied(255, 69, 58, 30);
            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + rect.height() * 0.12)), 0.0, fill);
            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - rect.height() * 0.22), rect.max), 0.0, fill);
            p.rect_stroke(rect.shrink(6.0), 4.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 55)));
        }

        // Feed Simulator Overlay
        if feed_mode != FeedPreviewMode::Off && *aspect == AspectRatio::Vertical9x16 {
            let icon_x = rect.right() - 22.0;
            let base_y = rect.bottom() - rect.height() * 0.42;
            let labels = match feed_mode {
                FeedPreviewMode::TikTok => ["♥", "💬", "🔖", "↗"],
                FeedPreviewMode::Shorts => ["👍", "👎", "💬", "↗"],
                FeedPreviewMode::Reels => ["♡", "💬", "➤", "⋯"],
                FeedPreviewMode::Off => ["", "", "", ""],
            };
            for (k, ch) in labels.iter().enumerate() {
                let cy = base_y + (k as f32) * 34.0;
                p.circle_filled(Pos2::new(icon_x, cy), 12.0, Color32::from_rgba_unmultiplied(15, 15, 20, 145));
                p.text(Pos2::new(icon_x, cy), Align2::CENTER_CENTER, *ch, FontId::proportional(11.0), Color32::WHITE);
            }
        }

        if compression_sim {
            let pill_txt = if anti_compression { "Анти-мыло ВКЛ" } else { "Симуляция сжатия" };
            let badge = Rect::from_min_size(Pos2::new(rect.right() - 140.0, rect.top() + 10.0), Vec2::new(130.0, 22.0));
            p.rect_filled(badge, Rounding::same(RADIUS_CTRL), Color32::from_rgba_unmultiplied(22, 22, 28, 210));
            p.text(badge.center(), Align2::CENTER_CENTER, pill_txt, FontId::proportional(10.5), TEXT_SECONDARY);
        }

        if bypass {
            let pill = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(88.0, 22.0));
            p.rect_filled(pill, Rounding::same(RADIUS_CTRL), ACCENT);
            p.text(pill.center(), Align2::CENTER_CENTER, "ОРИГИНАЛ", FontId::proportional(10.5), Color32::WHITE);
        }

        p.rect_stroke(rect, Rounding::same(RADIUS_MONITOR), Stroke::new(1.0_f32, BORDER_SUBTLE));
        import_clicked
    }
}

impl Drop for NlePreviewEngine {
    fn drop(&mut self) {
        self.stop();
        if let Ok(mut g) = self.active_child.lock() {
            if let Some(mut ch) = g.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        let (lock, cvar) = &*self.sync;
        if let Ok(mut st) = lock.lock() {
            st.pending = [None, None];
            st.shutdown = true;
            cvar.notify_all();
        }
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

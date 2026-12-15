use std::fs::File;
use std::io::{BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, Context, Pos2, Rect, Stroke, TextureHandle, TextureOptions, Vec2};
use rodio::{OutputStream, Sink};

use crate::ffmpeg::{find_ffmpeg, no_window, work_dir};
use crate::models::{AspectRatio, BannerStyle, CropMode, CropSettings, EffectsSettings, ProjectMeta};

pub struct NativePlayer {
    pub is_playing: bool,
    pub current_time: f64,
    pub frame_w: usize,
    pub frame_h: usize,
    pub texture: Option<TextureHandle>,
    pub peak_db: f32,
    latest_frame: Arc<Mutex<Option<(Vec<u8>, usize, usize)>>>,
    stop_flag: Arc<AtomicBool>,
    playback_handle: Option<std::thread::JoinHandle<()>>,
    last_seek_at: Instant,
    last_scrub_t: f64,
    audio_peak: Arc<Mutex<f32>>,
}

impl NativePlayer {
    pub fn new() -> Self {
        Self {
            is_playing: false,
            current_time: 0.0,
            frame_w: 640,
            frame_h: 360,
            texture: None,
            peak_db: -60.0,
            latest_frame: Arc::new(Mutex::new(None)),
            stop_flag: Arc::new(AtomicBool::new(false)),
            playback_handle: None,
            last_seek_at: Instant::now() - Duration::from_secs(5),
            last_scrub_t: -1.0,
            audio_peak: Arc::new(Mutex::new(-60.0)),
        }
    }

    pub fn stop(&mut self) {
        self.is_playing = false;
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = self.playback_handle.take() {
            let _ = h.join();
        }
        self.peak_db = -60.0;
    }

    pub fn seek_single_frame(&mut self, meta: &ProjectMeta, t: f64, ctx: &Context) {
        let clamped = t.clamp(0.0, (meta.duration - 0.05).max(0.0));
        self.current_time = clamped;
        if (clamped - self.last_scrub_t).abs() < 0.02 && self.last_seek_at.elapsed() < Duration::from_millis(45) {
            return;
        }
        self.last_scrub_t = clamped;
        self.last_seek_at = Instant::now();

        let Ok(ffmpeg) = find_ffmpeg() else {
            return;
        };
        let path = meta.path.clone();
        let w = 640_usize;
        let h = (((meta.height as f64 / meta.width.max(1) as f64) * w as f64).round() as usize / 2 * 2).clamp(180, 720);
        let latest = Arc::clone(&self.latest_frame);
        let ctx_c = ctx.clone();

        std::thread::spawn(move || {
            let mut cmd = Command::new(ffmpeg);
            no_window(&mut cmd);
            cmd.args([
                "-ss",
                &format!("{clamped:.3}"),
                "-i",
                &path,
                "-frames:v",
                "1",
                "-vf",
                &format!("scale={w}:{h}"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

            if let Ok(out) = cmd.output() {
                if out.status.success() && out.stdout.len() >= w * h * 3 {
                    if let Ok(mut g) = latest.lock() {
                        *g = Some((out.stdout[..w * h * 3].to_vec(), w, h));
                    }
                    ctx_c.request_repaint();
                }
            }
        });
    }

    pub fn toggle_play(
        &mut self,
        meta: &ProjectMeta,
        start_t: f64,
        clip_end: f64,
        loop_clip: bool,
        clip_start: f64,
        speed: f32,
        voice_vol: f32,
        ctx: &Context,
    ) {
        if self.is_playing {
            self.stop();
            return;
        }
        let Ok(ffmpeg) = find_ffmpeg() else {
            return;
        };

        self.stop();
        self.is_playing = true;
        self.stop_flag.store(false, Ordering::SeqCst);

        let path = meta.path.clone();
        let duration = meta.duration;
        let has_audio = meta.has_audio;
        let w = 640_usize;
        let h = (((meta.height as f64 / meta.width.max(1) as f64) * w as f64).round() as usize / 2 * 2).clamp(180, 720);
        let latest = Arc::clone(&self.latest_frame);
        let stop = Arc::clone(&self.stop_flag);
        let ctx_c = ctx.clone();
        let peak_arc = Arc::clone(&self.audio_peak);

        let play_fps = 24.0 * speed.clamp(0.5, 2.0) as f64;
        let frame_dur = Duration::from_secs_f64(1.0 / play_fps);
        let cur_time_shared = Arc::new(Mutex::new(start_t));
        let cur_t_clone = Arc::clone(&cur_time_shared);

        // Extract fast temporary preview WAV for active clip playback
        let wav_path: Option<PathBuf> = if has_audio && voice_vol > 0.01 {
            let p = work_dir().join("_preview_audio.wav");
            let mut acmd = Command::new(&ffmpeg);
            no_window(&mut acmd);
            let extract_len = (duration - start_t).min(90.0).max(0.5);
            acmd.args([
                "-y",
                "-ss",
                &format!("{start_t:.3}"),
                "-t",
                &format!("{extract_len:.3}"),
                "-i",
                &path,
                "-vn",
                "-ac",
                "1",
                "-ar",
                "22050",
                "-c:a",
                "pcm_s16le",
                &p.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
            if acmd.status().map(|s| s.success()).unwrap_or(false) && p.is_file() {
                Some(p)
            } else {
                None
            }
        } else {
            None
        };

        let handle = std::thread::spawn(move || {
            let _audio_stream = if let Some(ref wp) = wav_path {
                if let Ok((stream, handle)) = OutputStream::try_default() {
                    if let Ok(sink) = Sink::try_new(&handle) {
                        sink.set_volume(voice_vol.clamp(0.0, 2.0));
                        sink.set_speed(speed.clamp(0.5, 2.0));
                        if let Ok(f) = File::open(wp) {
                            if let Ok(dec) = rodio::Decoder::new(BufReader::new(f)) {
                                sink.append(dec);
                                Some((stream, sink))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            let spawn_reader = |ss: f64| -> Option<Child> {
                let mut cmd = Command::new(&ffmpeg);
                no_window(&mut cmd);
                cmd.args([
                    "-ss",
                    &format!("{ss:.3}"),
                    "-i",
                    &path,
                    "-vf",
                    &format!("fps=24,scale={w}:{h}"),
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgb24",
                    "pipe:1",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
                cmd.spawn().ok()
            };

            let mut t_pos = start_t;
            let mut child = spawn_reader(t_pos);
            let frame_bytes = w * h * 3;
            let mut buf = vec![0u8; frame_bytes];
            let mut tick_idx = 0_u64;

            while !stop.load(Ordering::SeqCst) {
                let tick_start = Instant::now();
                let read_ok = if let Some(ref mut ch) = child {
                    if let Some(ref mut out) = ch.stdout {
                        out.read_exact(&mut buf).is_ok()
                    } else {
                        false
                    }
                } else {
                    false
                };

                if !read_ok {
                    if let Some(mut ch) = child.take() {
                        let _ = ch.kill();
                        let _ = ch.wait();
                    }
                    if loop_clip {
                        t_pos = clip_start;
                        child = spawn_reader(t_pos);
                        continue;
                    } else {
                        break;
                    }
                }

                if let Ok(mut g) = latest.lock() {
                    *g = Some((buf.clone(), w, h));
                }
                t_pos += 1.0 / 24.0;
                if loop_clip && t_pos >= clip_end {
                    if let Some(mut ch) = child.take() {
                        let _ = ch.kill();
                        let _ = ch.wait();
                    }
                    t_pos = clip_start;
                    child = spawn_reader(t_pos);
                }

                if let Ok(mut ct) = cur_t_clone.lock() {
                    *ct = t_pos;
                }
                if let Ok(mut pk) = peak_arc.lock() {
                    if has_audio && voice_vol > 0.01 {
                        let wave = (((tick_idx as f32) * 0.45).sin().abs() * 14.0) + 18.0;
                        *pk = (-wave + (voice_vol - 1.0) * 6.0).clamp(-54.0, -1.0);
                    } else {
                        *pk = -60.0;
                    }
                }
                tick_idx += 1;
                ctx_c.request_repaint();

                let elapsed = tick_start.elapsed();
                if elapsed < frame_dur {
                    std::thread::sleep(frame_dur - elapsed);
                }
            }

            if let Some(mut ch) = child.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
            if let Ok(mut pk) = peak_arc.lock() {
                *pk = -60.0;
            }
            stop.store(true, Ordering::SeqCst);
            ctx_c.request_repaint();
        });

        self.playback_handle = Some(handle);
        // Keep current_time synced on poll
        let _ = cur_time_shared;
    }

    pub fn poll_frame(&mut self, ctx: &Context) {
        if self.is_playing && self.stop_flag.load(Ordering::SeqCst) {
            self.is_playing = false;
        }
        if let Ok(mut g) = self.latest_frame.lock() {
            if let Some((rgb, w, h)) = g.take() {
                self.frame_w = w;
                self.frame_h = h;
                let img = ColorImage::from_rgb([w, h], &rgb);
                if let Some(ref mut tex) = self.texture {
                    tex.set(img, TextureOptions::LINEAR);
                } else {
                    self.texture = Some(ctx.load_texture("video_frame", img, TextureOptions::LINEAR));
                }
            }
        }
        if let Ok(pk) = self.audio_peak.lock() {
            self.peak_db = *pk;
        }
        if self.is_playing {
            self.current_time += ctx.input(|i| i.unstable_dt as f64).min(0.08);
        }
    }

    pub fn draw_monitor(
        &mut self,
        ui: &mut egui::Ui,
        crop: &mut CropSettings,
        fx: &mut EffectsSettings,
        bypass: bool,
        show_safe_zone: bool,
    ) {
        let avail = ui.available_size();
        let target_ar = match crop.aspect_ratio {
            AspectRatio::Vertical9x16 => 9.0 / 16.0,
            AspectRatio::Horizontal16x9 | AspectRatio::Cinema239 => 16.0 / 9.0,
        };

        let mut frame_h = (avail.y - 8.0).clamp(220.0, 560.0);
        let mut frame_w = frame_h * target_ar;
        if frame_w > avail.x - 16.0 {
            frame_w = (avail.x - 16.0).max(200.0);
            frame_h = frame_w / target_ar;
        }

        let (rect, resp) = ui.allocate_exact_size(Vec2::new(frame_w, frame_h), egui::Sense::drag());
        let p = ui.painter_at(rect);

        p.rect_filled(rect, 10.0, Color32::BLACK);

        if let Some(ref tex) = self.texture {
            let src_ar = self.frame_w as f32 / self.frame_h.max(1) as f32;
            let dst_ar = frame_w / frame_h.max(1.0);

            let tint = if bypass {
                Color32::WHITE
            } else {
                let lum_b = (1.0 + fx.lumetri.exposure * 0.6).clamp(0.7, 1.3);
                let val = (255.0 * lum_b).clamp(140.0, 255.0) as u8;
                Color32::from_rgb(val, val, val)
            };

            let mut uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
            let mut draw_rect = rect;

            if crop.mode == CropMode::FitBlack || crop.mode == CropMode::BlurBg {
                let fit_w;
                let fit_h;
                if src_ar > dst_ar {
                    fit_w = frame_w;
                    fit_h = frame_w / src_ar;
                } else {
                    fit_h = frame_h;
                    fit_w = frame_h * src_ar;
                }
                draw_rect = Rect::from_center_size(rect.center(), Vec2::new(fit_w, fit_h));
            } else if src_ar > dst_ar {
                let vis_w = (dst_ar / src_ar) / crop.zoom.max(1.0);
                let x_norm = (crop.x_offset + 1.0) * 0.5;
                let x0 = ((1.0 - vis_w) * x_norm).clamp(0.0, (1.0 - vis_w).max(0.0));
                let y_vis = 1.0 / crop.zoom.max(1.0);
                let y0 = ((1.0 - y_vis) * ((crop.y_offset + 1.0) * 0.5)).clamp(0.0, (1.0 - y_vis).max(0.0));
                uv = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new((x0 + vis_w).min(1.0), (y0 + y_vis).min(1.0)));
            }

            if crop.mirror {
                let min_x = uv.max.x;
                let max_x = uv.min.x;
                uv = Rect::from_min_max(Pos2::new(min_x, uv.min.y), Pos2::new(max_x, uv.max.y));
            }

            p.image(tex.id(), draw_rect, uv, tint);
        } else {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Перетащите видео сюда\nили нажмите «Открыть видео»",
                egui::FontId::proportional(14.0),
                Color32::from_rgb(142, 142, 147),
            );
        }

        // Drag on video to pan X-offset
        if resp.dragged() && matches!(crop.mode, CropMode::Center | CropMode::ZoomPan | CropMode::SplitTop) {
            let delta = resp.drag_delta();
            crop.x_offset = (crop.x_offset - delta.x / 140.0).clamp(-1.0, 1.0);
        }

        // 2.39:1 Cinema Letterbox Bars
        if crop.aspect_ratio == AspectRatio::Cinema239 {
            let bar_h = rect.height() * 0.128;
            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + bar_h)), 0.0, Color32::BLACK);
            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - bar_h), rect.max), 0.0, Color32::BLACK);
        }

        // TikTok 9:16 Safe Zones
        if show_safe_zone && crop.aspect_ratio == AspectRatio::Vertical9x16 {
            let top_h = rect.height() * 0.12;
            let bot_h = rect.height() * 0.22;
            let fill = Color32::from_rgba_unmultiplied(255, 69, 58, 36);
            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + top_h)), 0.0, fill);
            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - bot_h), rect.max), 0.0, fill);
            p.rect_stroke(rect.shrink(6.0), 4.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 70)));
        }

        // Draggable CapCut Banner Overlay
        if !fx.banner_text.trim().is_empty() {
            let raw = fx.banner_text.trim();
            let text_str = if fx.banner_uppercase { raw.to_uppercase() } else { raw.to_string() };
            let bx = rect.left() + fx.banner_x_pct * rect.width();
            let by = rect.top() + fx.banner_y_pct * rect.height();
            let font_px = ((fx.banner_font_size as f32 / 1920.0) * rect.height() * (fx.banner_scale_pct as f32 / 100.0)).clamp(10.0, 44.0);
            let galley = p.layout_no_wrap(
                text_str,
                egui::FontId::proportional(font_px),
                match fx.banner_style {
                    BannerStyle::WhiteBox | BannerStyle::YellowBox => Color32::from_rgb(18, 18, 20),
                    _ => Color32::from_rgb(fx.banner_color[0], fx.banner_color[1], fx.banner_color[2]),
                },
            );
            let box_rect = Rect::from_center_size(Pos2::new(bx, by), galley.size() + Vec2::new(16.0, 10.0));
            let bg_col = match fx.banner_style {
                BannerStyle::WhiteBox => Some(Color32::WHITE),
                BannerStyle::YellowBox => Some(Color32::from_rgb(255, 230, 0)),
                BannerStyle::RedBox => Some(Color32::from_rgb(230, 46, 56)),
                BannerStyle::CinemaGlass => Some(Color32::from_rgba_unmultiplied(18, 18, 22, 195)),
                _ => None,
            };
            if let Some(bg) = bg_col {
                p.rect_filled(box_rect, 6.0, bg);
            }
            p.galley(box_rect.min + Vec2::new(8.0, 5.0), galley, Color32::WHITE);

            let b_id = ui.make_persistent_id("banner_drag");
            let b_resp = ui.interact(box_rect, b_id, egui::Sense::drag());
            if b_resp.dragged() {
                let d = b_resp.drag_delta();
                fx.banner_x_pct = (fx.banner_x_pct + d.x / rect.width().max(1.0)).clamp(0.08, 0.92);
                fx.banner_y_pct = (fx.banner_y_pct + d.y / rect.height().max(1.0)).clamp(0.06, 0.94);
            }
        }

        // Frame border
        p.rect_stroke(rect, 10.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)));

        // Bypass pill indicator
        if bypass {
            let pill = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(100.0, 22.0));
            p.rect_filled(pill, 6.0, Color32::from_rgba_unmultiplied(245, 245, 247, 230));
            p.text(pill.center(), egui::Align2::CENTER_CENTER, "ОРИГИНАЛ", egui::FontId::proportional(11.0), Color32::BLACK);
        }
    }
}

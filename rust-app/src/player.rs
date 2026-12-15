use std::fs::File;
use std::io::{BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, Context, Pos2, Rect, Rounding, Stroke, TextureHandle, TextureOptions, Vec2};
use rodio::{OutputStream, Sink};

use crate::ffmpeg::{background_cmd, find_ffmpeg, work_dir};
use crate::models::{
    AspectRatio, BannerStyle, CropMode, CropSettings, EffectsSettings, FeedPreviewMode, ProjectMeta,
};
use crate::theme::{
    draw_dashed_rect, ACCENT, BG_GHOST_HOVER, BG_INPUT, BG_MONITOR_EMPTY, BG_STAGE, BORDER_DASH,
    BORDER_DIVIDER, BORDER_SUBTLE, RADIUS_CTRL, RADIUS_MONITOR, STATUS_AMBER, STATUS_GREEN,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

struct SeekRequest {
    path: String,
    t: f64,
    w: usize,
    h: usize,
    fast_scrub: bool,
    generation: u64,
    ctx: Context,
}

fn preview_dims(meta: &ProjectMeta, max_long_edge: usize) -> (usize, usize) {
    let sw = (meta.width as usize).max(2);
    let sh = (meta.height as usize).max(2);
    let long = sw.max(sh);
    let (w, h) = if long <= max_long_edge {
        (sw, sh)
    } else {
        let scale = max_long_edge as f64 / long as f64;
        ((sw as f64 * scale).round() as usize, (sh as f64 * scale).round() as usize)
    };
    let even_w = (w / 2 * 2).max(2);
    let even_h = (h / 2 * 2).max(2);
    (even_w, even_h)
}

struct SeekState {
    pending: Option<SeekRequest>,
    shutdown: bool,
}

pub fn compute_pan_bounds(src_w: u32, src_h: u32, crop: &CropSettings) -> (f32, f32, bool, bool) {
    if !matches!(crop.mode, CropMode::Center | CropMode::ZoomPan | CropMode::SplitTop) {
        return (1.0, 1.0, false, false);
    }
    let src_ar = (src_w.max(1) as f32) / (src_h.max(1) as f32);
    let dst_ar = match crop.aspect_ratio {
        AspectRatio::Vertical9x16 => 9.0 / 16.0,
        AspectRatio::Square1x1 => 1.0,
        AspectRatio::Horizontal16x9 => 16.0 / 9.0,
        AspectRatio::Cinema239 => 2.39,
    };
    let zoom = crop.zoom.max(1.0);
    let (vis_w, vis_h) = if src_ar >= dst_ar {
        (((dst_ar / src_ar) / zoom).clamp(0.05, 1.0), (1.0 / zoom).clamp(0.05, 1.0))
    } else {
        ((1.0 / zoom).clamp(0.05, 1.0), ((src_ar / dst_ar) / zoom).clamp(0.05, 1.0))
    };
    let can_pan_x = (1.0 - vis_w) > 0.005;
    let can_pan_y = (1.0 - vis_h) > 0.005;
    (vis_w, vis_h, can_pan_x, can_pan_y)
}

pub struct NativePlayer {
    pub is_playing: bool,
    pub current_time: f64,
    pub frame_w: usize,
    pub frame_h: usize,
    pub texture: Option<TextureHandle>,
    pub peak_db: f32,
    monitor_phys_w: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub seek_spawn_count: Arc<AtomicU64>,
    latest_frame: Arc<Mutex<Option<(Vec<u8>, usize, usize)>>>,
    stop_flag: Arc<AtomicBool>,
    playback_handle: Option<std::thread::JoinHandle<()>>,
    active_play_child: Arc<Mutex<Option<Child>>>,
    last_seek_at: Instant,
    last_scrub_t: f64,
    audio_peak: Arc<Mutex<f32>>,
    shared_time: Arc<Mutex<f64>>,
    seek_sync: Arc<(Mutex<SeekState>, Condvar)>,
    seek_generation: Arc<AtomicU64>,
    active_seek_child: Arc<Mutex<Option<Child>>>,
    seek_worker: Option<std::thread::JoinHandle<()>>,
}

impl NativePlayer {
    pub fn new() -> Self {
        let latest_frame = Arc::new(Mutex::new(None));
        let seek_sync = Arc::new((
            Mutex::new(SeekState {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let seek_generation = Arc::new(AtomicU64::new(0));
        let active_seek_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let seek_spawn_count = Arc::new(AtomicU64::new(0));

        let sync_w = Arc::clone(&seek_sync);
        let gen_w = Arc::clone(&seek_generation);
        let child_w = Arc::clone(&active_seek_child);
        let frame_w = Arc::clone(&latest_frame);
        let count_w = Arc::clone(&seek_spawn_count);

        let seek_worker = std::thread::spawn(move || {
            let mut reusable_buf: Vec<u8> = Vec::new();
            loop {
                let mut req = {
                    let (lock, cvar) = &*sync_w;
                    let Ok(mut st) = lock.lock() else {
                        break;
                    };
                    while st.pending.is_none() && !st.shutdown {
                        let Ok(next_st) = cvar.wait(st) else {
                            return;
                        };
                        st = next_st;
                    }
                    if st.shutdown {
                        break;
                    }
                    let Some(r) = st.pending.take() else {
                        continue;
                    };
                    r
                };

                // Coalesce burst scrub events cleanly using Condvar timeout so Drop wakes instantly
                if req.fast_scrub {
                    let (lock, cvar) = &*sync_w;
                    if let Ok(mut st) = lock.lock() {
                        if !st.shutdown && st.pending.is_none() {
                            if let Ok((after, _)) = cvar.wait_timeout(st, Duration::from_millis(30)) {
                                st = after;
                            } else {
                                continue;
                            }
                        }
                        if st.shutdown {
                            break;
                        }
                        if let Some(newer) = st.pending.take() {
                            req = newer;
                        }
                    }
                }

                // Drain any newer pending request queued right before spawn
                if let Ok(mut st) = sync_w.0.lock() {
                    if st.shutdown {
                        break;
                    }
                    if let Some(newer) = st.pending.take() {
                        req = newer;
                    }
                }

                if gen_w.load(Ordering::SeqCst) != req.generation {
                    let has_newer = sync_w.0.lock().map(|s| s.pending.is_some()).unwrap_or(false);
                    if has_newer {
                        continue;
                    }
                }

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
                if req.fast_scrub {
                    args.push("-noaccurate_seek".to_string());
                }
                args.extend([
                    "-ss".to_string(),
                    format!("{:.3}", req.t),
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
                        if req.fast_scrub { "bilinear" } else { "lanczos" }
                    ),
                    "-f".to_string(),
                    "rawvideo".to_string(),
                    "-pix_fmt".to_string(),
                    "rgb24".to_string(),
                    "pipe:1".to_string(),
                ]);
                cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::null());

                count_w.fetch_add(1, Ordering::SeqCst);
                let Ok(mut child) = cmd.spawn() else {
                    continue;
                };
                // Take stdout BEFORE placing child into active_seek_child so kill() never deadlocks
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    let _ = child.wait();
                    continue;
                };
                if let Ok(mut ch_g) = child_w.lock() {
                    *ch_g = Some(child);
                }

                let need = req.w * req.h * 3;
                if reusable_buf.len() != need {
                    reusable_buf.resize(need, 0);
                }
                let read_ok = stdout.read_exact(&mut reusable_buf).is_ok();
                drop(stdout);

                let status_ok = if let Ok(mut ch_g) = child_w.lock() {
                    if let Some(mut ch) = ch_g.take() {
                        ch.wait().map(|s| s.success()).unwrap_or(false)
                    } else {
                        false
                    }
                } else {
                    false
                };

                if read_ok && status_ok {
                    let is_latest = gen_w.load(Ordering::SeqCst) == req.generation;
                    if let Ok(mut g) = frame_w.lock() {
                        if is_latest || g.is_none() {
                            *g = Some((reusable_buf.clone(), req.w, req.h));
                        }
                    }
                    req.ctx.request_repaint();
                }
            }
        });

        Self {
            is_playing: false,
            current_time: 0.0,
            frame_w: 640,
            frame_h: 360,
            texture: None,
            peak_db: -60.0,
            monitor_phys_w: 1280,
            seek_spawn_count,
            latest_frame,
            stop_flag: Arc::new(AtomicBool::new(false)),
            playback_handle: None,
            active_play_child: Arc::new(Mutex::new(None)),
            last_seek_at: Instant::now() - Duration::from_secs(5),
            last_scrub_t: -1.0,
            audio_peak: Arc::new(Mutex::new(-60.0)),
            shared_time: Arc::new(Mutex::new(0.0)),
            seek_sync,
            seek_generation,
            active_seek_child,
            seek_worker: Some(seek_worker),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn has_pending_frame(&self) -> bool {
        self.texture.is_some()
            || self
                .latest_frame
                .lock()
                .map(|g| g.is_some())
                .unwrap_or(false)
    }

    pub fn stop(&mut self) {
        self.is_playing = false;
        self.stop_flag.store(true, Ordering::SeqCst);
        // Kill active playback ffmpeg BEFORE join() so UI thread unblocks in <1ms
        if let Ok(mut ch_g) = self.active_play_child.lock() {
            if let Some(mut ch) = ch_g.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        if let Some(h) = self.playback_handle.take() {
            let _ = h.join();
        }
        self.peak_db = -60.0;
    }

    pub fn seek_single_frame(&mut self, meta: &ProjectMeta, t: f64, ctx: &Context) {
        self.seek_frame(meta, t, false, ctx);
    }

    pub fn seek_frame(&mut self, meta: &ProjectMeta, t: f64, fast_scrub: bool, ctx: &Context) {
        let clamped = t.clamp(0.0, (meta.duration - 0.05).max(0.0));
        self.current_time = clamped;
        if let Ok(mut st) = self.shared_time.lock() {
            *st = clamped;
        }
        if fast_scrub
            && (clamped - self.last_scrub_t).abs() < 0.015
            && self.last_seek_at.elapsed() < Duration::from_millis(30)
        {
            return;
        }

        // Cancel a stale running ffmpeg seek without blocking UI on wait()
        if !fast_scrub || self.last_seek_at.elapsed() >= Duration::from_millis(60) {
            if let Ok(mut ch_g) = self.active_seek_child.try_lock() {
                if let Some(ref mut ch) = *ch_g {
                    let _ = ch.kill();
                }
            }
            self.last_seek_at = Instant::now();
        }
        self.last_scrub_t = clamped;

        let (w, h) = preview_dims(
            meta,
            if fast_scrub {
                960
            } else {
                self.monitor_phys_w.clamp(1080, 1920)
            },
        );
        let gen = self.seek_generation.fetch_add(1, Ordering::SeqCst) + 1;

        let (lock, cvar) = &*self.seek_sync;
        if let Ok(mut st) = lock.lock() {
            st.pending = Some(SeekRequest {
                path: meta.path.clone(),
                t: clamped,
                w,
                h,
                fast_scrub,
                generation: gen,
                ctx: ctx.clone(),
            });
            cvar.notify_one();
        }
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
        let (w, h) = preview_dims(meta, 1280);
        let latest = Arc::clone(&self.latest_frame);
        let stop = Arc::clone(&self.stop_flag);
        let ctx_c = ctx.clone();
        let peak_arc = Arc::clone(&self.audio_peak);
        let active_child_arc = Arc::clone(&self.active_play_child);
        let cur_t_clone = Arc::clone(&self.shared_time);
        if let Ok(mut ct) = cur_t_clone.lock() {
            *ct = start_t;
        }

        let play_fps = 24.0 * speed.clamp(0.5, 2.0) as f64;
        let frame_dur = Duration::from_secs_f64(1.0 / play_fps);

        let handle = std::thread::spawn(move || {
            // 1. Extract temporary preview WAV cleanly inside worker thread (never block UI)
            let wav_path: Option<PathBuf> = if has_audio && voice_vol > 0.01 && !stop.load(Ordering::SeqCst) {
                let p = work_dir().join("_preview_audio.wav");
                let extract_start = if loop_clip { clip_start } else { start_t };
                let extract_len = if loop_clip {
                    (clip_end - clip_start).clamp(0.5, 60.0)
                } else {
                    (duration - start_t).clamp(0.5, 60.0)
                };
                let mut acmd = Command::new(&ffmpeg);
                background_cmd(&mut acmd);
                acmd.args([
                    "-y",
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-threads",
                    "1",
                    "-ss",
                    &format!("{extract_start:.3}"),
                    "-t",
                    &format!("{extract_len:.3}"),
                    "-i",
                    &path,
                    "-vn",
                    "-sn",
                    "-dn",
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

                if let Ok(ach) = acmd.spawn() {
                    if let Ok(mut g) = active_child_arc.lock() {
                        *g = Some(ach);
                    }
                    loop {
                        if stop.load(Ordering::SeqCst) {
                            if let Ok(mut g) = active_child_arc.lock() {
                                if let Some(mut ch) = g.take() {
                                    let _ = ch.kill();
                                    let _ = ch.wait();
                                }
                            }
                            break;
                        }
                        let done = if let Ok(mut g) = active_child_arc.lock() {
                            if let Some(ref mut ch) = *g {
                                matches!(ch.try_wait(), Ok(Some(_)) | Err(_))
                            } else {
                                true
                            }
                        } else {
                            true
                        };
                        if done {
                            if let Ok(mut g) = active_child_arc.lock() {
                                if let Some(mut ch) = g.take() {
                                    let _ = ch.wait();
                                }
                            }
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(12));
                    }
                }
                if !stop.load(Ordering::SeqCst) && p.is_file() {
                    Some(p)
                } else {
                    None
                }
            } else {
                None
            };

            if stop.load(Ordering::SeqCst) {
                return;
            }

            let audio_ctx: Option<(OutputStream, Sink)> = wav_path.as_ref().and_then(|_| {
                let (stream, handle) = OutputStream::try_default().ok()?;
                let sink = Sink::try_new(&handle).ok()?;
                sink.set_volume(voice_vol.clamp(0.0, 2.0));
                sink.set_speed(speed.clamp(0.5, 2.0));
                Some((stream, sink))
            });

            let append_audio = |seek_in_wav: f64| {
                if let (Some(ref wp), Some((_, ref sink))) = (&wav_path, &audio_ctx) {
                    sink.clear();
                    if let Ok(f) = File::open(wp) {
                        if let Ok(dec) = rodio::Decoder::new(BufReader::new(f)) {
                            use rodio::Source;
                            let skip_d = Duration::from_secs_f64(seek_in_wav.max(0.0));
                            sink.append(dec.skip_duration(skip_d));
                            sink.play();
                        }
                    }
                }
            };

            let spawn_reader = |ss: f64| -> Option<(Child, std::process::ChildStdout)> {
                let seg_dur = if loop_clip {
                    (clip_end - ss).clamp(0.2, 120.0)
                } else {
                    (duration - ss).clamp(0.2, 600.0)
                };
                let mut cmd = Command::new(&ffmpeg);
                background_cmd(&mut cmd);
                cmd.args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-threads",
                    "2",
                    "-ss",
                    &format!("{ss:.3}"),
                    "-t",
                    &format!("{seg_dur:.3}"),
                    "-i",
                    &path,
                    "-an",
                    "-sn",
                    "-dn",
                    "-vf",
                    &format!("fps=24,scale={w}:{h}:flags=bicubic"),
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgb24",
                    "pipe:1",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
                let mut ch = cmd.spawn().ok()?;
                let out = ch.stdout.take()?;
                Some((ch, out))
            };

            let mut t_pos = start_t;
            let init_audio_offset = if loop_clip {
                (start_t - clip_start).max(0.0)
            } else {
                0.0
            };
            append_audio(init_audio_offset);

            let mut cur_stdout = if let Some((ch, out)) = spawn_reader(t_pos) {
                if let Ok(mut g) = active_child_arc.lock() {
                    *g = Some(ch);
                }
                Some(out)
            } else {
                None
            };

            let frame_bytes = w * h * 3;
            let mut buf = vec![0u8; frame_bytes];
            let mut tick_idx = 0_u64;

            while !stop.load(Ordering::SeqCst) {
                let tick_start = Instant::now();
                let read_ok = if let Some(ref mut out) = cur_stdout {
                    out.read_exact(&mut buf).is_ok()
                } else {
                    false
                };

                if !read_ok {
                    cur_stdout = None;
                    if let Ok(mut g) = active_child_arc.lock() {
                        if let Some(mut ch) = g.take() {
                            let _ = ch.kill();
                            let _ = ch.wait();
                        }
                    }
                    if loop_clip && !stop.load(Ordering::SeqCst) {
                        t_pos = clip_start;
                        append_audio(0.0);
                        if let Some((ch, out)) = spawn_reader(t_pos) {
                            if let Ok(mut g) = active_child_arc.lock() {
                                *g = Some(ch);
                            }
                            cur_stdout = Some(out);
                            continue;
                        }
                    }
                    break;
                }

                // Swap buffer cleanly instead of cloning full frame every tick
                let mut next_buf = Vec::new();
                if let Ok(mut g) = latest.lock() {
                    if let Some((old_vec, _, _)) = g.take() {
                        if old_vec.len() == frame_bytes {
                            next_buf = old_vec;
                        }
                    }
                    let frame_vec = std::mem::take(&mut buf);
                    *g = Some((frame_vec, w, h));
                }
                if next_buf.len() == frame_bytes {
                    buf = next_buf;
                } else {
                    buf.resize(frame_bytes, 0);
                }

                t_pos += 1.0 / 24.0;
                if loop_clip && t_pos >= clip_end && !stop.load(Ordering::SeqCst) {
                    cur_stdout = None;
                    if let Ok(mut g) = active_child_arc.lock() {
                        if let Some(mut ch) = g.take() {
                            let _ = ch.kill();
                            let _ = ch.wait();
                        }
                    }
                    t_pos = clip_start;
                    append_audio(0.0);
                    if let Some((ch, out)) = spawn_reader(t_pos) {
                        if let Ok(mut g) = active_child_arc.lock() {
                            *g = Some(ch);
                        }
                        cur_stdout = Some(out);
                    }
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

            drop(cur_stdout);
            if let Ok(mut g) = active_child_arc.lock() {
                if let Some(mut ch) = g.take() {
                    let _ = ch.kill();
                    let _ = ch.wait();
                }
            }
            if let Some((_, ref sink)) = audio_ctx {
                sink.stop();
            }
            if let Ok(mut pk) = peak_arc.lock() {
                *pk = -60.0;
            }
            stop.store(true, Ordering::SeqCst);
            ctx_c.request_repaint();
        });

        self.playback_handle = Some(handle);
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
            if let Ok(ct) = self.shared_time.lock() {
                self.current_time = *ct;
            }
        }
    }

    pub fn draw_monitor(
        &mut self,
        ui: &mut egui::Ui,
        crop: &mut CropSettings,
        fx: &mut EffectsSettings,
        bypass: bool,
        show_safe_zone: bool,
        feed_mode: FeedPreviewMode,
        mute_test_remaining: Option<f32>,
        compression_sim: bool,
    ) -> bool {
        let mut open_clicked = false;
        let avail = ui.available_size();
        let target_ar = match crop.aspect_ratio {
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

        let (rect, resp) = ui.allocate_exact_size(Vec2::new(frame_w, frame_h), egui::Sense::drag());
        self.monitor_phys_w = (rect.width() * ui.ctx().pixels_per_point()).round().clamp(640.0, 1920.0) as usize;
        let p = ui.painter_at(rect);

        let (vis_w, vis_h, can_pan_x, can_pan_y) =
            compute_pan_bounds(self.frame_w as u32, self.frame_h as u32, crop);
        if !can_pan_x {
            crop.x_offset = 0.0;
        }
        if !can_pan_y {
            crop.y_offset = 0.0;
        }

        if let Some(ref tex) = self.texture {
            p.rect_filled(rect, Rounding::same(RADIUS_MONITOR), BG_STAGE);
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
            } else if matches!(crop.mode, CropMode::Center | CropMode::ZoomPan | CropMode::SplitTop) {
                let x_norm = (crop.x_offset + 1.0) * 0.5;
                let x0 = ((1.0 - vis_w) * x_norm).clamp(0.0, (1.0 - vis_w).max(0.0));
                let y_norm = (crop.y_offset + 1.0) * 0.5;
                let y0 = ((1.0 - vis_h) * y_norm).clamp(0.0, (1.0 - vis_h).max(0.0));
                uv = Rect::from_min_max(
                    Pos2::new(x0, y0),
                    Pos2::new((x0 + vis_w).min(1.0), (y0 + vis_h).min(1.0)),
                );
            }

            if crop.mirror {
                let min_x = uv.max.x;
                let max_x = uv.min.x;
                uv = Rect::from_min_max(Pos2::new(min_x, uv.min.y), Pos2::new(max_x, uv.max.y));
            }

            p.image(tex.id(), draw_rect, uv, tint);
        } else {
            // Pro Empty Drop-Zone Card (#111115 + dashed perimeter + icon + CTA button)
            p.rect_filled(rect, Rounding::same(RADIUS_MONITOR), BG_MONITOR_EMPTY);
            draw_dashed_rect(
                &p,
                rect.shrink(6.0),
                7.0,
                5.0,
                Stroke::new(1.2_f32, BORDER_DASH),
            );

            let c = rect.center();
            let icon_center = Pos2::new(c.x, c.y - 48.0);
            p.circle_filled(icon_center, 24.0, BG_INPUT);
            p.circle_stroke(icon_center, 24.0, Stroke::new(1.0_f32, BORDER_DIVIDER));
            // Clean vector play triangle inside circle
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(icon_center.x - 5.0, icon_center.y - 8.0),
                    Pos2::new(icon_center.x - 5.0, icon_center.y + 8.0),
                    Pos2::new(icon_center.x + 9.0, icon_center.y),
                ],
                TEXT_SECONDARY,
                Stroke::NONE,
            ));

            p.text(
                Pos2::new(c.x, c.y - 6.0),
                egui::Align2::CENTER_CENTER,
                "Перетащите видео сюда",
                egui::FontId::proportional(14.0),
                TEXT_PRIMARY,
            );
            p.text(
                Pos2::new(c.x, c.y + 16.0),
                egui::Align2::CENTER_CENTER,
                "MP4, MOV, MKV, WEBM • с диска",
                egui::FontId::proportional(11.5),
                TEXT_MUTED,
            );

            let btn_rect = Rect::from_center_size(Pos2::new(c.x, c.y + 52.0), Vec2::new(146.0, 32.0));
            let btn_id = ui.make_persistent_id("empty_monitor_open_btn");
            let b_resp = ui.interact(btn_rect, btn_id, egui::Sense::click());
            let b_fill = if b_resp.hovered() { BG_GHOST_HOVER } else { BG_INPUT };
            let b_stroke = if b_resp.hovered() {
                Stroke::new(1.0_f32, ACCENT)
            } else {
                Stroke::new(1.0_f32, BORDER_DIVIDER)
            };
            p.rect_filled(btn_rect, Rounding::same(RADIUS_CTRL), b_fill);
            p.rect_stroke(btn_rect, Rounding::same(RADIUS_CTRL), b_stroke);
            p.text(
                btn_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Открыть видео",
                egui::FontId::proportional(12.5),
                TEXT_PRIMARY,
            );
            if b_resp.clicked() {
                open_clicked = true;
            }
        }

        // Drag on video to pan X/Y-offset ONLY along axes that actually have pan slack
        if self.texture.is_some() && (can_pan_x || can_pan_y) {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                let delta = resp.drag_delta();
                if can_pan_x {
                    crop.x_offset = (crop.x_offset - delta.x / 140.0).clamp(-1.0, 1.0);
                }
                if can_pan_y {
                    crop.y_offset = (crop.y_offset - delta.y / 140.0).clamp(-1.0, 1.0);
                }
            }
        }

        // 2.39:1 Cinema Letterbox Bars
        if self.texture.is_some() && crop.aspect_ratio == AspectRatio::Cinema239 {
            let bar_h = rect.height() * 0.128;
            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + bar_h)), 0.0, Color32::BLACK);
            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - bar_h), rect.max), 0.0, Color32::BLACK);
        }

        // TikTok 9:16 Safe Zones
        if show_safe_zone && crop.aspect_ratio == AspectRatio::Vertical9x16 {
            let top_h = rect.height() * 0.12;
            let bot_h = rect.height() * 0.22;
            let fill = Color32::from_rgba_unmultiplied(255, 69, 58, 32);
            p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + top_h)), 0.0, fill);
            p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - bot_h), rect.max), 0.0, fill);
            p.rect_stroke(rect.shrink(6.0), 4.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 55)));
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
                p.rect_filled(box_rect, RADIUS_CTRL, bg);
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
        if self.texture.is_some() {
            p.rect_stroke(rect, Rounding::same(RADIUS_MONITOR), Stroke::new(1.0_f32, BORDER_SUBTLE));
        }

        // TikTok / Shorts / Reels Live Feed Simulator Overlay
        if feed_mode != FeedPreviewMode::Off && crop.aspect_ratio == AspectRatio::Vertical9x16 {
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
                p.circle_filled(
                    Pos2::new(icon_x, cy),
                    12.0,
                    Color32::from_rgba_unmultiplied(15, 15, 20, 145),
                );
                p.text(
                    Pos2::new(icon_x, cy),
                    egui::Align2::CENTER_CENTER,
                    *ch,
                    egui::FontId::proportional(11.0),
                    Color32::from_rgba_unmultiplied(245, 245, 247, 220),
                );
            }
            let cap_y = rect.bottom() - 48.0;
            p.rect_filled(
                Rect::from_min_max(Pos2::new(rect.left(), cap_y - 14.0), rect.max),
                Rounding::ZERO,
                Color32::from_rgba_unmultiplied(0, 0, 0, 95),
            );
            p.text(
                Pos2::new(rect.left() + 12.0, cap_y),
                egui::Align2::LEFT_TOP,
                "@morozov_studio",
                egui::FontId::proportional(11.5),
                Color32::WHITE,
            );
            p.text(
                Pos2::new(rect.left() + 12.0, cap_y + 16.0),
                egui::Align2::LEFT_TOP,
                format!("{} • Превью зоны интерфейса", feed_mode.label()),
                egui::FontId::proportional(10.0),
                Color32::from_rgba_unmultiplied(220, 220, 228, 210),
            );
            p.text(
                Pos2::new(rect.center().x, rect.top() + 16.0),
                egui::Align2::CENTER_CENTER,
                match feed_mode {
                    FeedPreviewMode::TikTok => "Подписки   |   Рекомендации",
                    FeedPreviewMode::Shorts => "Shorts",
                    FeedPreviewMode::Reels => "Reels",
                    FeedPreviewMode::Off => "",
                },
                egui::FontId::proportional(11.0),
                Color32::from_rgba_unmultiplied(245, 245, 247, 210),
            );
        }

        // Social compression preview / Anti-Compression status badge
        if compression_sim && self.texture.is_some() {
            if !fx.anti_compression {
                // Subtle macroblock check lines showing dark banding risk before anti-compression
                let step = 18.0_f32;
                let line_col = Color32::from_rgba_unmultiplied(255, 255, 255, 11);
                let mut x = rect.left() + step;
                while x < rect.right() {
                    p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0_f32, line_col));
                    x += step;
                }
            }
            let badge_w = if fx.anti_compression { 156.0 } else { 142.0 };
            let badge_r = Rect::from_min_size(Pos2::new(rect.right() - badge_w - 10.0, rect.top() + 10.0), Vec2::new(badge_w, 22.0));
            p.rect_filled(
                badge_r,
                Rounding::same(RADIUS_CTRL),
                if fx.anti_compression {
                    Color32::from_rgba_unmultiplied(24, 92, 48, 220)
                } else {
                    Color32::from_rgba_unmultiplied(110, 68, 12, 220)
                },
            );
            p.text(
                badge_r.center(),
                egui::Align2::CENTER_CENTER,
                if fx.anti_compression { "Анти-мыло ВКЛ" } else { "Симуляция TikTok" },
                egui::FontId::proportional(10.5),
                if fx.anti_compression { STATUS_GREEN } else { STATUS_AMBER },
            );
        }

        // Mute-Scroll 1.5s Test Indicator
        if let Some(rem) = mute_test_remaining {
            let pill = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 36.0), Vec2::new(168.0, 24.0));
            p.rect_filled(pill, Rounding::same(RADIUS_CTRL), Color32::from_rgba_unmultiplied(255, 159, 10, 230));
            p.text(
                pill.center(),
                egui::Align2::CENTER_CENTER,
                format!("🔇 БЕЗ ЗВУКА: {rem:.1}с"),
                egui::FontId::proportional(11.0),
                Color32::from_rgb(15, 15, 18),
            );
        }

        // Bypass pill indicator
        if bypass {
            let pill = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(92.0, 22.0));
            p.rect_filled(pill, Rounding::same(RADIUS_CTRL), ACCENT);
            p.text(pill.center(), egui::Align2::CENTER_CENTER, "ОРИГИНАЛ", egui::FontId::proportional(11.0), Color32::WHITE);
        }

        open_clicked
    }
}

impl Drop for NativePlayer {
    fn drop(&mut self) {
        self.stop();
        if let Ok(mut ch_g) = self.active_seek_child.lock() {
            if let Some(mut ch) = ch_g.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        let (lock, cvar) = &*self.seek_sync;
        if let Ok(mut st) = lock.lock() {
            st.pending = None;
            st.shutdown = true;
            cvar.notify_all();
        }
        if let Some(h) = self.seek_worker.take() {
            let _ = h.join();
        }
    }
}

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct CapturedReplay {
    pub path: PathBuf,
    pub filename: String,
    pub size_bytes: u64,
    #[allow(dead_code)]
    pub detected_unix: u64,
}

#[derive(Debug, Clone)]
pub struct WatcherConfig {
    pub enabled: bool,
    pub watch_dir: PathBuf,
    pub auto_open: bool,
    pub auto_export: bool,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        let default_dir = detect_default_replay_dirs()
            .into_iter()
            .next()
            .map(|(_, p)| p)
            .or_else(dirs::video_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            enabled: false,
            watch_dir: default_dir,
            auto_open: true,
            auto_export: false,
        }
    }
}

pub fn is_supported_video(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "mov" | "mkv" | "webm" | "avi"
    )
}

pub fn detect_default_replay_dirs() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if let Some(vid) = dirs::video_dir() {
        let candidates = [
            ("ShadowPlay / Captures", vid.join("Captures")),
            ("OBS Recordings", vid.join("OBS")),
            ("Видео (Videos)", vid.clone()),
        ];
        for (label, p) in candidates {
            if p.is_dir() {
                out.push((label.to_string(), p));
            }
        }
    }
    if let Some(desk) = dirs::desktop_dir() {
        if desk.is_dir() {
            out.push(("Рабочий стол".to_string(), desk));
        }
    }
    out
}

pub fn scan_once_in(
    dir: &Path,
    known_existing: &mut HashSet<PathBuf>,
    pending: &mut HashMap<PathBuf, (u64, u8)>,
    min_size_bytes: u64,
) -> Vec<CapturedReplay> {
    let mut ready = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return ready;
    };
    let mut present_now = HashSet::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() || !is_supported_video(&p) {
            continue;
        }
        present_now.insert(p.clone());
        if known_existing.contains(&p) {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if size < min_size_bytes {
            continue;
        }
        match pending.get(&p).copied() {
            Some((prev_sz, stable_ticks)) => {
                if prev_sz == size {
                    let next_ticks = stable_ticks.saturating_add(1);
                    if next_ticks >= 2 {
                        pending.remove(&p);
                        known_existing.insert(p.clone());
                        let filename = p
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "replay.mp4".to_string());
                        ready.push(CapturedReplay {
                            path: p,
                            filename,
                            size_bytes: size,
                            detected_unix: now,
                        });
                    } else {
                        pending.insert(p, (size, next_ticks));
                    }
                } else {
                    pending.insert(p, (size, 0));
                }
            }
            None => {
                pending.insert(p, (size, 0));
            }
        }
    }

    pending.retain(|k, _| present_now.contains(k));
    ready
}

fn seed_existing(dir: &Path) -> HashSet<PathBuf> {
    let mut set = HashSet::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && is_supported_video(&p) {
                set.insert(p);
            }
        }
    }
    set
}

pub struct ReplayWatcher {
    state: Arc<(Mutex<WatcherInner>, Condvar)>,
    events: Arc<Mutex<Vec<CapturedReplay>>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

struct WatcherInner {
    cfg: WatcherConfig,
    ctx: Option<egui::Context>,
    known_existing: HashSet<PathBuf>,
    pending: HashMap<PathBuf, (u64, u8)>,
}

impl ReplayWatcher {
    pub fn new(initial: WatcherConfig) -> Self {
        let known = if initial.enabled {
            seed_existing(&initial.watch_dir)
        } else {
            HashSet::new()
        };
        let state = Arc::new((
            Mutex::new(WatcherInner {
                cfg: initial,
                ctx: None,
                known_existing: known,
                pending: HashMap::new(),
            }),
            Condvar::new(),
        ));
        let events = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let st_w = Arc::clone(&state);
        let ev_w = Arc::clone(&events);
        let sd_w = Arc::clone(&shutdown);

        let handle = std::thread::spawn(move || loop {
            if sd_w.load(Ordering::Relaxed) {
                break;
            }
            let (lock, cvar) = &*st_w;
            let (enabled, watch_dir, ctx_opt, mut known, mut pending) = {
                let Ok(mut g) = lock.lock() else {
                    break;
                };
                if !g.cfg.enabled {
                    let Ok((g2, _)) = cvar.wait_timeout(g, Duration::from_millis(1500)) else {
                        continue;
                    };
                    g = g2;
                }
                if sd_w.load(Ordering::Relaxed) {
                    break;
                }
                if !g.cfg.enabled {
                    continue;
                }
                (
                    g.cfg.enabled,
                    g.cfg.watch_dir.clone(),
                    g.ctx.clone(),
                    std::mem::take(&mut g.known_existing),
                    std::mem::take(&mut g.pending),
                )
            };

            if enabled && watch_dir.is_dir() {
                let captured = scan_once_in(&watch_dir, &mut known, &mut pending, 102_400);
                let has_new = !captured.is_empty();
                if has_new {
                    if let Ok(mut eg) = ev_w.lock() {
                        eg.extend(captured);
                    }
                }
                if let Ok(mut g) = lock.lock() {
                    if g.cfg.watch_dir == watch_dir {
                        g.known_existing = known;
                        g.pending = pending;
                    }
                }
                if has_new {
                    if let Some(ref c) = ctx_opt {
                        c.request_repaint();
                    }
                }
            }

            if let Ok(g) = lock.lock() {
                let _ = cvar.wait_timeout(g, Duration::from_millis(1500));
            }
        });

        Self {
            state,
            events,
            shutdown,
            handle: Some(handle),
        }
    }

    pub fn set_config(&self, cfg: WatcherConfig, ctx: &egui::Context) {
        let (lock, cvar) = &*self.state;
        if let Ok(mut g) = lock.lock() {
            let dir_changed = g.cfg.watch_dir != cfg.watch_dir;
            let newly_enabled = !g.cfg.enabled && cfg.enabled;
            if cfg.enabled && (dir_changed || newly_enabled) {
                g.known_existing = seed_existing(&cfg.watch_dir);
                g.pending.clear();
            }
            g.cfg = cfg;
            g.ctx = Some(ctx.clone());
            cvar.notify_all();
        }
    }

    pub fn take_new_events(&self) -> Vec<CapturedReplay> {
        if let Ok(mut g) = self.events.lock() {
            std::mem::take(&mut *g)
        } else {
            Vec::new()
        }
    }
}

impl Drop for ReplayWatcher {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let (lock, cvar) = &*self.state;
        if let Ok(mut g) = lock.lock() {
            g.cfg.enabled = false;
            cvar.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

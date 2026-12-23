use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::models::{
    AnalyzePreset, AudioSettings, ClipItem, CropSettings, EditVersionSlot, EffectsSettings,
    ProjectMeta, SilenceSettings, SubtitleStyle, SubtitleWord, TrailerSettings,
};
use crate::nle_models::{EditorMode, NleSequence};

pub const MAX_BACKUPS: usize = 10;

static PANIC_MIRROR: OnceLock<Mutex<Option<ProjectSnapshot>>> = OnceLock::new();
static BACKUP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn panic_mirror() -> &'static Mutex<Option<ProjectSnapshot>> {
    PANIC_MIRROR.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSnapshot {
    pub version: u32,
    pub saved_at_unix: u64,
    pub reason: String,
    pub project: ProjectMeta,
    pub analyze_preset: AnalyzePreset,
    pub clips: Vec<ClipItem>,
    pub active_clip_idx: Option<usize>,
    pub current_time: f64,
    pub crop: CropSettings,
    pub effects: EffectsSettings,
    pub audio: AudioSettings,
    pub silence: SilenceSettings,
    pub trailer: TrailerSettings,
    pub subtitles: SubtitleStyle,
    pub words: Vec<SubtitleWord>,
    pub waveform_peaks: Vec<f32>,
    pub music_beats: Vec<f64>,
    pub loop_clip: bool,
    pub show_safe_zone: bool,
    #[serde(default)]
    pub version_slots: Vec<EditVersionSlot>,
    #[serde(default)]
    pub active_version_slot: usize,
    #[serde(default)]
    pub editor_mode: EditorMode,
    #[serde(default)]
    pub nle: NleSequence,
}

#[derive(Debug, Clone)]
pub struct BackupEntry {
    pub path: PathBuf,
    pub saved_at_unix: u64,
    pub reason: String,
    pub video_name: String,
    pub clips_count: usize,
}

pub struct RecoveryCheck {
    pub crashed: bool,
    pub snapshot: Option<ProjectSnapshot>,
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn format_relative_age(saved_at_unix: u64) -> String {
    let now = unix_now();
    let diff = now.saturating_sub(saved_at_unix);
    if diff < 5 {
        "только что".to_string()
    } else if diff < 60 {
        format!("{diff}с назад")
    } else if diff < 3600 {
        format!("{}м назад", diff / 60)
    } else if diff < 86400 {
        format!("{}ч назад", diff / 3600)
    } else {
        format!("{}д назад", diff / 86400)
    }
}

pub fn reason_badge(reason: &str) -> &'static str {
    match reason {
        "crash_panic" => "[КРАШ]",
        "autosave" => "[АВТО]",
        "rolling" => "[СНИМОК]",
        "manual" => "[РУЧНОЙ]",
        "exit" => "[ВЫХОД]",
        _ => "[БЭКАП]",
    }
}

pub fn recovery_dir() -> PathBuf {
    let base = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ShortCutStudio")
        .join("recovery");
    let _ = fs::create_dir_all(&base);
    base
}

fn write_atomic_json<T: Serialize>(target: &Path, val: &T) -> Result<PathBuf, String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать папку бэкапов: {e}"))?;
    }
    let json = serde_json::to_vec_pretty(val).map_err(|e| format!("Ошибка сериализации: {e}"))?;
    let tmp = target.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("Ошибка записи tmp-бэкапа: {e}"))?;
        f.write_all(&json).map_err(|e| format!("Ошибка записи JSON: {e}"))?;
        let _ = f.sync_all();
    }
    if fs::rename(&tmp, target).is_err() {
        let _ = fs::remove_file(target);
        fs::rename(&tmp, target).map_err(|e| format!("Ошибка замены файла бэкапа: {e}"))?;
    }
    Ok(target.to_path_buf())
}

pub fn load_snapshot(path: &Path) -> Result<ProjectSnapshot, String> {
    let data = fs::read_to_string(path).map_err(|e| format!("Ошибка чтения бэкапа: {e}"))?;
    serde_json::from_str::<ProjectSnapshot>(&data)
        .map_err(|e| format!("Повреждённый бэкап JSON: {e}"))
}

fn prune_backups(backups_dir: &Path, max_keep: usize) {
    let Ok(entries) = fs::read_dir(backups_dir) else {
        return;
    };
    let mut files: Vec<(u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() || p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let ts = load_snapshot(&p)
            .map(|s| s.saved_at_unix)
            .unwrap_or_else(|_| {
                entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            });
        files.push((ts, p));
    }
    if files.len() <= max_keep {
        return;
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old_p) in files.into_iter().skip(max_keep) {
        let _ = fs::remove_file(old_p);
    }
}

pub fn update_panic_mirror(snapshot: Option<ProjectSnapshot>) {
    if let Ok(mut g) = panic_mirror().lock() {
        *g = snapshot;
    }
}

pub fn install_panic_backup_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let dir = recovery_dir();
        let ts = unix_now();
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic payload".to_string()
        };

        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(dir.join("crash.log")) {
            let _ = writeln!(f, "[{ts}] PANIC at {loc}: {msg}");
        }

        if let Ok(g) = panic_mirror().lock() {
            if let Some(mut snap) = g.clone() {
                snap.saved_at_unix = ts;
                snap.reason = "crash_panic".to_string();
                let _ = write_crash_backup_in(&dir, &snap);
            }
        }

        prev(info);
    }));
}

pub fn mark_session_started_in(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    let content = format!("pid={}\nstarted_at={}\n", std::process::id(), unix_now());
    let _ = fs::write(dir.join("session.lock"), content);
}

pub fn mark_session_started() {
    mark_session_started_in(&recovery_dir());
}

pub fn mark_session_clean_exit_in(dir: &Path) {
    let _ = fs::remove_file(dir.join("session.lock"));
    let _ = fs::remove_file(dir.join("crash_backup.json"));
}

pub fn mark_session_clean_exit() {
    mark_session_clean_exit_in(&recovery_dir());
}

pub fn write_autosave_in(dir: &Path, snap: &ProjectSnapshot) -> Result<PathBuf, String> {
    write_atomic_json(&dir.join("autosave.json"), snap)
}

pub fn write_autosave(snap: &ProjectSnapshot) -> Result<PathBuf, String> {
    write_autosave_in(&recovery_dir(), snap)
}

pub fn write_crash_backup_in(dir: &Path, snap: &ProjectSnapshot) -> Result<PathBuf, String> {
    let main_path = write_atomic_json(&dir.join("crash_backup.json"), snap)?;
    let backups_dir = dir.join("backups");
    let archive_path = backups_dir.join(format!("crash_{}.json", snap.saved_at_unix));
    let _ = write_atomic_json(&archive_path, snap);
    prune_backups(&backups_dir, MAX_BACKUPS);
    Ok(main_path)
}

pub fn write_rolling_backup_in(
    dir: &Path,
    snap: &ProjectSnapshot,
    max_keep: usize,
) -> Result<PathBuf, String> {
    let backups_dir = dir.join("backups");
    let tag = if snap.reason.is_empty() {
        "backup"
    } else {
        snap.reason.as_str()
    };
    let mut target = backups_dir.join(format!("backup_{}_{}.json", snap.saved_at_unix, tag));
    if target.exists() {
        let seq = BACKUP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        target = backups_dir.join(format!("backup_{}_{}_{}.json", snap.saved_at_unix, seq, tag));
    }
    let res = write_atomic_json(&target, snap)?;
    prune_backups(&backups_dir, max_keep);
    Ok(res)
}

pub fn write_rolling_backup(snap: &ProjectSnapshot) -> Result<PathBuf, String> {
    write_rolling_backup_in(&recovery_dir(), snap, MAX_BACKUPS)
}

pub fn check_crash_recovery_in(dir: &Path) -> RecoveryCheck {
    let lock_path = dir.join("session.lock");
    if !lock_path.is_file() {
        return RecoveryCheck {
            crashed: false,
            snapshot: None,
        };
    }

    let crash_p = dir.join("crash_backup.json");
    let auto_p = dir.join("autosave.json");

    let crash_snap = load_snapshot(&crash_p).ok();
    let auto_snap = load_snapshot(&auto_p).ok();

    let chosen = match (crash_snap, auto_snap) {
        (Some(c), Some(a)) => {
            if c.saved_at_unix >= a.saved_at_unix {
                Some(c)
            } else {
                Some(a)
            }
        }
        (Some(c), None) => Some(c),
        (None, Some(a)) => Some(a),
        (None, None) => None,
    };

    if let Some(ref snap) = chosen {
        let backups_dir = dir.join("backups");
        let archive = backups_dir.join(format!("crash_{}.json", unix_now()));
        let _ = write_atomic_json(&archive, snap);
        prune_backups(&backups_dir, MAX_BACKUPS);
    }
    if crash_p.is_file() {
        let _ = fs::remove_file(&crash_p);
    }

    RecoveryCheck {
        crashed: true,
        snapshot: chosen,
    }
}

pub fn check_crash_recovery() -> RecoveryCheck {
    check_crash_recovery_in(&recovery_dir())
}

pub fn list_backups_in(dir: &Path) -> Vec<BackupEntry> {
    let mut out = Vec::new();
    let auto_p = dir.join("autosave.json");
    if let Ok(s) = load_snapshot(&auto_p) {
        out.push(BackupEntry {
            path: auto_p,
            saved_at_unix: s.saved_at_unix,
            reason: s.reason,
            video_name: s.project.filename,
            clips_count: s.clips.len(),
        });
    }

    let backups_dir = dir.join("backups");
    if let Ok(entries) = fs::read_dir(backups_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("json") {
                if let Ok(s) = load_snapshot(&p) {
                    out.push(BackupEntry {
                        path: p,
                        saved_at_unix: s.saved_at_unix,
                        reason: s.reason,
                        video_name: s.project.filename,
                        clips_count: s.clips.len(),
                    });
                }
            }
        }
    }

    out.sort_by(|a, b| b.saved_at_unix.cmp(&a.saved_at_unix));
    out
}

pub fn list_backups() -> Vec<BackupEntry> {
    list_backups_in(&recovery_dir())
}

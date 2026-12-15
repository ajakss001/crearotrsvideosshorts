use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use crate::ffmpeg::{app_base_dir, output_dir};

#[derive(Debug, Clone, Default)]
pub struct StorageStats {
    pub output_bytes: u64,
    pub output_files: usize,
    pub cache_bytes: u64,
    pub cache_files: usize,
    pub projects_bytes: u64,
    pub projects_count: usize,
}

impl StorageStats {
    pub fn total_bytes(&self) -> u64 {
        self.output_bytes + self.cache_bytes + self.projects_bytes
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} ГБ", b / GB)
    } else if b >= MB {
        format!("{:.1} МБ", b / MB)
    } else if b >= KB {
        format!("{:.0} КБ", b / KB)
    } else {
        format!("{bytes} Б")
    }
}

fn dir_size_filtered(dir: &Path, skip_names: &[&str]) -> (usize, u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut files = 0_usize;
    let mut bytes = 0_u64;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if skip_names.contains(&name.as_str()) {
            continue;
        }
        let p = entry.path();
        if p.is_dir() {
            let (cf, cb) = dir_size_filtered(&p, &[]);
            files += cf;
            bytes += cb;
        } else if let Ok(meta) = entry.metadata() {
            files += 1;
            bytes += meta.len();
        }
    }
    (files, bytes)
}

pub fn scan_storage_stats_in(base: &Path, data_root: &Path) -> StorageStats {
    let (out_files, out_bytes) = dir_size_filtered(&base.join("output"), &[".gitkeep"]);
    let (wf, wb) = dir_size_filtered(
        &base.join("work"),
        &["_sfx_library", "_desktop_app_profile", ".gitkeep"],
    );
    let (uf, ub) = dir_size_filtered(&base.join("uploads"), &[".gitkeep"]);

    let proj_dir = data_root.join("MorozovStudio").join("projects");
    let (pf, pb) = dir_size_filtered(&proj_dir, &[]);
    let proj_json_count = fs::read_dir(&proj_dir)
        .map(|it| {
            it.flatten()
                .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
                .count()
        })
        .unwrap_or(0);
    let (_, rb) = dir_size_filtered(&data_root.join("ShortCutStudio").join("recovery"), &[]);

    StorageStats {
        output_bytes: out_bytes,
        output_files: out_files,
        cache_bytes: wb + ub,
        cache_files: wf + uf,
        projects_bytes: pb + rb,
        projects_count: proj_json_count.max(if pf > 0 { 1 } else { 0 }),
    }
}

pub fn scan_storage_stats() -> StorageStats {
    let base = app_base_dir();
    let data = dirs::data_dir().unwrap_or_else(|| base.clone());
    scan_storage_stats_in(&base, &data)
}

fn remove_dir_contents_filtered(dir: &Path, skip_names: &[&str]) -> (usize, u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut removed_files = 0_usize;
    let mut freed_bytes = 0_u64;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if skip_names.contains(&name.as_str()) {
            continue;
        }
        let p = entry.path();
        if p.is_dir() {
            let (cf, cb) = dir_size_filtered(&p, &[]);
            if fs::remove_dir_all(&p).is_ok() {
                removed_files += cf;
                freed_bytes += cb;
            }
        } else if let Ok(meta) = entry.metadata() {
            let len = meta.len();
            if fs::remove_file(&p).is_ok() {
                removed_files += 1;
                freed_bytes += len;
            }
        }
    }
    (removed_files, freed_bytes)
}

pub fn clear_cache_in(base: &Path) -> (usize, u64) {
    let (wf, wb) = remove_dir_contents_filtered(
        &base.join("work"),
        &["_sfx_library", "_desktop_app_profile", ".gitkeep"],
    );
    let (uf, ub) = remove_dir_contents_filtered(&base.join("uploads"), &[".gitkeep"]);
    (wf + uf, wb + ub)
}

pub fn clear_cache() -> (usize, u64) {
    clear_cache_in(&app_base_dir())
}

pub fn clear_exports_in(out_dir: &Path, older_than_days: Option<u64>) -> (usize, u64) {
    let Ok(entries) = fs::read_dir(out_dir) else {
        return (0, 0);
    };
    let now = SystemTime::now();
    let max_age = older_than_days.map(|d| Duration::from_secs(d * 86400));
    let mut removed = 0_usize;
    let mut freed = 0_u64;

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if let Some(limit) = max_age {
            let age = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .unwrap_or(Duration::ZERO);
            if age < limit {
                continue;
            }
        }
        let len = meta.len();
        if fs::remove_file(&p).is_ok() {
            removed += 1;
            freed += len;
        }
    }
    (removed, freed)
}

pub fn clear_exports(older_than_days: Option<u64>) -> (usize, u64) {
    clear_exports_in(&output_dir(), older_than_days)
}

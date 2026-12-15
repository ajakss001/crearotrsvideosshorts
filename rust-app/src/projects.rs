use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::ffmpeg::{background_cmd, find_ffmpeg};
use crate::models::AspectRatio;
use crate::recovery::ProjectSnapshot;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub snapshot: ProjectSnapshot,
}

#[derive(Debug, Clone)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub video_path: String,
    pub video_exists: bool,
    pub aspect_label: String,
    pub clips_count: usize,
    pub duration: f64,
    pub updated_at: u64,
    pub thumb_path: PathBuf,
}

pub fn projects_dir() -> PathBuf {
    let base = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("MorozovStudio")
        .join("projects");
    let _ = fs::create_dir_all(base.join("thumbs"));
    base
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect()
}

pub fn new_project_id(unix_ts: u64) -> String {
    format!("proj_{unix_ts}_{}", std::process::id())
}

pub fn thumb_path_in(dir: &Path, id: &str) -> PathBuf {
    dir.join("thumbs").join(format!("{}.jpg", sanitize_id(id)))
}

pub fn save_project_in(dir: &Path, rec: &ProjectRecord) -> Result<PathBuf, String> {
    fs::create_dir_all(dir.join("thumbs")).map_err(|e| format!("Ошибка папки проектов: {e}"))?;
    let sid = sanitize_id(&rec.id);
    if sid.is_empty() {
        return Err("Пустой ID проекта".to_string());
    }
    let target = dir.join(format!("{sid}.json"));
    let tmp = dir.join(format!("{sid}.json.tmp"));
    let bytes = serde_json::to_vec_pretty(rec).map_err(|e| format!("Ошибка JSON проекта: {e}"))?;
    fs::write(&tmp, bytes).map_err(|e| format!("Ошибка записи проекта: {e}"))?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target).map_err(|e| format!("Ошибка сохранения проекта: {e}"))?;
    }
    Ok(target)
}

pub fn save_project(rec: &ProjectRecord) -> Result<PathBuf, String> {
    save_project_in(&projects_dir(), rec)
}

pub fn load_project_in(dir: &Path, id: &str) -> Result<ProjectRecord, String> {
    let path = dir.join(format!("{}.json", sanitize_id(id)));
    let raw = fs::read_to_string(path).map_err(|e| format!("Проект не найден: {e}"))?;
    serde_json::from_str::<ProjectRecord>(&raw).map_err(|e| format!("Повреждённый проект: {e}"))
}

pub fn load_project(id: &str) -> Result<ProjectRecord, String> {
    load_project_in(&projects_dir(), id)
}

pub fn list_projects_in(dir: &Path) -> Vec<ProjectSummary> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() || p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(rec) = serde_json::from_str::<ProjectRecord>(&raw) else {
            continue;
        };
        let vpath = rec.snapshot.project.path.clone();
        let exists = Path::new(&vpath).is_file();
        let aspect_label = match rec.snapshot.crop.aspect_ratio {
            AspectRatio::Vertical9x16 => "9:16",
            AspectRatio::Horizontal16x9 => "16:9",
            AspectRatio::Square1x1 => "1:1",
            AspectRatio::Cinema239 => "2.39:1",
        }
        .to_string();
        out.push(ProjectSummary {
            id: rec.id.clone(),
            name: rec.name,
            video_path: vpath,
            video_exists: exists,
            aspect_label,
            clips_count: rec.snapshot.clips.len(),
            duration: rec.snapshot.project.duration,
            updated_at: rec.updated_at,
            thumb_path: thumb_path_in(dir, &rec.id),
        });
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    out
}

pub fn list_projects() -> Vec<ProjectSummary> {
    list_projects_in(&projects_dir())
}

pub fn delete_project_in(dir: &Path, id: &str) {
    let sid = sanitize_id(id);
    if sid.is_empty() {
        return;
    }
    let _ = fs::remove_file(dir.join(format!("{sid}.json")));
    let _ = fs::remove_file(thumb_path_in(dir, &sid));
}

pub fn delete_project(id: &str) {
    delete_project_in(&projects_dir(), id);
}

#[allow(dead_code)]
pub fn rename_project_in(dir: &Path, id: &str, new_name: &str) -> Result<(), String> {
    let mut rec = load_project_in(dir, id)?;
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err("Название проекта не может быть пустым".to_string());
    }
    rec.name = trimmed.to_string();
    save_project_in(dir, &rec).map(|_| ())
}

pub fn relink_project_video_in(dir: &Path, id: &str, new_video_path: &str) -> Result<ProjectRecord, String> {
    if !Path::new(new_video_path).is_file() {
        return Err("Указанный видеофайл не существует".to_string());
    }
    let mut rec = load_project_in(dir, id)?;
    rec.snapshot.project.path = new_video_path.to_string();
    if let Some(fname) = Path::new(new_video_path).file_name().map(|s| s.to_string_lossy().to_string()) {
        rec.snapshot.project.filename = fname;
    }
    save_project_in(dir, &rec)?;
    Ok(rec)
}

pub fn relink_project_video(id: &str, new_video_path: &str) -> Result<ProjectRecord, String> {
    relink_project_video_in(&projects_dir(), id, new_video_path)
}

pub fn generate_thumbnail_async(video_path: String, thumb_path: PathBuf, ctx: egui::Context) {
    if thumb_path.is_file() {
        return;
    }
    std::thread::spawn(move || {
        let Ok(ffmpeg) = find_ffmpeg() else {
            return;
        };
        if let Some(parent) = thumb_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut cmd = Command::new(ffmpeg);
        background_cmd(&mut cmd);
        cmd.args([
            "-y",
            "-nostdin",
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-ss",
            "0.5",
            "-i",
            &video_path,
            "-frames:v",
            "1",
            "-vf",
            "scale=320:180:force_original_aspect_ratio=decrease",
            "-q:v",
            "6",
            &thumb_path.to_string_lossy(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if cmd.status().map(|s| s.success()).unwrap_or(false) {
            ctx.request_repaint();
        }
    });
}

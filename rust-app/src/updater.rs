use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::ffmpeg::{app_base_dir, no_window};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_API_LATEST: &str =
    "https://api.github.com/repos/ajakss001/crearotrsvideosshorts/releases/latest";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub notes: String,
    pub download_url: String,
    pub expected_sha256: Option<String>,
    pub is_newer: bool,
}

#[derive(Debug, Clone)]
pub struct UpdateProgress {
    pub checking: bool,
    pub downloading: bool,
    pub downloaded_bytes: u64,
    pub info: Option<UpdateInfo>,
    pub status_msg: String,
    pub ready_to_restart: bool,
    pub error: Option<String>,
}

impl Default for UpdateProgress {
    fn default() -> Self {
        Self {
            checking: false,
            downloading: false,
            downloaded_bytes: 0,
            info: None,
            status_msg: format!("Текущая версия: v{APP_VERSION}"),
            ready_to_restart: false,
            error: None,
        }
    }
}

fn parse_semver_tuple(v: &str) -> (u32, u32, u32) {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.').map(|p| {
        p.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn compare_semver(current: &str, latest: &str) -> bool {
    parse_semver_tuple(latest) > parse_semver_tuple(current)
}

fn extract_sha256_from_notes(notes: &str) -> Option<String> {
    for tok in notes.split_whitespace() {
        let t = tok.trim_matches(|c: char| !c.is_ascii_hexdigit());
        if t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(t.to_ascii_lowercase());
        }
    }
    None
}

pub fn check_for_updates_async(state: Arc<Mutex<UpdateProgress>>, ctx: egui::Context) {
    if let Ok(mut s) = state.lock() {
        if s.checking || s.downloading {
            return;
        }
        s.checking = true;
        s.error = None;
        s.status_msg = "Проверка обновлений...".to_string();
    }
    ctx.request_repaint();

    std::thread::spawn(move || {
        let mut cmd = Command::new("curl.exe");
        no_window(&mut cmd);
        cmd.args([
            "-sSLf",
            "--connect-timeout",
            "8",
            "-H",
            "User-Agent: MorozovStudio/2.1",
            GITHUB_API_LATEST,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

        let result: Result<Option<UpdateInfo>, String> = match cmd.output() {
            Ok(out) if out.status.success() => {
                match serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    Ok(json) => {
                        let tag = json["tag_name"].as_str().unwrap_or("").trim().to_string();
                        if tag.is_empty() {
                            Ok(None)
                        } else {
                            let notes = json["body"].as_str().unwrap_or("").to_string();
                            let sha = extract_sha256_from_notes(&notes);
                            let mut dl_url = String::new();
                            if let Some(assets) = json["assets"].as_array() {
                                for a in assets {
                                    let nm = a["name"].as_str().unwrap_or("").to_ascii_lowercase();
                                    if nm.contains("morozov") && nm.ends_with(".exe") {
                                        dl_url = a["browser_download_url"]
                                            .as_str()
                                            .unwrap_or("")
                                            .to_string();
                                        break;
                                    }
                                }
                                if dl_url.is_empty() {
                                    for a in assets {
                                        let nm =
                                            a["name"].as_str().unwrap_or("").to_ascii_lowercase();
                                        if nm.ends_with(".exe") {
                                            dl_url = a["browser_download_url"]
                                                .as_str()
                                                .unwrap_or("")
                                                .to_string();
                                            break;
                                        }
                                    }
                                }
                            }
                            let is_newer = compare_semver(APP_VERSION, &tag) && !dl_url.is_empty();
                            Ok(Some(UpdateInfo {
                                latest_version: tag,
                                notes,
                                download_url: dl_url,
                                expected_sha256: sha,
                                is_newer,
                            }))
                        }
                    }
                    Err(_) => Err("Не удалось разобрать ответ сервера обновлений".to_string()),
                }
            }
            Ok(_) => Ok(None), // Offline or no published GitHub Release yet
            Err(e) => Err(format!("Ошибка запуска curl.exe: {e}")),
        };

        if let Ok(mut s) = state.lock() {
            s.checking = false;
            match result {
                Ok(Some(info)) => {
                    if info.is_newer {
                        s.status_msg = format!("Доступна новая версия {}", info.latest_version);
                    } else {
                        s.status_msg = format!("Установлена актуальная версия v{APP_VERSION}");
                    }
                    s.info = Some(info);
                }
                Ok(None) => {
                    s.status_msg = format!("Установлена актуальная версия v{APP_VERSION}");
                }
                Err(err) => {
                    s.error = Some(err.clone());
                    s.status_msg = err;
                }
            }
        }
        ctx.request_repaint();
    });
}

pub fn download_and_apply_update_async(
    url: String,
    expected_sha256: Option<String>,
    state: Arc<Mutex<UpdateProgress>>,
    ctx: egui::Context,
) {
    if let Ok(mut s) = state.lock() {
        if s.downloading {
            return;
        }
        s.downloading = true;
        s.downloaded_bytes = 0;
        s.error = None;
        s.status_msg = "Скачивание обновления...".to_string();
    }
    ctx.request_repaint();

    std::thread::spawn(move || {
        let cur_exe = std::env::current_exe()
            .unwrap_or_else(|_| app_base_dir().join("Morozov Studio.exe"));
        let new_exe = cur_exe.with_extension("new.exe");
        let _ = fs::remove_file(&new_exe);

        let mut cmd = Command::new("curl.exe");
        no_window(&mut cmd);
        cmd.args([
            "-sSLf",
            "-o",
            &new_exe.to_string_lossy(),
            &url,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if let Ok(mut s) = state.lock() {
                    s.downloading = false;
                    s.error = Some(format!("Ошибка скачивания: {e}"));
                }
                ctx.request_repaint();
                return;
            }
        };

        let status = loop {
            if let Ok(meta) = fs::metadata(&new_exe) {
                if let Ok(mut s) = state.lock() {
                    s.downloaded_bytes = meta.len();
                    s.status_msg = format!(
                        "Скачивание: {:.1} МБ...",
                        meta.len() as f64 / (1024.0 * 1024.0)
                    );
                }
                ctx.request_repaint();
            }
            match child.try_wait() {
                Ok(Some(st)) => break Ok(st),
                Ok(None) => std::thread::sleep(Duration::from_millis(180)),
                Err(e) => break Err(e.to_string()),
            }
        };

        let apply_res: Result<PathBuf, String> = (|| {
            let st = status?;
            if !st.success() {
                return Err("Сервер не отдал файл обновления".to_string());
            }
            let bytes = fs::read(&new_exe).map_err(|e| format!("Ошибка чтения файла: {e}"))?;
            if bytes.len() < 1_000_000 || !bytes.starts_with(b"MZ") {
                let _ = fs::remove_file(&new_exe);
                return Err("Скачанный файл не является корректным Windows EXE".to_string());
            }
            if let Some(ref exp_hash) = expected_sha256 {
                let digest = Sha256::digest(&bytes);
                let got_hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
                if got_hex != *exp_hash {
                    let _ = fs::remove_file(&new_exe);
                    return Err("Не совпала SHA-256 контрольная сумма обновления".to_string());
                }
            }
            Ok(new_exe.clone())
        })();

        match apply_res {
            Ok(verified_new) => {
                let batch_cmd = format!(
                    "timeout /t 1 /nobreak >nul & move /y \"{}\" \"{}\" >nul & start \"\" \"{}\"",
                    verified_new.to_string_lossy(),
                    cur_exe.to_string_lossy(),
                    cur_exe.to_string_lossy()
                );
                let mut repl = Command::new("cmd.exe");
                no_window(&mut repl);
                let _ = repl.args(["/c", &batch_cmd]).spawn();
                if let Ok(mut s) = state.lock() {
                    s.downloading = false;
                    s.status_msg = "Обновление установлено! Перезапуск...".to_string();
                    s.ready_to_restart = true;
                }
            }
            Err(err) => {
                if let Ok(mut s) = state.lock() {
                    s.downloading = false;
                    s.error = Some(err.clone());
                    s.status_msg = err;
                }
            }
        }
        ctx.request_repaint();
    });
}

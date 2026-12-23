#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use egui::{
    Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect,
    Response, RichText, Rounding, Sense, Stroke, TextStyle, Vec2,
};

const APP_NAME: &str = "Morozov Studio";
const APP_VERSION: &str = "4.0.0";
const PUBLISHER: &str = "Morozov Studio";
const SFX_MAGIC: &[u8; 8] = b"MRZSFX01";
const SFX_FOOTER_LEN: u64 = 24;
const UNINSTALL_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\MorozovStudio";

const ICON_BYTES: &[u8] = include_bytes!("../../../frontend/favicon.ico");

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

// Morozov Studio Pro Dark Surface Tokens
const BG_STAGE: Color32 = Color32::from_rgb(10, 10, 12);
const BG_PANEL: Color32 = Color32::from_rgb(20, 20, 24);
const BG_CARD: Color32 = Color32::from_rgb(26, 26, 32);
const BG_INPUT: Color32 = Color32::from_rgb(28, 28, 34);
const BG_GHOST_HOVER: Color32 = Color32::from_rgb(36, 36, 44);
const BG_ACTIVE_TILE: Color32 = Color32::from_rgb(46, 46, 56);
const ACCENT: Color32 = Color32::from_rgb(10, 132, 255);
const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(16, 16, 16, 16);
const BORDER_DIVIDER: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(245, 245, 247);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(174, 174, 178);
const TEXT_MUTED: Color32 = Color32::from_rgb(142, 142, 147);
const STATUS_GREEN: Color32 = Color32::from_rgb(48, 209, 88);
const STATUS_AMBER: Color32 = Color32::from_rgb(255, 159, 10);
const STATUS_RED: Color32 = Color32::from_rgb(255, 69, 58);

fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

struct SubFile {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl SubFile {
    fn new(mut file: File, start: u64, len: u64) -> io::Result<Self> {
        file.seek(SeekFrom::Start(start))?;
        Ok(Self {
            file,
            start,
            len,
            pos: 0,
        })
    }
}

impl Read for SubFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let rem = (self.len - self.pos) as usize;
        let max_read = buf.len().min(rem);
        let n = self.file.read(&mut buf[..max_read])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SubFile {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let next: i128 = match style {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(off) => self.len as i128 + off as i128,
            SeekFrom::Current(off) => self.pos as i128 + off as i128,
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek before start of payload",
            ));
        }
        let clamped = (next as u64).min(self.len);
        self.file.seek(SeekFrom::Start(self.start + clamped))?;
        self.pos = clamped;
        Ok(self.pos)
    }
}

fn read_sfx_footer(path: &Path) -> Result<Option<(u64, u64)>, String> {
    let mut f = File::open(path).map_err(|e| format!("Не удалось открыть файл установщика: {e}"))?;
    let file_len = f
        .metadata()
        .map_err(|e| format!("Не удалось прочитать размер файла: {e}"))?
        .len();
    if file_len < SFX_FOOTER_LEN {
        return Ok(None);
    }
    f.seek(SeekFrom::Start(file_len - SFX_FOOTER_LEN))
        .map_err(|e| format!("Ошибка чтения заголовка SFX: {e}"))?;
    let mut footer = [0u8; 24];
    f.read_exact(&mut footer)
        .map_err(|e| format!("Ошибка чтения хвоста SFX: {e}"))?;

    if &footer[16..24] != SFX_MAGIC {
        return Ok(None);
    }

    let offset = u64::from_le_bytes(footer[0..8].try_into().unwrap());
    let len = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    let expected_total = offset
        .checked_add(len)
        .and_then(|v| v.checked_add(SFX_FOOTER_LEN));
    if expected_total != Some(file_len) || len == 0 {
        return Err("Пакет установщика повреждён (неверная контрольная длина)".to_string());
    }
    Ok(Some((offset, len)))
}

fn inspect_payload_uncompressed_bytes(
    exe_path: &Path,
    offset: u64,
    len: u64,
) -> Result<u64, String> {
    let f = File::open(exe_path).map_err(|e| format!("Не удалось открыть {exe_path:?}: {e}"))?;
    let sub = SubFile::new(f, offset, len).map_err(|e| format!("Ошибка SFX смещения: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(sub).map_err(|e| format!("Ошибка чтения архива установщика: {e}"))?;
    let mut total = 0_u64;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            total = total.saturating_add(entry.size());
        }
    }
    Ok(total)
}

#[derive(Clone, Debug)]
struct InstallOptions {
    install_dir: PathBuf,
    create_desktop_shortcut: bool,
    create_start_menu: bool,
    add_ffmpeg_to_path: bool,
    register_windows_uninstall: bool,
}

#[derive(Clone, Debug, Default)]
struct InstallProgress {
    stage: String,
    current_file: String,
    extracted_bytes: u64,
    total_bytes: u64,
}

#[derive(Clone, Debug)]
struct InstallResult {
    install_dir: PathBuf,
    app_exe: PathBuf,
    extracted_files: usize,
    total_bytes: u64,
}

fn update_progress(
    progress: Option<&Arc<Mutex<InstallProgress>>>,
    ctx: Option<&egui::Context>,
    stage: &str,
    current_file: &str,
    extracted: u64,
    total: u64,
) {
    if let Some(p) = progress {
        if let Ok(mut g) = p.lock() {
            g.stage = stage.to_string();
            g.current_file = current_file.to_string();
            g.extracted_bytes = extracted;
            g.total_bytes = total;
        }
    }
    if let Some(c) = ctx {
        c.request_repaint();
    }
}

fn stop_running_app() {
    let mut cmd = Command::new("taskkill");
    no_window(&mut cmd);
    cmd.args(["/F", "/IM", "Morozov Studio.exe"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = cmd.status();
}

fn ps_escape_single(s: &str) -> String {
    s.replace('\'', "''")
}

fn create_windows_shortcut(
    lnk_path: &Path,
    target_path: &Path,
    working_dir: &Path,
    icon_path: &Path,
    args: &str,
    description: &str,
) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать папку ярлыка: {e}"))?;
    }
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $s = $ws.CreateShortcut('{}'); \
         $s.TargetPath = '{}'; \
         $s.WorkingDirectory = '{}'; \
         $s.IconLocation = '{},0'; \
         $s.Arguments = '{}'; \
         $s.Description = '{}'; \
         $s.Save()",
        ps_escape_single(&lnk_path.to_string_lossy()),
        ps_escape_single(&target_path.to_string_lossy()),
        ps_escape_single(&working_dir.to_string_lossy()),
        ps_escape_single(&icon_path.to_string_lossy()),
        ps_escape_single(args),
        ps_escape_single(description),
    );
    let mut cmd = Command::new("powershell");
    no_window(&mut cmd);
    let st = cmd
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Ошибка создания ярлыка: {e}"))?;
    if !st.status.success() {
        let err = String::from_utf8_lossy(&st.stderr);
        return Err(format!("PowerShell не смог создать ярлык: {err}"));
    }
    Ok(())
}

fn add_dir_to_user_path(dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    let script = format!(
        "$t = '{}'; \
         $cur = [Environment]::GetEnvironmentVariable('Path', 'User'); \
         if (-not $cur) {{ $cur = '' }}; \
         $parts = $cur -split ';' | Where-Object {{ $_ -ne '' }}; \
         if ($parts -notcontains $t) {{ \
             [Environment]::SetEnvironmentVariable('Path', (($parts + $t) -join ';'), 'User') \
         }}",
        ps_escape_single(&dir.to_string_lossy())
    );
    let mut cmd = Command::new("powershell");
    no_window(&mut cmd);
    let _ = cmd
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn register_uninstall_entry(install_dir: &Path, total_bytes: u64) {
    let app_exe = install_dir.join("Morozov Studio.exe");
    let uninst_exe = install_dir.join("Uninstall.exe");
    let est_kb = ((total_bytes / 1024).max(1024)) as u32;
    let uninstall_cmd = format!("\"{}\" --uninstall", uninst_exe.to_string_lossy());
    let est_str = est_kb.to_string();

    let entries: [(&str, &str, &str); 9] = [
        ("DisplayName", "REG_SZ", "Morozov Studio"),
        ("DisplayVersion", "REG_SZ", APP_VERSION),
        ("Publisher", "REG_SZ", PUBLISHER),
        ("InstallLocation", "REG_SZ", &install_dir.to_string_lossy()),
        ("DisplayIcon", "REG_SZ", &app_exe.to_string_lossy()),
        ("UninstallString", "REG_SZ", &uninstall_cmd),
        ("EstimatedSize", "REG_DWORD", &est_str),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ];
    for (name, ty, val) in entries {
        let mut cmd = Command::new("reg");
        no_window(&mut cmd);
        let _ = cmd
            .args([
                "add",
                UNINSTALL_REG_KEY,
                "/v",
                name,
                "/t",
                ty,
                "/d",
                val,
                "/f",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn run_install(
    source_exe: &Path,
    opts: &InstallOptions,
    progress: Option<&Arc<Mutex<InstallProgress>>>,
    ctx: Option<&egui::Context>,
) -> Result<InstallResult, String> {
    let (offset, len) = read_sfx_footer(source_exe)?
        .ok_or_else(|| "В этом exe нет встроенного пакета установки. Соберите полный установщик через installer/build_setup.ps1.".to_string())?;

    update_progress(progress, ctx, "Подготовка папки установки...", "", 0, 1);
    stop_running_app();

    fs::create_dir_all(&opts.install_dir)
        .map_err(|e| format!("Нет прав для создания папки {}: {e}", opts.install_dir.display()))?;
    let _ = fs::create_dir_all(opts.install_dir.join("output"));

    let f = File::open(source_exe)
        .map_err(|e| format!("Не удалось открыть источник установки: {e}"))?;
    let sub = SubFile::new(f, offset, len).map_err(|e| format!("Ошибка SFX потока: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(sub).map_err(|e| format!("Ошибка распаковки архива: {e}"))?;

    let mut total_bytes = 0_u64;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            total_bytes = total_bytes.saturating_add(entry.size());
        }
    }
    if total_bytes == 0 {
        total_bytes = 1;
    }

    let mut extracted_bytes = 0_u64;
    let mut extracted_files = 0_usize;
    let mut buf = vec![0_u8; 256 * 1024];

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Ошибка чтения файла #{i}: {e}"))?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = opts.install_dir.join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Ошибка создания директории {}: {e}", out_path.display()))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Ошибка создания папки {}: {e}", parent.display()))?;
        }

        let name_str = rel_path.to_string_lossy().replace('\\', "/");
        let stage_label = if name_str.contains("ffmpeg") || name_str.contains("ffprobe") {
            "Установка встроенного FFmpeg (100% офлайн)..."
        } else {
            "Распаковка файлов Morozov Studio..."
        };
        update_progress(progress, ctx, stage_label, &name_str, extracted_bytes, total_bytes);

        let out_file = File::create(&out_path)
            .map_err(|e| format!("Не удалось записать {}: {e} (возможно файл запущен)", out_path.display()))?;
        let mut writer = BufWriter::with_capacity(256 * 1024, out_file);
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("Ошибка чтения из архива ({name_str}): {e}"))?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buf[..n])
                .map_err(|e| format!("Ошибка записи на диск ({name_str}): {e}"))?;
            extracted_bytes = extracted_bytes.saturating_add(n as u64);
            update_progress(progress, ctx, stage_label, &name_str, extracted_bytes, total_bytes);
        }
        writer
            .flush()
            .map_err(|e| format!("Ошибка финализации файла {name_str}: {e}"))?;
        extracted_files += 1;
    }

    // Write clean Uninstall.exe (stub only: bytes 0..offset)
    update_progress(
        progress,
        ctx,
        "Создание деинсталлятора и ярлыков...",
        "Uninstall.exe",
        total_bytes,
        total_bytes,
    );
    let uninst_path = opts.install_dir.join("Uninstall.exe");
    let mut src_stub = File::open(source_exe)
        .map_err(|e| format!("Не удалось открыть источник деинсталлятора: {e}"))?;
    let dst_uninst = File::create(&uninst_path)
        .map_err(|e| format!("Не удалось создать Uninstall.exe: {e}"))?;
    let mut uninst_writer = BufWriter::with_capacity(256 * 1024, dst_uninst);
    let mut rem_stub = offset;
    while rem_stub > 0 {
        let want = (rem_stub as usize).min(buf.len());
        let n = src_stub
            .read(&mut buf[..want])
            .map_err(|e| format!("Ошибка чтения stub деинсталлятора: {e}"))?;
        if n == 0 {
            break;
        }
        uninst_writer
            .write_all(&buf[..n])
            .map_err(|e| format!("Ошибка записи Uninstall.exe: {e}"))?;
        rem_stub -= n as u64;
    }
    uninst_writer
        .flush()
        .map_err(|e| format!("Ошибка финализации Uninstall.exe: {e}"))?;

    let app_exe = opts.install_dir.join("Morozov Studio.exe");
    let icon_ico = opts.install_dir.join("frontend").join("favicon.ico");
    let icon_ref = if icon_ico.is_file() { &icon_ico } else { &app_exe };

    if opts.create_desktop_shortcut {
        if let Some(desk) = dirs::desktop_dir() {
            let lnk = desk.join("Morozov Studio.lnk");
            let _ = create_windows_shortcut(
                &lnk,
                &app_exe,
                &opts.install_dir,
                icon_ref,
                "",
                "Morozov Studio — Pro Video Editor",
            );
        }
    }

    if opts.create_start_menu {
        if let Some(roaming) = dirs::config_dir() {
            let sm_dir = roaming
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join(APP_NAME);
            let _ = create_windows_shortcut(
                &sm_dir.join("Morozov Studio.lnk"),
                &app_exe,
                &opts.install_dir,
                icon_ref,
                "",
                "Morozov Studio — Pro Video Editor",
            );
            let _ = create_windows_shortcut(
                &sm_dir.join("Удалить Morozov Studio.lnk"),
                &uninst_path,
                &opts.install_dir,
                &uninst_path,
                "--uninstall",
                "Удалить Morozov Studio",
            );
        }
    }

    if opts.add_ffmpeg_to_path {
        add_dir_to_user_path(&opts.install_dir.join("bin").join("ffmpeg"));
    }

    if opts.register_windows_uninstall {
        register_uninstall_entry(&opts.install_dir, total_bytes);
    }

    Ok(InstallResult {
        install_dir: opts.install_dir.clone(),
        app_exe,
        extracted_files,
        total_bytes,
    })
}

fn run_uninstall(install_dir: &Path, remove_user_data: bool) -> Result<(), String> {
    stop_running_app();

    if let Some(desk) = dirs::desktop_dir() {
        let _ = fs::remove_file(desk.join("Morozov Studio.lnk"));
    }
    if let Some(roaming) = dirs::config_dir() {
        let sm_dir = roaming
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(APP_NAME);
        let _ = fs::remove_dir_all(sm_dir);
    }

    let mut reg = Command::new("reg");
    no_window(&mut reg);
    let _ = reg
        .args(["delete", UNINSTALL_REG_KEY, "/f"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let _ = fs::remove_file(install_dir.join("Morozov Studio.exe"));
    let _ = fs::remove_dir_all(install_dir.join("bin"));
    let _ = fs::remove_dir_all(install_dir.join("frontend"));
    let _ = fs::remove_dir_all(install_dir.join("work"));

    if remove_user_data {
        if let Some(roaming) = dirs::data_dir() {
            let _ = fs::remove_dir_all(roaming.join("ShortCutStudio"));
            let _ = fs::remove_dir_all(roaming.join("MorozovStudio"));
        }
    }

    let uninst = install_dir.join("Uninstall.exe");
    let cur = std::env::current_exe().unwrap_or_default();
    if uninst.is_file() && cur == uninst {
        let u_s = uninst.to_string_lossy().to_string();
        let d_s = install_dir.to_string_lossy().to_string();
        let mut cmd = Command::new("cmd.exe");
        no_window(&mut cmd);
        let _ = cmd
            .args([
                "/c",
                "ping",
                "-n",
                "3",
                "127.0.0.1",
                ">nul",
                "&",
                "del",
                "/f",
                "/q",
                &u_s,
                "&",
                "rmdir",
                &d_s,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    } else if uninst.is_file() {
        let _ = fs::remove_file(&uninst);
    }

    Ok(())
}

fn default_install_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join(APP_NAME)
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} МБ", bytes as f64 / (1024.0 * 1024.0))
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| -> u8 {
        (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

fn ui_ghost_btn(ui: &mut egui::Ui, text: &str) -> Response {
    let font = FontId::new(12.5, FontFamily::Proportional);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), TEXT_SECONDARY));
    let w = (galley.size().x + 26.0).max(86.0);
    let h = 34.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hover_t = ui.ctx().animate_bool_responsive(resp.id, resp.hovered());
    let pressed = resp.is_pointer_button_down_on();
    let p = ui.painter_at(rect);

    let (fill, stroke) = if pressed {
        (BG_ACTIVE_TILE, Stroke::new(1.0_f32, BORDER_DIVIDER))
    } else {
        (
            lerp_color(BG_INPUT, BG_GHOST_HOVER, hover_t),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 + 24.0 * hover_t) as u8),
            ),
        )
    };
    p.rect_filled(rect, Rounding::same(7.0), fill);
    p.rect_stroke(rect, Rounding::same(7.0), stroke);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn ui_primary_btn(ui: &mut egui::Ui, text: &str, color: Color32, enabled: bool) -> Response {
    let font = FontId::new(13.0, FontFamily::Proportional);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE));
    let w = (galley.size().x + 36.0).max(128.0);
    let h = 36.0_f32;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, h),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let hover_t = if enabled {
        ui.ctx().animate_bool_responsive(resp.id, resp.hovered())
    } else {
        0.0
    };
    let pressed = enabled && resp.is_pointer_button_down_on();
    let p = ui.painter_at(rect);

    let fill = if !enabled {
        BG_ACTIVE_TILE
    } else if pressed {
        lerp_color(color, Color32::BLACK, 0.2)
    } else {
        lerp_color(color, Color32::WHITE, 0.16 * hover_t)
    };
    p.rect_filled(rect, Rounding::same(7.0), fill);
    if enabled && hover_t > 0.02 {
        p.rect_stroke(
            rect,
            Rounding::same(7.0),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, (52.0 * hover_t) as u8)),
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        if enabled { Color32::WHITE } else { TEXT_MUTED },
    );
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn setup_fonts_and_theme(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for p in [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
    ] {
        if let Ok(bytes) = fs::read(p) {
            fonts.font_data.insert("pro_ui".to_owned(), FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "pro_ui".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_STAGE;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.widgets.inactive.bg_fill = BG_INPUT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(6.0);
    visuals.widgets.hovered.bg_fill = BG_GHOST_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_DIVIDER);
    visuals.selection.bg_fill = ACCENT;
    style.visuals = visuals;
    ctx.set_style(style);
}

#[derive(Clone, PartialEq, Eq)]
enum WizardPage {
    Configure,
    Installing,
    Done(PathBuf),
    Error(String),
    UninstallConfirm,
    UninstallDone,
}

struct SetupApp {
    source_exe: PathBuf,
    payload_info: Result<Option<(u64, u64)>, String>,
    estimated_disk_bytes: u64,
    page: WizardPage,
    install_dir_text: String,
    create_desktop_shortcut: bool,
    create_start_menu: bool,
    add_ffmpeg_to_path: bool,
    launch_after_finish: bool,
    remove_user_data: bool,
    progress: Arc<Mutex<InstallProgress>>,
    worker_result: Arc<Mutex<Option<Result<InstallResult, String>>>>,
}

impl SetupApp {
    fn new(cc: &eframe::CreationContext<'_>, uninstall_mode: bool) -> Self {
        setup_fonts_and_theme(&cc.egui_ctx);
        let source_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("setup.exe"));
        let payload_info = read_sfx_footer(&source_exe);
        let estimated_disk_bytes = match &payload_info {
            Ok(Some((off, len))) => inspect_payload_uncompressed_bytes(&source_exe, *off, *len).unwrap_or(480 * 1024 * 1024),
            _ => 480 * 1024 * 1024,
        };
        let default_dir = if uninstall_mode {
            source_exe
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(default_install_dir)
        } else {
            default_install_dir()
        };

        Self {
            source_exe,
            payload_info,
            estimated_disk_bytes,
            page: if uninstall_mode {
                WizardPage::UninstallConfirm
            } else {
                WizardPage::Configure
            },
            install_dir_text: default_dir.to_string_lossy().to_string(),
            create_desktop_shortcut: true,
            create_start_menu: true,
            add_ffmpeg_to_path: true,
            launch_after_finish: true,
            remove_user_data: false,
            progress: Arc::new(Mutex::new(InstallProgress::default())),
            worker_result: Arc::new(Mutex::new(None)),
        }
    }

    fn begin_install(&mut self, ctx: &egui::Context) {
        let dir = PathBuf::from(self.install_dir_text.trim());
        if self.install_dir_text.trim().is_empty() {
            self.page = WizardPage::Error("Укажите папку установки.".to_string());
            return;
        }
        let opts = InstallOptions {
            install_dir: dir,
            create_desktop_shortcut: self.create_desktop_shortcut,
            create_start_menu: self.create_start_menu,
            add_ffmpeg_to_path: self.add_ffmpeg_to_path,
            register_windows_uninstall: true,
        };
        self.page = WizardPage::Installing;
        if let Ok(mut g) = self.worker_result.lock() {
            *g = None;
        }
        let src = self.source_exe.clone();
        let prog = Arc::clone(&self.progress);
        let res_slot = Arc::clone(&self.worker_result);
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            let res = run_install(&src, &opts, Some(&prog), Some(&ctx_c));
            if let Ok(mut g) = res_slot.lock() {
                *g = Some(res);
            }
            ctx_c.request_repaint();
        });
    }
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.page == WizardPage::Installing {
            if let Some(res) = self.worker_result.lock().ok().and_then(|mut g| g.take()) {
                match res {
                    Ok(ok) => self.page = WizardPage::Done(ok.app_exe),
                    Err(e) => self.page = WizardPage::Error(e),
                }
            }
        }

        // Top Branding Header
        egui::TopBottomPanel::top("setup_header")
            .exact_height(74.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(Margin::symmetric(24.0, 16.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_DIVIDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (mr, _) = ui.allocate_exact_size(Vec2::new(38.0, 38.0), Sense::hover());
                    let mp = ui.painter_at(mr);
                    mp.rect_filled(mr, Rounding::same(9.0), ACCENT);
                    mp.text(
                        mr.center(),
                        Align2::CENTER_CENTER,
                        "M",
                        FontId::new(20.0, FontFamily::Proportional),
                        Color32::WHITE,
                    );
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        let subtitle = match self.page {
                            WizardPage::UninstallConfirm | WizardPage::UninstallDone => {
                                format!("Удаление программы  •  v{APP_VERSION}")
                            }
                            _ => format!("Мастер установки для Windows  •  v{APP_VERSION}"),
                        };
                        ui.label(RichText::new("Morozov Studio").strong().size(17.0).color(TEXT_PRIMARY));
                        ui.label(RichText::new(subtitle).size(12.0).color(TEXT_MUTED));
                    });
                });
            });

        // Bottom CTA Bar
        let mut launch_exe_now: Option<PathBuf> = None;
        let mut close_now = false;
        let mut start_install_now = false;

        egui::TopBottomPanel::bottom("setup_footer")
            .exact_height(64.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .inner_margin(Margin::symmetric(24.0, 14.0))
                    .stroke(Stroke::new(1.0_f32, BORDER_DIVIDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("100% офлайн  •  FFmpeg включён")
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match &self.page {
                            WizardPage::Configure => {
                                let has_payload = matches!(&self.payload_info, Ok(Some(_)));
                                if ui_primary_btn(ui, "Установить", ACCENT, has_payload).clicked() {
                                    start_install_now = true;
                                }
                                ui.add_space(8.0);
                                if ui_ghost_btn(ui, "Отмена").clicked() {
                                    close_now = true;
                                }
                            }
                            WizardPage::Installing => {
                                ui_primary_btn(ui, "Установка...", ACCENT, false);
                            }
                            WizardPage::Done(app_exe) => {
                                let p = app_exe.clone();
                                if ui_primary_btn(ui, "Готово", ACCENT, true).clicked() {
                                    if self.launch_after_finish {
                                        launch_exe_now = Some(p);
                                    }
                                    close_now = true;
                                }
                            }
                            WizardPage::Error(_) => {
                                if ui_primary_btn(ui, "Повторить", ACCENT, true).clicked() {
                                    self.page = WizardPage::Configure;
                                }
                                ui.add_space(8.0);
                                if ui_ghost_btn(ui, "Закрыть").clicked() {
                                    close_now = true;
                                }
                            }
                            WizardPage::UninstallConfirm => {
                                if ui_primary_btn(ui, "Удалить", STATUS_RED, true).clicked() {
                                    let dir = PathBuf::from(&self.install_dir_text);
                                    let _ = run_uninstall(&dir, self.remove_user_data);
                                    self.page = WizardPage::UninstallDone;
                                }
                                ui.add_space(8.0);
                                if ui_ghost_btn(ui, "Отмена").clicked() {
                                    close_now = true;
                                }
                            }
                            WizardPage::UninstallDone => {
                                if ui_primary_btn(ui, "Закрыть", ACCENT, true).clicked() {
                                    close_now = true;
                                }
                            }
                        }
                    });
                });
            });

        if start_install_now {
            self.begin_install(ctx);
        }

        // Main Content Body
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_STAGE).inner_margin(Margin::same(24.0)))
            .show(ctx, |ui| match &self.page {
                WizardPage::Configure => {
                    if let Err(err) = &self.payload_info {
                        ui.label(RichText::new(err).color(STATUS_RED));
                        ui.add_space(8.0);
                    } else if matches!(&self.payload_info, Ok(None)) {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(40, 30, 18))
                            .stroke(Stroke::new(1.0_f32, STATUS_AMBER))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(Margin::same(12.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Заглушка установщика без встроенного пакета. Для сборки 1-файлового инсталлятора запустите build_installer.bat.")
                                        .size(12.0)
                                        .color(Color32::from_rgb(255, 224, 150)),
                                );
                            });
                        ui.add_space(10.0);
                    }

                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("ЧТО БУДЕТ УСТАНОВЛЕНО").size(11.0).strong().color(TEXT_MUTED));
                            ui.add_space(6.0);
                            ui.label(RichText::new("• Нативный видеоредактор Morozov Studio (60 FPS, Pro UI, 4K + AI-нарезка)").size(12.5).color(TEXT_PRIMARY));
                            ui.label(RichText::new("• Встроенные FFmpeg и FFprobe (скачивать отдельно не нужно)").size(12.5).color(TEXT_PRIMARY));
                            ui.label(
                                RichText::new(format!(
                                    "• Требуется места на диске: ~{}",
                                    format_mb(self.estimated_disk_bytes)
                                ))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                            );
                        });

                    ui.add_space(12.0);
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("ПАПКА УСТАНОВКИ").size(11.0).strong().color(TEXT_MUTED));
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 102.0).max(200.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.install_dir_text)
                                        .desired_width(w),
                                );
                                if ui_ghost_btn(ui, "Обзор...").clicked() {
                                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                        let chosen = if p.file_name().and_then(|n| n.to_str()) == Some(APP_NAME) {
                                            p
                                        } else {
                                            p.join(APP_NAME)
                                        };
                                        self.install_dir_text = chosen.to_string_lossy().to_string();
                                    }
                                }
                            });
                            ui.add_space(8.0);
                            ui.checkbox(&mut self.create_desktop_shortcut, "Создать ярлык на Рабочем столе");
                            ui.checkbox(&mut self.create_start_menu, "Добавить в меню «Пуск»");
                            ui.checkbox(&mut self.add_ffmpeg_to_path, "Зарегистрировать встроенный FFmpeg в PATH");
                        });
                }
                WizardPage::Installing => {
                    let st = self.progress.lock().map(|g| g.clone()).unwrap_or_default();
                    let frac = (st.extracted_bytes as f32 / st.total_bytes.max(1) as f32).clamp(0.0, 1.0);
                    let pct = (frac * 100.0).round() as u32;

                    ui.add_space(24.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&st.stage).strong().size(15.0).color(TEXT_PRIMARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("{pct}%")).monospace().strong().size(18.0).color(ACCENT));
                        });
                    });
                    ui.add_space(10.0);

                    let avail = ui.available_width().max(200.0);
                    let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(avail, 10.0), Sense::hover());
                    let bp = ui.painter_at(bar_rect);
                    bp.rect_filled(bar_rect, Rounding::same(5.0), BG_INPUT);
                    if frac > 0.005 {
                        bp.rect_filled(
                            Rect::from_min_size(bar_rect.min, Vec2::new(bar_rect.width() * frac, bar_rect.height())),
                            Rounding::same(5.0),
                            ACCENT,
                        );
                    }

                    ui.add_space(10.0);
                    ui.label(RichText::new(&st.current_file).monospace().size(11.5).color(TEXT_MUTED));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Распаковано {} из {}",
                            format_mb(st.extracted_bytes),
                            format_mb(st.total_bytes)
                        ))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                    );
                }
                WizardPage::Done(_) => {
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        let (cr, _) = ui.allocate_exact_size(Vec2::new(34.0, 34.0), Sense::hover());
                        let cp = ui.painter_at(cr);
                        cp.circle_filled(cr.center(), 16.0, STATUS_GREEN);
                        cp.text(
                            cr.center(),
                            Align2::CENTER_CENTER,
                            "✓",
                            FontId::new(18.0, FontFamily::Proportional),
                            Color32::WHITE,
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Morozov Studio успешно установлен!")
                                .strong()
                                .size(18.0)
                                .color(TEXT_PRIMARY),
                        );
                    });
                    ui.add_space(14.0);
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Папка установки:").size(11.5).color(TEXT_MUTED));
                            ui.label(RichText::new(&self.install_dir_text).monospace().size(12.5).color(TEXT_PRIMARY));
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Программа также добавлена в список установленных приложений Windows («Удалить»).")
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    ui.add_space(12.0);
                    ui.checkbox(&mut self.launch_after_finish, "Запустить Morozov Studio сразу после закрытия");
                }
                WizardPage::Error(err) => {
                    ui.add_space(16.0);
                    ui.label(RichText::new("Ошибка установки").strong().size(17.0).color(STATUS_RED));
                    ui.add_space(10.0);
                    egui::Frame::none()
                        .fill(Color32::from_rgb(42, 18, 22))
                        .stroke(Stroke::new(1.0_f32, STATUS_RED))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(err).size(12.5).color(Color32::from_rgb(255, 196, 196)));
                        });
                }
                WizardPage::UninstallConfirm => {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Удалить Morozov Studio с этого компьютера?")
                            .strong()
                            .size(16.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Будут удалены:").size(12.0).color(TEXT_SECONDARY));
                            ui.label(RichText::new(format!("• Программа и FFmpeg из {}", self.install_dir_text)).size(12.0).color(TEXT_PRIMARY));
                            ui.label(RichText::new("• Ярлыки на Рабочем столе и в меню «Пуск»").size(12.0).color(TEXT_PRIMARY));
                            ui.add_space(6.0);
                            ui.label(RichText::new("Готовые видео в папке output/ и ваши проекты сохранятся, если не отметить пункт ниже.").size(11.5).color(TEXT_MUTED));
                        });
                    ui.add_space(10.0);
                    ui.checkbox(&mut self.remove_user_data, "Также удалить сохранённые проекты, бэкапы и лицензию");
                }
                WizardPage::UninstallDone => {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("Morozov Studio удалён с вашего компьютера.")
                            .strong()
                            .size(17.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Спасибо за использование Morozov Studio.")
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    );
                }
            });

        if let Some(app_exe) = launch_exe_now {
            if let Some(dir) = app_exe.parent() {
                let _ = Command::new(&app_exe).current_dir(dir).spawn();
            }
        }
        if close_now {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn load_embedded_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(ICON_BYTES).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn run_cli_silent(args: &[String]) -> i32 {
    let mut dir = default_install_dir();
    let mut shortcuts = true;
    let mut registry = true;
    let mut add_path = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                if let Some(v) = args.get(i + 1) {
                    dir = PathBuf::from(v);
                    i += 1;
                }
            }
            "--no-shortcuts" => shortcuts = false,
            "--no-registry" => registry = false,
            "--no-path" => add_path = false,
            _ => {}
        }
        i += 1;
    }

    let src = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to locate setup exe: {e}");
            return 1;
        }
    };
    let opts = InstallOptions {
        install_dir: dir,
        create_desktop_shortcut: shortcuts,
        create_start_menu: shortcuts,
        add_ffmpeg_to_path: add_path,
        register_windows_uninstall: registry,
    };
    match run_install(&src, &opts, None, None) {
        Ok(res) => {
            println!(
                "Installed {} files ({}) into {}",
                res.extracted_files,
                format_mb(res.total_bytes),
                res.install_dir.display()
            );
            0
        }
        Err(e) => {
            eprintln!("Install failed: {e}");
            1
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--silent") {
        std::process::exit(run_cli_silent(&args));
    }
    let uninstall_mode = args.iter().any(|a| a == "--uninstall");

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(if uninstall_mode {
            "Удаление Morozov Studio"
        } else {
            "Установка Morozov Studio v4.0.0"
        })
        .with_inner_size([620.0, 440.0])
        .with_resizable(false)
        .with_maximize_button(false);

    if let Some(icon) = load_embedded_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "Morozov Studio Setup",
        options,
        Box::new(move |cc| Ok(Box::new(SetupApp::new(cc, uninstall_mode)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_test_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let d = std::env::temp_dir().join(format!("mrz_setup_test_{name}_{nanos}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn test_sfx_missing_footer_returns_none() {
        let dir = tmp_test_dir("plain");
        let p = dir.join("plain.exe");
        fs::write(&p, b"MZ-dummy-stub-without-sfx-footer").unwrap();
        assert_eq!(read_sfx_footer(&p).unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sfx_roundtrip_extract_and_stub_split() {
        let dir = tmp_test_dir("sfx");
        let sfx_exe = dir.join("MorozovStudio-Setup.exe");
        let install_target = dir.join("installed");

        let stub_bytes = b"MZ_SYNTHETIC_STUB_BYTES_1234567890".to_vec();
        let zip_buf = {
            let cur = io::Cursor::new(Vec::<u8>::new());
            let mut zw = zip::ZipWriter::new(cur);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Morozov Studio.exe", opts).unwrap();
            zw.write_all(b"APP_EXE_PAYLOAD_CONTENT").unwrap();
            zw.start_file("bin/ffmpeg/ffmpeg.exe", opts).unwrap();
            zw.write_all(b"FFMPEG_BINARY_CONTENT").unwrap();
            zw.finish().unwrap().into_inner()
        };

        let mut combined = Vec::new();
        combined.extend_from_slice(&stub_bytes);
        combined.extend_from_slice(&zip_buf);
        combined.extend_from_slice(&(stub_bytes.len() as u64).to_le_bytes());
        combined.extend_from_slice(&(zip_buf.len() as u64).to_le_bytes());
        combined.extend_from_slice(SFX_MAGIC);
        fs::write(&sfx_exe, &combined).unwrap();

        let footer = read_sfx_footer(&sfx_exe).unwrap();
        assert_eq!(footer, Some((stub_bytes.len() as u64, zip_buf.len() as u64)));

        let uncomp = inspect_payload_uncompressed_bytes(
            &sfx_exe,
            stub_bytes.len() as u64,
            zip_buf.len() as u64,
        )
        .unwrap();
        assert_eq!(uncomp, (b"APP_EXE_PAYLOAD_CONTENT".len() + b"FFMPEG_BINARY_CONTENT".len()) as u64);

        let opts = InstallOptions {
            install_dir: install_target.clone(),
            create_desktop_shortcut: false,
            create_start_menu: false,
            add_ffmpeg_to_path: false,
            register_windows_uninstall: false,
        };
        let res = run_install(&sfx_exe, &opts, None, None).unwrap();
        assert_eq!(res.extracted_files, 2);
        assert_eq!(
            fs::read(install_target.join("Morozov Studio.exe")).unwrap(),
            b"APP_EXE_PAYLOAD_CONTENT"
        );
        assert_eq!(
            fs::read(install_target.join("bin").join("ffmpeg").join("ffmpeg.exe")).unwrap(),
            b"FFMPEG_BINARY_CONTENT"
        );
        assert_eq!(
            fs::read(install_target.join("Uninstall.exe")).unwrap(),
            stub_bytes
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

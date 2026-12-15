#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_sfx;
mod ffmpeg;
mod highlights;
mod models;
mod player;
mod renderer;
mod recovery;
mod subtitles;
mod theme;
mod timeline;
mod ui;

use crate::ffmpeg::app_base_dir;
use crate::ui::ShortCutApp;

fn load_window_icon() -> Option<egui::IconData> {
    let icon_path = app_base_dir().join("frontend").join("icon.png");
    let bytes = std::fs::read(icon_path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

fn main() -> eframe::Result<()> {
    recovery::install_panic_backup_hook();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ShortCut Studio — AI Video Editor")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1100.0, 720.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "ShortCut Studio",
        options,
        Box::new(|cc| Ok(Box::new(ShortCutApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use crate::audio_sfx::ensure_sfx_file;
    use crate::ffmpeg::{find_ffmpeg, no_window, output_dir, probe_video, work_dir};
    use crate::models::{
        AudioSettings, ClipItem, CropSettings, EffectsSettings, SilenceSettings, SubtitleStyle,
        TextAnimation, TrailerSettings,
    };
    use crate::renderer::{render_clip_internal, render_trailer_internal, RenderConfig};
    use crate::subtitles::generate_banner_ass;
    use std::process::{Command, Stdio};

    #[test]
    fn test_offline_sfx_wav_synthesis() {
        for name in ["braaam", "sub_drop", "heartbeat", "impact_hit", "whoosh"] {
            let p = ensure_sfx_file(name).expect("SFX WAV generation failed");
            let bytes = std::fs::read(&p).expect("Failed to read WAV");
            assert!(bytes.len() > 1000, "{name} WAV too small: {}", bytes.len());
            assert_eq!(&bytes[0..4], b"RIFF", "{name} missing RIFF header");
            assert_eq!(&bytes[8..12], b"WAVE", "{name} missing WAVE header");
        }
    }

    #[test]
    fn test_typewriter_ass_generation() {
        let mut fx = EffectsSettings::default();
        fx.banner_text = "Тест Кириллицы AAA".to_string();
        fx.banner_animation = TextAnimation::Typewriter;

        let tmp = std::env::temp_dir().join("shortcut_test_typewriter.ass");
        generate_banner_ass(&fx, 4.0, &tmp, 1920, 1080).expect("generate_banner_ass failed");

        let raw = std::fs::read(&tmp).expect("read .ass failed");
        let _ = std::fs::remove_file(&tmp);
        assert!(raw.starts_with(&[0xEF, 0xBB, 0xBF]), "Missing UTF-8 BOM");
        let text = String::from_utf8_lossy(&raw[3..]);
        assert!(text.contains("PlayResX: 1920"), "Missing PlayResX: 1920");
        assert!(text.contains("\\alpha&HFF&\\t("), "Missing typewriter ASS tags");
    }

    #[test]
    fn test_end_to_end_render_clip_and_trailer() {
        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("shortcut_e2e_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tdir);
        let input_mp4 = tdir.join("synthetic.mp4");

        let mut gen = Command::new(&ffmpeg);
        no_window(&mut gen);
        let st = gen
            .args([
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=640x360:r=30:d=2.6",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=2.6",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
                &input_mp4.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("Failed to run synthetic ffmpeg");
        assert!(st.success(), "Synthetic MP4 generation failed");

        let meta = probe_video(&input_mp4.to_string_lossy()).expect("probe_video failed");
        assert!(meta.duration >= 2.0);
        assert!(meta.has_audio);

        let mut fx = EffectsSettings::default();
        fx.banner_text = "HOOK TEST".to_string();
        fx.banner_animation = TextAnimation::Typewriter;

        let cfg = RenderConfig {
            project: meta,
            clips: vec![
                ClipItem {
                    id: "c1".into(),
                    title: "test_c1".into(),
                    start: 0.0,
                    end: 1.2,
                    score: 90.0,
                    reason: "test".into(),
                    selected: true,
                },
                ClipItem {
                    id: "c2".into(),
                    title: "test_c2".into(),
                    start: 1.2,
                    end: 2.5,
                    score: 85.0,
                    reason: "test".into(),
                    selected: true,
                },
            ],
            crop: CropSettings::default(),
            effects: fx,
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
            words: Vec::new(),
        };

        let clip_out = tdir.join("clip_out.mp4");
        let job_id = format!("_test_job_{}", std::process::id());
        let (_name, dur) = render_clip_internal(
            &job_id,
            0,
            &cfg.clips[0],
            &cfg,
            Some(&clip_out),
            true,
            false,
            None,
            &mut |_, _| {},
        )
        .expect("render_clip_internal failed");
        assert!(clip_out.is_file(), "Rendered clip MP4 missing");
        assert!(dur > 0.5);
        let probed_clip = probe_video(&clip_out.to_string_lossy()).expect("probe clip out failed");
        assert!(probed_clip.width > 0 && probed_clip.height > 0);

        let trailer_name = render_trailer_internal(&job_id, &cfg.clips, &cfg, None, &mut |_, _| {})
            .expect("render_trailer_internal failed");
        let trailer_out = output_dir().join(&trailer_name);
        assert!(trailer_out.is_file(), "Rendered trailer MP4 missing");
        let probed_trailer =
            probe_video(&trailer_out.to_string_lossy()).expect("probe trailer out failed");
        assert!(probed_trailer.duration >= 1.5);

        let _ = std::fs::remove_file(&trailer_out);
        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_rapid_scrub_coalescing_no_process_storm() {
        use crate::player::NativePlayer;
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("shortcut_scrub_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tdir);
        let input_mp4 = tdir.join("scrub.mp4");

        let mut gen = Command::new(&ffmpeg);
        no_window(&mut gen);
        let st = gen
            .args([
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=640x360:r=30:d=3.0",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                &input_mp4.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("Failed to create scrub synthetic mp4");
        assert!(st.success());

        let meta = probe_video(&input_mp4.to_string_lossy()).expect("probe_video failed");
        let mut player = NativePlayer::new();
        let ctx = egui::Context::default();

        for i in 0..200 {
            let t = (i as f64 / 200.0) * 2.8;
            player.seek_frame(&meta, t, true, &ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        player.seek_frame(&meta, 1.5, false, &ctx);

        let wait_start = Instant::now();
        while !player.has_pending_frame() && wait_start.elapsed() < Duration::from_millis(2500) {
            std::thread::sleep(Duration::from_millis(25));
        }

        let spawns = player.seek_spawn_count.load(Ordering::SeqCst);
        assert!(
            spawns <= 12,
            "Expected <= 12 coalesced FFmpeg seek spawns for 200 drag calls, got {spawns}"
        );
        assert!(player.has_pending_frame(), "Expected final seek frame to be ready");

        let drop_start = Instant::now();
        player.stop();
        drop(player);
        assert!(
            drop_start.elapsed() < Duration::from_millis(1000),
            "NativePlayer::stop/drop took too long"
        );
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_streaming_audio_summary_and_fast_hook() {
        use crate::ffmpeg::extract_audio_summary_streaming;
        use crate::highlights::{analyze_hook_native, analyze_video_streaming};
        use crate::models::AnalyzePreset;
        use std::sync::atomic::AtomicBool;

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("shortcut_stream_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tdir);
        let input_mp4 = tdir.join("stream.mp4");

        let mut gen = Command::new(&ffmpeg);
        no_window(&mut gen);
        let st = gen
            .args([
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=640x360:r=30:d=3.0",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=3.0",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
                &input_mp4.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("Failed to create stream synthetic mp4");
        assert!(st.success());

        let path_str = input_mp4.to_string_lossy().to_string();
        let meta = probe_video(&path_str).expect("probe_video failed");
        let cancel = AtomicBool::new(false);

        let summary = extract_audio_summary_streaming(&path_str, meta.duration, 0.5, 500, &cancel);
        assert!(!summary.rms_bins.is_empty());
        assert_eq!(summary.waveform_peaks.len(), 500);
        assert!(summary.waveform_peaks.iter().any(|&v| v > 0.1));

        let rep = analyze_hook_native(&path_str, 1.0, 2.5, "HOOK TEST");
        assert!(rep.total_score >= 20 && rep.audio_score >= 20);

        let (clips, peaks) =
            analyze_video_streaming(&path_str, meta.duration, &AnalyzePreset::Trailer, 500, &cancel);
        assert!(!clips.is_empty(), "Trailer analysis should yield >= 1 scene");
        assert_eq!(peaks.len(), 500);

        let _ = std::fs::remove_dir_all(&tdir);
    }

    fn make_dummy_snapshot(saved_at: u64, reason: &str, title: &str) -> crate::recovery::ProjectSnapshot {
        use crate::models::{
            AnalyzePreset, AudioSettings, ClipItem, CropSettings, EffectsSettings, ProjectMeta,
            SilenceSettings, SubtitleStyle, TrailerSettings,
        };
        crate::recovery::ProjectSnapshot {
            version: 1,
            saved_at_unix: saved_at,
            reason: reason.to_string(),
            project: ProjectMeta {
                path: r"C:\Videos\demo_crash.mp4".to_string(),
                filename: "demo_crash.mp4".to_string(),
                duration: 120.0,
                width: 1920,
                height: 1080,
                fps: 60.0,
                has_audio: true,
            },
            analyze_preset: AnalyzePreset::Trailer,
            clips: vec![ClipItem {
                id: "clip_1".to_string(),
                title: title.to_string(),
                start: 10.5,
                end: 25.0,
                score: 94.0,
                reason: "crash test".to_string(),
                selected: true,
            }],
            active_clip_idx: Some(0),
            current_time: 14.2,
            crop: CropSettings::default(),
            effects: EffectsSettings::default(),
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
            words: Vec::new(),
            waveform_peaks: vec![0.1, 0.8, 0.4],
            music_beats: vec![1.0, 2.0],
            loop_clip: true,
            show_safe_zone: true,
        }
    }

    #[test]
    fn test_autosave_crash_detection_and_recovery() {
        use crate::recovery::{
            check_crash_recovery_in, list_backups_in, mark_session_clean_exit_in,
            mark_session_started_in, write_autosave_in,
        };

        let rdir = std::env::temp_dir().join(format!("shortcut_rec1_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&rdir);
        let _ = std::fs::create_dir_all(&rdir);

        // Clean startup without lock -> no crash
        let c0 = check_crash_recovery_in(&rdir);
        assert!(!c0.crashed);
        assert!(c0.snapshot.is_none());

        // Simulate dirty session crash after autosave
        mark_session_started_in(&rdir);
        let snap = make_dummy_snapshot(1_797_000_100, "autosave", "Перед крашем");
        write_autosave_in(&rdir, &snap).expect("write_autosave_in failed");

        let c1 = check_crash_recovery_in(&rdir);
        assert!(c1.crashed, "Should detect dirty session.lock as crash");
        let rec = c1.snapshot.expect("Should return autosave snapshot");
        assert_eq!(rec.project.filename, "demo_crash.mp4");
        assert_eq!(rec.clips.len(), 1);
        assert_eq!(rec.clips[0].title, "Перед крашем");
        assert!((rec.current_time - 14.2).abs() < 0.001);

        let entries = list_backups_in(&rdir);
        assert!(
            entries.len() >= 2,
            "Expected autosave + archived crash backup, got {}",
            entries.len()
        );

        // Clean exit clears session.lock so next launch is clean
        mark_session_clean_exit_in(&rdir);
        let c2 = check_crash_recovery_in(&rdir);
        assert!(!c2.crashed);

        let _ = std::fs::remove_dir_all(&rdir);
    }

    #[test]
    fn test_panic_backup_priority_and_rolling_pruning() {
        use crate::recovery::{
            check_crash_recovery_in, mark_session_started_in, write_autosave_in,
            write_crash_backup_in, write_rolling_backup_in,
        };

        let rdir = std::env::temp_dir().join(format!("shortcut_rec2_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&rdir);
        let _ = std::fs::create_dir_all(&rdir);

        mark_session_started_in(&rdir);
        let older_auto = make_dummy_snapshot(1_797_000_100, "autosave", "Старый автосейв");
        let newer_panic = make_dummy_snapshot(1_797_000_250, "crash_panic", "Экстренный бэкап паники");
        write_autosave_in(&rdir, &older_auto).expect("write_autosave_in failed");
        write_crash_backup_in(&rdir, &newer_panic).expect("write_crash_backup_in failed");

        let rec = check_crash_recovery_in(&rdir);
        assert!(rec.crashed);
        let recovered = rec.snapshot.expect("Expected recovered panic snapshot");
        assert_eq!(recovered.reason, "crash_panic");
        assert_eq!(recovered.clips[0].title, "Экстренный бэкап паники");

        // Write 14 rolling backups and assert backups/ is pruned to 10
        for i in 0..14_u64 {
            let s = make_dummy_snapshot(1_797_001_000 + i, "rolling", &format!("Сцена {i}"));
            write_rolling_backup_in(&rdir, &s, 10).expect("write_rolling_backup_in failed");
        }
        let count = std::fs::read_dir(rdir.join("backups"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
            .count();
        assert_eq!(count, 10, "Backups directory must be pruned to 10 files, got {count}");

        let _ = std::fs::remove_dir_all(&rdir);
    }
}

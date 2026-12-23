#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_sfx;
mod edit_dna;
mod ffmpeg;
mod highlights;
mod license;
mod models;
mod nle_models;
mod nle_preview;
mod nle_renderer;
mod nle_timeline;
mod player;
mod projects;
mod publish_pack;
mod reaction_cam;
mod renderer;
mod recovery;
mod storage;
mod style_pack;
mod subtitles;
mod theme;
mod timeline;
mod ui;
mod updater;
mod watcher;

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
        .with_title("Morozov Studio — Pro Video Editor")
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
        "Morozov Studio",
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
            metadata_comment: None,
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
            version_slots: Vec::new(),
            active_version_slot: 0,
            editor_mode: crate::nle_models::EditorMode::SmartCuts,
            nle: crate::nle_models::NleSequence::default(),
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

    #[test]
    fn test_ed25519_license_sign_verify_and_aead_hwid_binding() {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        use ed25519_dalek::{Signer, SigningKey};
        use crate::license::{
            load_encrypted_license_in, save_encrypted_license_in, unix_now_lic,
            verify_license_key_with_pubkey, LicensePayload,
        };

        let sk = SigningKey::generate(&mut rand::rngs::OsRng);
        let pk_bytes = sk.verifying_key().to_bytes();
        let hwid_a = "MRZ-AAAA-BBBB-CCCC-DDDD";
        let hwid_b = "MRZ-1111-2222-3333-4444";

        let now = unix_now_lic();
        let payload = LicensePayload {
            license_id: "LIC-TEST01".to_string(),
            holder: "Test Buyer".to_string(),
            hwid: hwid_a.to_string(),
            tier: "Pro".to_string(),
            issued_at: now,
            expires_at: Some(now + 86400),
        };
        let json = serde_json::to_vec(&payload).unwrap();
        let sig = sk.sign(&json);
        let key = format!(
            "MRZ1-{}.{}",
            URL_SAFE_NO_PAD.encode(&json),
            URL_SAFE_NO_PAD.encode(sig.to_bytes())
        );

        let ok = verify_license_key_with_pubkey(&key, hwid_a, &pk_bytes).expect("Valid key should pass");
        assert_eq!(ok.holder, "Test Buyer");
        assert!(verify_license_key_with_pubkey(&key, hwid_b, &pk_bytes).is_err(), "Wrong HWID must reject");

        // Tamper 1 character in payload
        let mut tampered = key.clone();
        tampered.replace_range(6..7, if &tampered[6..7] == "A" { "B" } else { "A" });
        assert!(verify_license_key_with_pubkey(&tampered, hwid_a, &pk_bytes).is_err(), "Tampered payload must reject");

        // Expired key fails
        let exp_payload = LicensePayload {
            expires_at: Some(1_000_000),
            ..payload.clone()
        };
        let ej = serde_json::to_vec(&exp_payload).unwrap();
        let es = sk.sign(&ej);
        let exp_key = format!("MRZ1-{}.{}", URL_SAFE_NO_PAD.encode(&ej), URL_SAFE_NO_PAD.encode(es.to_bytes()));
        assert!(verify_license_key_with_pubkey(&exp_key, hwid_a, &pk_bytes).is_err(), "Expired key must reject");

        // Encrypted license.dat decrypts only on matching HWID_A
        let ldir = std::env::temp_dir().join(format!("mrz_lic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ldir);
        save_encrypted_license_in(&ldir, &key, hwid_a).expect("save_encrypted_license_in failed");
        let dec = load_encrypted_license_in(&ldir, hwid_a, &pk_bytes).expect("Decrypt on HWID_A failed");
        assert_eq!(dec.license_id, "LIC-TEST01");
        assert!(load_encrypted_license_in(&ldir, hwid_b, &pk_bytes).is_err(), "Copy to HWID_B must fail AEAD decrypt");
        let _ = std::fs::remove_dir_all(&ldir);
    }

    #[test]
    fn test_projects_hub_crud_and_relink() {
        use crate::projects::{
            delete_project_in, list_projects_in, load_project_in, relink_project_video_in,
            rename_project_in, save_project_in, ProjectRecord,
        };

        let tdir = std::env::temp_dir().join(format!("mrz_proj_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        let pdir = tdir.join("projects");
        let v1 = tdir.join("video_orig.mp4");
        let v2 = tdir.join("video_moved.mp4");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(&v1, b"dummy video 1").unwrap();
        std::fs::write(&v2, b"dummy video 2").unwrap();

        let mut snap = make_dummy_snapshot(1_797_100_000, "autosave", "Сцена А");
        snap.project.path = v1.to_string_lossy().to_string();
        snap.project.filename = "video_orig.mp4".to_string();

        let rec = ProjectRecord {
            id: "proj_test_1".to_string(),
            name: "Мой проект 1".to_string(),
            created_at: 1_797_100_000,
            updated_at: 1_797_100_050,
            snapshot: snap,
        };
        save_project_in(&pdir, &rec).expect("save_project_in failed");
        let list = list_projects_in(&pdir);
        assert_eq!(list.len(), 1);
        assert!(list[0].video_exists);

        rename_project_in(&pdir, "proj_test_1", "Переименованный").expect("rename failed");
        assert_eq!(load_project_in(&pdir, "proj_test_1").unwrap().name, "Переименованный");

        relink_project_video_in(&pdir, "proj_test_1", &v2.to_string_lossy()).expect("relink failed");
        assert_eq!(
            load_project_in(&pdir, "proj_test_1").unwrap().snapshot.project.filename,
            "video_moved.mp4"
        );

        delete_project_in(&pdir, "proj_test_1");
        assert!(list_projects_in(&pdir).is_empty());
        assert!(v2.is_file(), "Deleting project must NOT delete source video file");
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_storage_stats_and_safe_cleanup() {
        use crate::storage::{clear_cache_in, clear_exports_in, format_bytes, scan_storage_stats_in};

        let root = std::env::temp_dir().join(format!("mrz_stor_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("app");
        let data = root.join("data");
        std::fs::create_dir_all(base.join("output")).unwrap();
        std::fs::create_dir_all(base.join("work").join("_sfx_library")).unwrap();
        std::fs::create_dir_all(base.join("work").join("job_abc")).unwrap();
        std::fs::create_dir_all(base.join("uploads")).unwrap();
        std::fs::create_dir_all(&data).unwrap();

        std::fs::write(base.join("output").join("clip1.mp4"), vec![1u8; 4096]).unwrap();
        std::fs::write(base.join("work").join("_sfx_library").join("boom.wav"), vec![2u8; 1024]).unwrap();
        std::fs::write(base.join("work").join("job_abc").join("temp.mp4"), vec![3u8; 2048]).unwrap();
        std::fs::write(base.join("uploads").join("old.mp4"), vec![4u8; 1024]).unwrap();

        let st1 = scan_storage_stats_in(&base, &data);
        assert_eq!(st1.output_files, 1);
        assert_eq!(st1.output_bytes, 4096);
        assert_eq!(st1.cache_bytes, 3072);
        assert!(format_bytes(2_500_000_000).contains("ГБ"));

        let (cnt_c, freed_c) = clear_cache_in(&base);
        assert_eq!(cnt_c, 2);
        assert_eq!(freed_c, 3072);
        assert!(base.join("work").join("_sfx_library").join("boom.wav").is_file(), "_sfx_library must stay intact");
        assert!(base.join("output").join("clip1.mp4").is_file(), "output/ must stay intact after clear_cache");

        let (cnt_e, freed_e) = clear_exports_in(&base.join("output"), None);
        assert_eq!(cnt_e, 1);
        assert_eq!(freed_e, 4096);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_updater_semver_comparison() {
        use crate::updater::compare_semver;
        assert!(compare_semver("2.1.0", "v2.2.0"));
        assert!(compare_semver("2.1.0", "2.1.1"));
        assert!(!compare_semver("2.1.0", "v2.1.0"));
        assert!(!compare_semver("2.1.0", "2.0.9"));
    }

    #[test]
    fn test_watcher_stability_gate_and_video_filter() {
        use crate::watcher::{is_supported_video, scan_once_in};
        use std::collections::{HashMap, HashSet};
        use std::path::PathBuf;

        let tdir = std::env::temp_dir().join(format!("mrz_watch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();

        let ignored_txt = tdir.join("notes.txt");
        std::fs::write(&ignored_txt, vec![1u8; 200_000]).unwrap();
        assert!(!is_supported_video(&ignored_txt));

        let mp4 = tdir.join("ShadowPlay_2026_12_15.mp4");
        assert!(is_supported_video(&mp4));
        std::fs::write(&mp4, vec![7u8; 150_000]).unwrap();

        let mut known: HashSet<PathBuf> = HashSet::new();
        let mut pending: HashMap<PathBuf, (u64, u8)> = HashMap::new();

        assert!(scan_once_in(&tdir, &mut known, &mut pending, 102_400).is_empty());
        std::fs::write(&mp4, vec![7u8; 220_000]).unwrap();
        assert!(scan_once_in(&tdir, &mut known, &mut pending, 102_400).is_empty());
        assert!(scan_once_in(&tdir, &mut known, &mut pending, 102_400).is_empty());
        let cap = scan_once_in(&tdir, &mut known, &mut pending, 102_400);
        assert_eq!(cap.len(), 1);
        assert_eq!(cap[0].filename, "ShadowPlay_2026_12_15.mp4");
        assert!(scan_once_in(&tdir, &mut known, &mut pending, 102_400).is_empty());

        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_reaction_camera_dual_zone_hysteresis_and_cues() {
        use crate::models::ReactionShot;
        use crate::reaction_cam::compute_camera_cues;

        let mut samples = Vec::new();
        for i in 0..20 {
            let t = i as f64 * 0.5;
            let s = if t < 3.5 {
                (t, 0.5, 0.6, 0.4)
            } else if t < 7.5 {
                (t, 0.75, 0.05, 0.7)
            } else {
                (t, 0.1, 1.1, 0.3)
            };
            samples.push(s);
        }

        let cues = compute_camera_cues(&samples, 10.0, 2.4);
        assert!(cues.len() >= 3, "Expected >=3 reaction cues, got {:?}", cues);
        assert_eq!(cues[0].shot, ReactionShot::Split);
        assert!(cues.iter().any(|c| c.shot == ReactionShot::WebcamFocus));
        assert!(cues.iter().any(|c| c.shot == ReactionShot::GameplayFocus));
        assert!((cues.first().unwrap().start - 0.0).abs() < 0.01);
        assert!((cues.last().unwrap().end - 10.0).abs() < 0.01);
    }

    #[test]
    fn test_musical_key_bpm_detection_and_tuned_sfx() {
        use crate::audio_sfx::{analyze_key_and_bpm_from_samples, ensure_tuned_sfx_file};
        use std::f32::consts::PI;

        let sr = 16000.0_f32;
        let samples: Vec<f32> = (0..16000)
            .map(|i| {
                let t = i as f32 / sr;
                0.5 * (2.0 * PI * 220.0 * t).sin()
                    + 0.35 * (2.0 * PI * 261.63 * t).sin()
                    + 0.35 * (2.0 * PI * 329.63 * t).sin()
            })
            .collect();
        let beats = vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5];
        let ma = analyze_key_and_bpm_from_samples(&samples, sr, &beats);
        assert!(ma.key_label.contains("A Minor") || ma.key_label.contains("C Major"), "Got {}", ma.key_label);
        assert!((ma.bpm - 120.0).abs() < 1.5);
        assert!(ma.root_hz > 28.0 && ma.root_hz < 100.0);

        let wav = ensure_tuned_sfx_file("braaam", ma.root_hz, ma.bpm).expect("ensure_tuned_sfx_file failed");
        assert!(wav.is_file() && wav.metadata().unwrap().len() > 10_000);
        let _ = std::fs::remove_file(&wav);
    }

    #[test]
    fn test_style_pack_mrzpack_aead_roundtrip_and_tamper_reject() {
        use crate::models::{
            AudioSettings, CropSettings, EffectsSettings, SilenceSettings, SubtitleStyle,
            TrailerSettings,
        };
        use crate::style_pack::{
            export_style_pack, import_style_pack, StylePackMetadata, StylePackPayload,
        };

        let pdir = std::env::temp_dir().join(format!("mrz_pack_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pdir);
        std::fs::create_dir_all(&pdir).unwrap();
        let pfile = pdir.join("vip_style.mrzpack");

        let meta = StylePackMetadata {
            name: "Apex Trailer LUT".to_string(),
            author: "Morozov".to_string(),
            description: "Dark cinematic pack".to_string(),
            created_unix: 1_797_300_000,
            app_version: "3.0.0".to_string(),
        };
        let mut fx = EffectsSettings::default();
        fx.banner_text = "TEST PACK".to_string();
        fx.anti_compression = true;
        let payload = StylePackPayload {
            crop: CropSettings::default(),
            effects: fx,
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
        };

        export_style_pack(&pfile, meta, &payload).expect("export_style_pack failed");
        let (dec_meta, dec_pay) = import_style_pack(&pfile).expect("import_style_pack failed");
        assert_eq!(dec_meta.name, "Apex Trailer LUT");
        assert_eq!(dec_pay.effects.banner_text, "TEST PACK");
        assert!(dec_pay.effects.anti_compression);

        let raw = std::fs::read_to_string(&pfile).unwrap().replace("MRZPK1", "MRZPK9");
        std::fs::write(&pfile, raw).unwrap();
        assert!(import_style_pack(&pfile).is_err());

        let _ = std::fs::remove_dir_all(&pdir);
    }

    #[test]
    fn test_version_slots_abc_snapshot_backcompat() {
        use crate::recovery::ProjectSnapshot;
        let snap = make_dummy_snapshot(1_797_300_000, "autosave", "V3");
        let json = serde_json::to_string(&snap).unwrap();
        let v_val: serde_json::Value = serde_json::from_str(&json).unwrap();
        let mut obj = v_val.as_object().unwrap().clone();
        obj.remove("version_slots");
        obj.remove("active_version_slot");
        let backcompat: ProjectSnapshot =
            serde_json::from_str(&serde_json::to_string(&obj).unwrap())
                .expect("Older v2 snapshot must deserialize into v3 cleanly");
        assert!(backcompat.version_slots.is_empty());
        assert_eq!(backcompat.active_version_slot, 0);
    }

    #[test]
    fn test_edit_dna_offline_analysis_and_apply() {
        use crate::edit_dna::{analyze_edit_dna, apply_edit_dna};
        use crate::models::{AudioSettings, ClipItem, EffectsSettings, SilenceSettings, TrailerSettings};

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("mrz_dna_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();
        let ref_mp4 = tdir.join("ref.mp4");

        let mut gen = Command::new(&ffmpeg);
        no_window(&mut gen);
        let st = gen
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=4.0",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4.0",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest", &ref_mp4.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success());

        let dna = analyze_edit_dna(&ref_mp4.to_string_lossy()).expect("analyze_edit_dna failed");
        assert!(dna.avg_shot_len_sec >= 0.5);
        assert!(dna.recommended_contrast >= 0.85 && dna.recommended_contrast <= 1.38);

        let mut fx = EffectsSettings::default();
        let mut au = AudioSettings::default();
        let mut si = SilenceSettings::default();
        let mut tr = TrailerSettings::default();
        let mut clips = vec![ClipItem {
            id: "c1".into(),
            title: "Long".into(),
            start: 0.0,
            end: 35.0,
            score: 90.0,
            reason: "".into(),
            selected: true,
        }];
        apply_edit_dna(&dna, &mut fx, &mut au, &mut si, &mut tr, &mut clips, true);
        assert!((fx.lumetri.contrast - dna.recommended_contrast).abs() < 0.02);

        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_publish_pack_one_pass_multiformat_and_thumbnails() {
        use crate::models::{
            AudioSettings, ClipItem, CropSettings, EffectsSettings, PublishPackOptions,
            SilenceSettings, SubtitleStyle, TrailerSettings,
        };
        use crate::publish_pack::render_publish_pack;
        use crate::renderer::{RenderConfig, RenderControl};

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("mrz_packpub_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();
        let inp = tdir.join("src.mp4");

        let mut gen = Command::new(&ffmpeg);
        no_window(&mut gen);
        assert!(gen
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=2.2",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2.2",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest", &inp.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success());

        let meta = probe_video(&inp.to_string_lossy()).unwrap();
        let clip = ClipItem {
            id: "p1".into(),
            title: "Clip".into(),
            start: 0.0,
            end: 2.0,
            score: 90.0,
            reason: "test".into(),
            selected: true,
        };
        let mut fx = EffectsSettings::default();
        fx.banner_text = "PACK".into();
        let cfg = RenderConfig {
            project: meta,
            clips: vec![clip.clone()],
            crop: CropSettings::default(),
            effects: fx,
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
            words: Vec::new(),
            metadata_comment: None,
        };

        let job_id = format!("tpack{}", std::process::id());
        let outs = render_publish_pack(
            &job_id,
            &clip,
            &cfg,
            &PublishPackOptions::default(),
            &RenderControl::default(),
            &mut |_, _| {},
        )
        .expect("render_publish_pack failed");

        assert_eq!(outs.len(), 6, "Expected 3 MP4s + 3 PNG thumbnails, got {:?}", outs);
        for rel in &outs {
            let p = output_dir().join(rel);
            assert!(p.is_file() && p.metadata().unwrap().len() > 2000, "Missing {rel}");
        }

        let pack_folder = output_dir().join(format!("pack_{}", &job_id[..6.min(job_id.len())]));
        let _ = std::fs::remove_dir_all(pack_folder);
        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_hook_matrix_ab_uniquify_render() {
        use crate::models::{
            AudioSettings, BannerStyle, ClipItem, CropSettings, EffectsSettings,
            HookMatrixSettings, HookVariant, HookVfx, SilenceSettings, SubtitleStyle,
            TrailerSettings,
        };
        use crate::publish_pack::render_hook_matrix;
        use crate::renderer::{RenderConfig, RenderControl};

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("mrz_hmat_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();
        let inp = tdir.join("src.mp4");

        let mut gen = Command::new(&ffmpeg);
        no_window(&mut gen);
        assert!(gen
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=1.6",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=1.6",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest", &inp.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success());

        let meta = probe_video(&inp.to_string_lossy()).unwrap();
        let clip = ClipItem {
            id: "hm1".into(),
            title: "Hook".into(),
            start: 0.0,
            end: 1.5,
            score: 95.0,
            reason: "test".into(),
            selected: true,
        };
        let cfg = RenderConfig {
            project: meta,
            clips: vec![clip.clone()],
            crop: CropSettings::default(),
            effects: EffectsSettings::default(),
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
            words: Vec::new(),
            metadata_comment: None,
        };
        let matrix = HookMatrixSettings {
            variants: vec![
                HookVariant {
                    label: "VarA".into(),
                    banner_text: "HOOK A".into(),
                    hook_vfx: HookVfx::ZoomBlur,
                    banner_style: BannerStyle::YellowBox,
                },
                HookVariant {
                    label: "VarB".into(),
                    banner_text: "HOOK B".into(),
                    hook_vfx: HookVfx::WhiteFlash,
                    banner_style: BannerStyle::RedBox,
                },
            ],
            micro_uniquify: true,
        };

        let job_id = format!("thmat{}", std::process::id());
        let outs = render_hook_matrix(&job_id, &clip, &cfg, &matrix, &RenderControl::default(), &mut |_, _| {})
            .expect("render_hook_matrix failed");
        assert_eq!(outs.len(), 2);
        let b1 = std::fs::read(output_dir().join(&outs[0])).unwrap();
        let b2 = std::fs::read(output_dir().join(&outs[1])).unwrap();
        assert_ne!(b1, b2, "Unique A/B variants must produce distinct output files");

        for o in &outs {
            let _ = std::fs::remove_file(output_dir().join(o));
        }
        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_anti_compression_and_reaction_cam_render() {
        use crate::models::{
            AudioSettings, CameraCue, ClipItem, CropMode, CropSettings, EffectsSettings,
            ReactionShot, SilenceSettings, SubtitleStyle, TrailerSettings,
        };
        use crate::renderer::{render_clip_internal, RenderConfig};

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("mrz_rcam_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();
        let inp = tdir.join("stream_src.mp4");

        let mut gen = Command::new(&ffmpeg);
        no_window(&mut gen);
        assert!(gen
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=24:d=2.4",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2.4",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest", &inp.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success());

        let meta = probe_video(&inp.to_string_lossy()).unwrap();
        let clip = ClipItem {
            id: "rc1".into(),
            title: "Stream".into(),
            start: 0.0,
            end: 2.2,
            score: 92.0,
            reason: "test".into(),
            selected: true,
        };
        let mut crop = CropSettings::default();
        crop.mode = CropMode::StreamerLayout;
        crop.streamer.smart_switch = true;
        crop.streamer.transition_cut = false;
        crop.streamer.transition_duration = 0.2;
        crop.streamer.camera_cues = vec![
            CameraCue { start: 0.0, end: 1.1, shot: ReactionShot::Split },
            CameraCue { start: 1.1, end: 2.2, shot: ReactionShot::WebcamFocus },
        ];

        let mut fx = EffectsSettings::default();
        fx.anti_compression = true;

        let cfg = RenderConfig {
            project: meta,
            clips: vec![clip.clone()],
            crop,
            effects: fx,
            audio: AudioSettings::default(),
            silence: SilenceSettings::default(),
            trailer: TrailerSettings::default(),
            subtitles: SubtitleStyle::default(),
            words: Vec::new(),
            metadata_comment: None,
        };

        let out_mp4 = tdir.join("rcam_out.mp4");
        let job_id = format!("trcam{}", std::process::id());
        let (_nm, dur) = render_clip_internal(
            &job_id,
            1,
            &clip,
            &cfg,
            Some(&out_mp4),
            true,
            false,
            None,
            &mut |_, _| {},
        )
        .expect("Streamer reaction-cam + anti_compression render failed");
        assert!(out_mp4.is_file() && dur > 1.5);
        let probed = probe_video(&out_mp4.to_string_lossy()).unwrap();
        assert_eq!(probed.width, 1080);
        assert_eq!(probed.height, 1920);

        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_nle_models_add_split_ripple_undo_redo() {
        use crate::nle_models::{
            MediaAsset, MediaKind, NleHistory, NleSelection, NleSequence, TargetTrack,
        };

        let mut seq = NleSequence::default();
        let mut hist = NleHistory::default();

        let a1 = seq.upsert_asset(MediaAsset {
            id: String::new(),
            path: r"C:\demo\a.mp4".into(),
            filename: "a.mp4".into(),
            kind: MediaKind::Video,
            duration: 10.0,
            width: 1920,
            height: 1080,
            fps: 30.0,
            has_audio: true,
        });
        let a2 = seq.upsert_asset(MediaAsset {
            id: String::new(),
            path: r"C:\demo\b.png".into(),
            filename: "b.png".into(),
            kind: MediaKind::Image,
            duration: 5.0,
            width: 512,
            height: 512,
            fps: 0.0,
            has_audio: false,
        });
        // Duplicate upsert returns same ID
        let a1_dup = seq.upsert_asset(MediaAsset {
            id: String::new(),
            path: r"C:\demo\a.mp4".into(),
            filename: "a.mp4".into(),
            kind: MediaKind::Video,
            duration: 10.0,
            width: 1920,
            height: 1080,
            fps: 30.0,
            has_audio: true,
        });
        assert_eq!(a1, a1_dup);

        hist.record(&seq);
        let s1 = seq.add_asset_to_track(&a1, TargetTrack::V1, Some(0.0)).unwrap();
        let _s2 = seq.add_asset_to_track(&a2, TargetTrack::V2, Some(2.0)).unwrap();
        assert_eq!(seq.video_clips.len(), 2);
        assert!((seq.total_duration() - 10.0).abs() < 0.01);

        // Split V1 clip at 4.0s
        hist.record(&seq);
        let right = seq.split_at(s1, 4.0).expect("split_at failed");
        assert!(matches!(right, NleSelection::Video(2)));
        assert!((seq.video_clips[0].source_end - 4.0).abs() < 0.01);
        assert!((seq.video_clips[2].source_start - 4.0).abs() < 0.01);

        // Undo & Redo
        let undone = hist.undo(&seq).expect("undo failed");
        assert_eq!(undone.video_clips.len(), 2);
        let redone = hist.redo(&undone).expect("redo failed");
        assert_eq!(redone.video_clips.len(), 3);

        // Ripple delete first clip shifts right half back to 0.0s
        let mut rseq = redone;
        rseq.ripple_delete_video(0);
        let v1_remaining = rseq.video_clips.iter().find(|c| c.track == 0).unwrap();
        assert!((v1_remaining.timeline_start - 0.0).abs() < 0.05);
    }

    #[test]
    fn test_nle_import_from_smart_cuts() {
        use crate::models::{
            AudioSettings, ClipItem, EffectsSettings, ProjectMeta, TrailerSettings,
        };
        use crate::nle_models::NleSequence;

        let meta = ProjectMeta {
            path: r"C:\demo\stream.mp4".into(),
            filename: "stream.mp4".into(),
            duration: 90.0,
            width: 1920,
            height: 1080,
            fps: 60.0,
            has_audio: true,
        };
        let clips = vec![
            ClipItem { id: "c1".into(), title: "Intro".into(), start: 5.0, end: 12.0, score: 95.0, reason: "".into(), selected: true },
            ClipItem { id: "c2".into(), title: "Skip".into(), start: 20.0, end: 25.0, score: 50.0, reason: "".into(), selected: false },
            ClipItem { id: "c3".into(), title: "Outro".into(), start: 40.0, end: 48.0, score: 92.0, reason: "".into(), selected: true },
        ];
        let mut fx = EffectsSettings::default();
        fx.banner_text = "МОЙ РОЛИК".into();
        fx.lumetri.contrast = 1.25;

        let mut seq = NleSequence::default();
        seq.import_from_smart_cuts(&meta, &clips, &fx, &AudioSettings::default(), &TrailerSettings::default());
        assert_eq!(seq.video_clips.len(), 2, "Only selected scenes should import");
        assert!((seq.video_clips[1].timeline_start - 7.0).abs() < 0.05);
        assert!((seq.video_clips[0].color.contrast - 1.25).abs() < 0.01);
        assert_eq!(seq.text_clips.len(), 1);
        assert_eq!(seq.text_clips[0].text, "МОЙ РОЛИК");
    }

    #[test]
    fn test_nle_titles_ass_generation() {
        use crate::nle_models::NleTextClip;
        use crate::nle_renderer::generate_nle_titles_ass;

        let p = std::env::temp_dir().join(format!("mrz_nle_ass_{}.ass", std::process::id()));
        let tcs = vec![NleTextClip::default_at("tx1".into(), "Привет NLE".into(), 0.5, 2.5)];
        generate_nle_titles_ass(&tcs, &p, 1920, 1080).expect("generate_nle_titles_ass failed");
        let raw = std::fs::read_to_string(&p).unwrap();
        assert!(raw.starts_with('\u{FEFF}'), "UTF-8 BOM required for Windows FFmpeg ASS");
        assert!(raw.contains("Привет NLE"));
        assert!(raw.contains("PlayResX: 1920"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn test_nle_snapshot_backcompat_with_v3() {
        use crate::nle_models::EditorMode;
        use crate::recovery::ProjectSnapshot;

        let snap = make_dummy_snapshot(1_798_000_000, "autosave", "V4");
        let mut obj = serde_json::to_value(&snap).unwrap().as_object().unwrap().clone();
        obj.remove("editor_mode");
        obj.remove("nle");
        let parsed: ProjectSnapshot = serde_json::from_value(serde_json::Value::Object(obj))
            .expect("v3 snapshot without NLE fields must load cleanly into v4");
        assert_eq!(parsed.editor_mode, EditorMode::SmartCuts);
        assert!(parsed.nle.video_clips.is_empty());
    }

    #[test]
    fn test_nle_multi_source_compose_render() {
        use crate::models::{
            AspectRatio, AudioSettings, CropSettings, EffectsSettings, LumetriPreset,
        };
        use crate::nle_models::{
            BlendMode, MediaAsset, MediaKind, NleClipColor, NleSequence, NleTextClip, TargetTrack,
        };
        use crate::nle_renderer::render_nle_sequence_internal;

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("mrz_nle_comp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();

        let v1_path = tdir.join("clip1.mp4");
        let v2_path = tdir.join("clip2.mp4");
        let img_path = tdir.join("overlay.png");

        for (p, freq) in [(&v1_path, "440"), (&v2_path, "660")] {
            let mut gen = Command::new(&ffmpeg);
            no_window(&mut gen);
            assert!(gen
                .args([
                    "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=2.0",
                    "-f", "lavfi", "-i", &format!("sine=frequency={freq}:sample_rate=48000:duration=2.0"),
                    "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-shortest", &p.to_string_lossy(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success());
        }

        // Create a real semi-transparent RGBA PNG overlay
        let img = image::RgbaImage::from_pixel(160, 160, image::Rgba([10, 132, 255, 190]));
        img.save(&img_path).unwrap();

        let mut seq = NleSequence::default();
        let id1 = seq.upsert_asset(MediaAsset {
            id: String::new(),
            path: v1_path.to_string_lossy().to_string(),
            filename: "clip1.mp4".into(),
            kind: MediaKind::Video,
            duration: 2.0,
            width: 640,
            height: 360,
            fps: 24.0,
            has_audio: true,
        });
        let id2 = seq.upsert_asset(MediaAsset {
            id: String::new(),
            path: v2_path.to_string_lossy().to_string(),
            filename: "clip2.mp4".into(),
            kind: MediaKind::Video,
            duration: 2.0,
            width: 640,
            height: 360,
            fps: 24.0,
            has_audio: true,
        });
        let id_img = seq.upsert_asset(MediaAsset {
            id: String::new(),
            path: img_path.to_string_lossy().to_string(),
            filename: "overlay.png".into(),
            kind: MediaKind::Image,
            duration: 5.0,
            width: 160,
            height: 160,
            fps: 0.0,
            has_audio: false,
        });

        seq.add_asset_to_track(&id1, TargetTrack::V1, Some(0.0));
        seq.add_asset_to_track(&id2, TargetTrack::V1, Some(2.0));
        seq.add_asset_to_track(&id_img, TargetTrack::V2, Some(0.5));
        seq.video_clips[2].source_end = 2.5;
        seq.video_clips[2].transform.scale = 0.45;
        seq.video_clips[2].transform.pos_x = 0.25;
        seq.video_clips[2].transform.pos_y = -0.2;
        seq.video_clips[2].transform.opacity = 0.72;
        seq.video_clips[2].transform.rotation_deg = 12.0;
        seq.video_clips[2].transform.blend_mode = BlendMode::Normal;
        seq.video_clips[0].color = NleClipColor {
            preset: LumetriPreset::TealOrange,
            exposure: 0.04,
            contrast: 1.12,
            saturation: 1.18,
            ..NleClipColor::default()
        };
        seq.text_clips.push(NleTextClip::default_at("tx1".into(), "FULL NLE V4".into(), 0.3, 3.0));

        let mut crop = CropSettings::default();
        crop.aspect_ratio = AspectRatio::Horizontal16x9;
        crop.fps = 30;

        let out_mp4 = tdir.join("nle_master.mp4");
        let job_id = format!("tnle{}", std::process::id());
        let (_nm, dur) = render_nle_sequence_internal(
            &job_id,
            &seq,
            &crop,
            &EffectsSettings::default(),
            &AudioSettings::default(),
            Some(&out_mp4),
            None,
            &mut |_, _| {},
        )
        .expect("render_nle_sequence_internal failed");

        assert!(out_mp4.is_file() && dur >= 3.8);
        let probed = probe_video(&out_mp4.to_string_lossy()).unwrap();
        assert_eq!(probed.width, 1920);
        assert_eq!(probed.height, 1080);

        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn test_nle_blend_screen_and_audio_track_mix() {
        use crate::models::{AspectRatio, AudioSettings, CropSettings, EffectsSettings};
        use crate::nle_models::{BlendMode, MediaAsset, MediaKind, NleSequence, TargetTrack};
        use crate::nle_renderer::render_nle_sequence_internal;

        let ffmpeg = find_ffmpeg().expect("Bundled ffmpeg.exe not found");
        let tdir = std::env::temp_dir().join(format!("mrz_nle_bl_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();

        let v1_path = tdir.join("base.mp4");
        let v2_path = tdir.join("glow.mp4");
        let a_path = tdir.join("music.wav");

        for p in [&v1_path, &v2_path] {
            let mut gen = Command::new(&ffmpeg);
            no_window(&mut gen);
            assert!(gen
                .args([
                    "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=1.8",
                    "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                    &p.to_string_lossy(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success());
        }
        let mut ag = Command::new(&ffmpeg);
        no_window(&mut ag);
        assert!(ag
            .args([
                "-y", "-f", "lavfi", "-i", "sine=frequency=220:sample_rate=48000:duration=1.8",
                "-c:a", "pcm_s16le", &a_path.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success());

        let mut seq = NleSequence::default();
        let id1 = seq.upsert_asset(MediaAsset {
            id: String::new(), path: v1_path.to_string_lossy().into(), filename: "base.mp4".into(),
            kind: MediaKind::Video, duration: 1.8, width: 640, height: 360, fps: 24.0, has_audio: false,
        });
        let id2 = seq.upsert_asset(MediaAsset {
            id: String::new(), path: v2_path.to_string_lossy().into(), filename: "glow.mp4".into(),
            kind: MediaKind::Video, duration: 1.8, width: 640, height: 360, fps: 24.0, has_audio: false,
        });
        let ida = seq.upsert_asset(MediaAsset {
            id: String::new(), path: a_path.to_string_lossy().into(), filename: "music.wav".into(),
            kind: MediaKind::Audio, duration: 1.8, width: 0, height: 0, fps: 0.0, has_audio: true,
        });

        seq.add_asset_to_track(&id1, TargetTrack::V1, Some(0.0));
        seq.add_asset_to_track(&id2, TargetTrack::V2, Some(0.0));
        seq.video_clips[1].transform.blend_mode = BlendMode::Screen;
        seq.video_clips[1].transform.opacity = 0.55;
        seq.add_asset_to_track(&ida, TargetTrack::A2, Some(0.0));

        let mut crop = CropSettings::default();
        crop.aspect_ratio = AspectRatio::Horizontal16x9;
        let out_mp4 = tdir.join("blend_out.mp4");
        let job_id = format!("tnleb{}", std::process::id());
        render_nle_sequence_internal(
            &job_id,
            &seq,
            &crop,
            &EffectsSettings::default(),
            &AudioSettings::default(),
            Some(&out_mp4),
            None,
            &mut |_, _| {},
        )
        .expect("NLE blend+audio render failed");

        assert!(out_mp4.is_file());
        let probed = probe_video(&out_mp4.to_string_lossy()).unwrap();
        assert!(probed.has_audio);

        let _ = std::fs::remove_dir_all(work_dir().join(&job_id));
        let _ = std::fs::remove_dir_all(&tdir);
    }
}

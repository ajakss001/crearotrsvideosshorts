/** Main application state and UI wiring for ShortCut Studio. */

import {
  analyzeHook,
  getHealth,
  getMusicBeats,
  getSfxList,
  getWaveform,
  openLocalVideo,
  openOutputFolder,
  pickLocalVideo,
  previewStreamerSwitches,
  startAnalyze,
  startRender,
  startTranscribe,
  subscribeJobEvents,
  uploadLut,
  uploadMusic,
  uploadVideo,
} from './api.js';
import { StreamerLayoutEditor } from './layout_editor.js';
import { StudioPlayer } from './player.js';
import { renderWordsEditor } from './subtitles.js';
import { StudioTimeline } from './timeline.js';

const state = {
  project: null,
  preset: 'talking',
  enableSubtitles: false,
  subtitlesEnabled: false,
  words: [],
  clips: [],
  activeClipId: null,
  subtitleStyle: {
    font_name: 'Montserrat ExtraBold',
    font_size: 68,
    position: 'bottom',
    x_pct: 0.5,
    y_pct: 0.82,
    box_width_pct: 0.86,
    rotation: 0.0,
    auto_fit: true,
    highlight_color: 'yellow',
    words_per_group: 3,
    pop_animation: true,
    viral_preset: 'default',
    auto_emoji: false,
    apply_scope: 'all',
    segment_overrides: [],
    letter_spacing: 0,
    text_animation: 'pop',
  },
  crop: {
    aspect_ratio: '9:16',
    mode: 'autotrack',
    x_offset: 0.0,
    y_offset: 0.0,
    zoom: 1.0,
    mirror: false,
    fps: 30,
    upscale_4k: false,
    upscale_sharpness: 0.35,
    streamer: {
      webcam_rect: { x: 0.02, y: 0.04, w: 0.30, h: 0.38 },
      content_rect: { x: 0.16, y: 0.04, w: 0.68, h: 0.92 },
      split_ratio: 0.38,
      smart_switch: true,
      transition_mode: 'smooth',
      transition_duration: 0.35,
      pause_sensitivity: 2.4,
    },
  },
  silence: {
    enabled: true,
    threshold_db: -35,
    min_duration: 0.45,
  },
  audio: {
    audio_preset: 'youtube_clear',
    loudnorm: true,
    voice_volume: 1.0,
    denoise: false,
    ducking: true,
    music_fade: true,
    music_id: null,
    music_volume: 0.12,
    music_stereo_width: 1.0,
    limiter_enabled: true,
    limiter_ceiling_db: -1.0,
    limiter_release_ms: 60,
    compressor_mode: 'soft',
    noise_gate_enabled: false,
    noise_gate_db: -42.0,
    deesser_amount: 0.25,
    eq_bass_db: 0.0,
    eq_mid_db: 0.0,
    eq_presence_db: 0.0,
    warmth: 0.0,
  },
  effects: {
    preset: 'pro_reels',
    color_grade: true,
    sharpen: true,
    motion_zoom: true,
    smart_zoom: false,
    vignette: false,
    fade_transitions: true,
    voice_enhance: true,
    blur_frame_border: true,
    speed: 1.0,
    speed_ramp: 'none',
    hook_vfx: 'none',
    capcut_filter: 'none',
    banner_text: '',
    banner_style: 'white_box',
    banner_font: 'Montserrat ExtraBold',
    banner_animation: 'fade_zoom',
    banner_color: '#FFFFFF',
    banner_stroke_color: '#000000',
    banner_stroke_width: 4,
    banner_letter_spacing: 0,
    banner_scale_pct: 100,
    banner_uppercase: false,
    banner_shadow: true,
    banner_x_pct: 0.5,
    banner_y_pct: 0.14,
    banner_width_pct: 0.86,
    banner_font_size: 44,
    banner_rotation: 0.0,
    banner_auto_fit: true,
    bloom_strength: 0.0,
    film_grain: 0.0,
    chromatic_aberration: 0.0,
    optical_flow_slowmo: false,
    lumetri: {
      preset: 'none',
      exposure: 0.0,
      contrast: 1.0,
      saturation: 1.0,
      temperature: 0.0,
      sharpness: 0.0,
      vignette_strength: 0.0,
      lut_id: null,
    },
    sfx_markers: [],
  },
  trailer: {
    merge_clips: false,
    transition: 'dip_black',
    transition_duration: 0.35,
    beat_sync: false,
    auto_sfx: false,
    lowpass_intro: false,
    intro_title: '',
    outro_title: '',
  },
};

const history = { past: [], future: [] };

function showToast(message, kind = 'info') {
  const container = $('toastContainer');
  if (!container) return;
  const item = document.createElement('div');
  item.className = `toast-item ${kind === 'error' ? 'error' : ''}`;
  item.textContent = message;
  container.appendChild(item);
  setTimeout(() => {
    item.remove();
  }, 3200);
}

function cloneSnapshot() {
  return JSON.parse(
    JSON.stringify({
      clips: state.clips,
      activeClipId: state.activeClipId,
      words: state.words,
      subtitleStyle: state.subtitleStyle,
      crop: state.crop,
      silence: state.silence,
      audio: state.audio,
      effects: state.effects,
    })
  );
}

function pushHistory() {
  history.past.push(cloneSnapshot());
  if (history.past.length > 40) history.past.shift();
  history.future = [];
}

function applySnapshot(snap) {
  if (!snap) return;
  state.clips = snap.clips;
  state.activeClipId = snap.activeClipId;
  state.words = snap.words;
  state.subtitleStyle = snap.subtitleStyle;
  state.crop = snap.crop;
  state.silence = snap.silence;
  state.audio = snap.audio;
  state.effects = snap.effects;
  syncInspectorFromState();
  renderClipsList();
  refreshWordsEditor();
  renderSfxMarkersList();
  const c = getActiveClip();
  if (c) selectClip(c.id, true);
}

function undo() {
  if (!history.past.length) return;
  history.future.push(cloneSnapshot());
  applySnapshot(history.past.pop());
}

function redo() {
  if (!history.future.length) return;
  history.past.push(cloneSnapshot());
  applySnapshot(history.future.pop());
}

const $ = (id) => document.getElementById(id);

let timeline = null;

const player = new StudioPlayer(
  {
    mainVideo: $('mainVideo'),
    bgBlurVideo: $('bgBlurVideo'),
    streamerTopPane: $('streamerTopPane'),
    streamerBotPane: $('streamerBotPane'),
    splitDividerHandle: $('splitDividerHandle'),
    previewFrame: $('previewFrame'),
    snapGuideX: $('snapGuideX'),
    snapGuideY: $('snapGuideY'),
    autotrackGuide: $('autotrackGuide'),
    bannerOverlay: $('bannerOverlay'),
    subtitleOverlay: $('subtitleOverlay'),
    timeReadout: $('timeReadout'),
    chkLoopClip: $('chkLoopClip'),
    cropModeBadge: $('cropModeBadge'),
  },
  () => ({
    ...state,
    words: state.subtitlesEnabled ? state.words : [],
    activeClip: getActiveClip(),
  }),
  {
    onOffsetDrag: (newOffset) => {
      state.crop.x_offset = newOffset;
      $('cropXOffset').value = String(newOffset);
      $('cropXVal').textContent = newOffset.toFixed(2);
      player.applyCropPreview();
    },
    onSplitDrag: (ratio, commit) => {
      state.crop.streamer.split_ratio = ratio;
      $('streamerSplitRatio').value = String(Math.round(ratio * 100));
      $('streamerSplitVal').textContent = String(Math.round(ratio * 100));
      player.applyCropPreview();
      if (commit) pushHistory();
    },
    onOverlayTransform: (ev) => {
      if (ev.commit) {
        pushHistory();
        return;
      }
      if (ev.target === 'banner') {
        if (typeof ev.x_pct === 'number') state.effects.banner_x_pct = ev.x_pct;
        if (typeof ev.y_pct === 'number') state.effects.banner_y_pct = ev.y_pct;
        if (typeof ev.font_size === 'number') {
          state.effects.banner_font_size = ev.font_size;
          $('fxBannerSize').value = String(ev.font_size);
          $('bannerSizeVal').textContent = String(ev.font_size);
        }
        player.applyCropPreview();
      } else if (ev.target === 'subtitle') {
        if (state.subtitleStyle.apply_scope === 'segment' && ev.group_index >= 0) {
          let ov = state.subtitleStyle.segment_overrides.find((o) => o.group_index === ev.group_index);
          if (!ov) {
            ov = {
              group_index: ev.group_index,
              x_pct: state.subtitleStyle.x_pct,
              y_pct: state.subtitleStyle.y_pct,
              font_size: null,
              rotation: state.subtitleStyle.rotation,
            };
            state.subtitleStyle.segment_overrides.push(ov);
          }
          if (typeof ev.x_pct === 'number') ov.x_pct = ev.x_pct;
          if (typeof ev.y_pct === 'number') ov.y_pct = ev.y_pct;
          if (typeof ev.font_size === 'number') ov.font_size = ev.font_size;
        } else {
          state.subtitleStyle.position = 'custom';
          if (typeof ev.x_pct === 'number') state.subtitleStyle.x_pct = ev.x_pct;
          if (typeof ev.y_pct === 'number') state.subtitleStyle.y_pct = ev.y_pct;
          if (typeof ev.font_size === 'number') {
            state.subtitleStyle.font_size = ev.font_size;
            $('subSize').value = String(ev.font_size);
            $('subSizeVal').textContent = String(ev.font_size);
          }
          document.querySelectorAll('#subPosGroup .seg-btn').forEach((b) => {
            b.classList.toggle('active', b.dataset.val === 'custom');
          });
        }
      }
    },
    onTick: (t) => {
      if (timeline && state.project) {
        timeline.updateState({
          currentTime: t,
          duration: state.project.duration,
          activeClip: getActiveClip(),
          clips: state.clips,
          sfxMarkers: state.effects.sfx_markers,
        });
      }
      layoutEditor?.syncVideoTime(t);
    },
  }
);

const layoutEditor = new StreamerLayoutEditor(
  {
    panel: $('streamerLayoutPanel'),
    container: $('layoutEditorBox'),
    sourceVideo: $('layoutSourceVideo'),
    webcamBox: $('webcamRectBox'),
    contentBox: $('contentRectBox'),
  },
  () => state.crop.streamer,
  (rectKey, nextRect, commit) => {
    state.crop.streamer[rectKey] = nextRect;
    player.applyCropPreview();
    if (commit) pushHistory();
  }
);

function getActiveClip() {
  return state.clips.find((c) => c.id === state.activeClipId) || null;
}

async function initHealth() {
  const badge = $('healthBadge');
  try {
    const h = await getHealth();
    if (h.ffmpeg_ok) {
      badge.textContent = h.cuda_available ? 'FFmpeg ✓ • CUDA GPU ✓' : 'FFmpeg ✓ • CPU int8';
      badge.className = 'pill pill-ok';
    } else {
      badge.textContent = 'FFmpeg не найден!';
      badge.className = 'pill pill-err';
    }
  } catch {
    badge.textContent = 'Сервер недоступен';
    badge.className = 'pill pill-err';
  }
}

function applyPresetDefaults(preset) {
  state.preset = preset;
  if (preset === 'gameplay') {
    state.crop.aspect_ratio = '9:16';
    state.crop.mode = 'center';
    state.silence.enabled = false;
    state.trailer.merge_clips = false;
  } else if (preset === 'streamer') {
    state.crop.aspect_ratio = '9:16';
    state.crop.mode = 'streamer_layout';
    state.silence.enabled = false;
    state.trailer.merge_clips = false;
  } else if (preset === 'trailer') {
    state.crop.aspect_ratio = '2.39:1';
    state.crop.mode = 'center';
    state.silence.enabled = false;
    state.trailer.merge_clips = true;
    state.trailer.transition = 'dip_black';
    state.trailer.auto_sfx = true;
    state.trailer.lowpass_intro = true;
    state.effects.preset = 'cinema';
    state.effects.bloom_strength = 0.35;
    state.effects.film_grain = 0.22;
    state.effects.lumetri.preset = 'teal_orange';
  } else {
    state.crop.aspect_ratio = '9:16';
    state.crop.mode = 'autotrack';
    state.silence.enabled = true;
    state.trailer.merge_clips = false;
  }
  $('btnRenderClips').textContent = state.trailer.merge_clips ? '🎬 Собрать AAA Трейлер' : '⚡ Сгенерировать клипы';
  syncInspectorFromState();
}

function syncInspectorFromState() {
  $('silenceEnabled').checked = state.silence.enabled;
  $('cropXOffset').value = String(state.crop.x_offset);
  $('cropXVal').textContent = state.crop.x_offset.toFixed(2);
  $('cropYOffset').value = String(state.crop.y_offset);
  $('cropYVal').textContent = state.crop.y_offset.toFixed(2);
  $('cropZoom').value = String(state.crop.zoom);
  $('cropZoomVal').textContent = state.crop.zoom.toFixed(2);
  $('cropMirror').checked = state.crop.mirror;
  $('cropUpscale4k').checked = Boolean(state.crop.upscale_4k);
  $('cropUpscaleSharp').value = String(state.crop.upscale_sharpness ?? 0.35);
  $('cropUpscaleSharpVal').textContent = Number(state.crop.upscale_sharpness ?? 0.35).toFixed(2);
  $('upscaleSharpRow').classList.toggle('hidden', !state.crop.upscale_4k);
  if (state.crop.upscale_4k) state.crop.fps = 60;

  document.querySelectorAll('#cropFpsGroup .seg-btn').forEach((btn) => {
    const is30 = btn.dataset.val === '30';
    btn.disabled = Boolean(state.crop.upscale_4k && is30);
    btn.classList.toggle('active', Number(btn.dataset.val) === Number(state.crop.fps));
  });

  $('fxSmartZoom').checked = state.effects.smart_zoom;
  $('fxSpeedRamp').value = state.effects.speed_ramp;
  $('fxHookVfx').value = state.effects.hook_vfx;
  $('fxBloom').value = String(Math.round((state.effects.bloom_strength || 0) * 100));
  $('bloomVal').textContent = String(Math.round((state.effects.bloom_strength || 0) * 100));
  $('fxGrain').value = String(Math.round((state.effects.film_grain || 0) * 100));
  $('grainVal').textContent = String(Math.round((state.effects.film_grain || 0) * 100));
  $('fxChroma').value = String(Math.round((state.effects.chromatic_aberration || 0) * 100));
  $('chromaVal').textContent = String(Math.round((state.effects.chromatic_aberration || 0) * 100));
  $('fxOpticalFlow').checked = Boolean(state.effects.optical_flow_slowmo);
  $('fxBannerText').value = state.effects.banner_text;
  $('fxBannerStyle').value = state.effects.banner_style;
  $('fxBannerFont').value = state.effects.banner_font;
  $('fxBannerAnim').value = state.effects.banner_animation;
  $('fxBannerColor').value = state.effects.banner_color;
  $('fxBannerStrokeColor').value = state.effects.banner_stroke_color;
  $('fxBannerStrokeW').value = String(state.effects.banner_stroke_width);
  $('bannerStrokeWVal').textContent = String(state.effects.banner_stroke_width);
  $('fxBannerScale').value = String(state.effects.banner_scale_pct);
  $('bannerScaleVal').textContent = String(state.effects.banner_scale_pct);
  $('fxBannerSpacing').value = String(state.effects.banner_letter_spacing);
  $('bannerSpacingVal').textContent = String(state.effects.banner_letter_spacing);
  $('fxBannerUpper').checked = Boolean(state.effects.banner_uppercase);
  $('fxBannerShadow').checked = Boolean(state.effects.banner_shadow);
  $('subSpacing').value = String(state.subtitleStyle.letter_spacing);
  $('subSpacingVal').textContent = String(state.subtitleStyle.letter_spacing);
  $('subTextAnim').value = state.subtitleStyle.text_animation;
  $('trailerMerge').checked = Boolean(state.trailer.merge_clips);
  $('trailerSettingsBox').classList.toggle('hidden', !state.trailer.merge_clips);
  $('trailerTransition').value = state.trailer.transition;
  $('trailerTransDur').value = String(state.trailer.transition_duration);
  $('trailerTransDurVal').textContent = Number(state.trailer.transition_duration).toFixed(2);
  $('trailerBeatSync').checked = Boolean(state.trailer.beat_sync);
  $('trailerAutoSfx').checked = Boolean(state.trailer.auto_sfx);
  $('trailerLowpassIntro').checked = Boolean(state.trailer.lowpass_intro);
  $('trailerIntroTitle').value = state.trailer.intro_title;
  $('trailerOutroTitle').value = state.trailer.outro_title;
  document.querySelectorAll('#aspectRatioGroup .seg-btn').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.val === state.crop.aspect_ratio);
  });
  $('fxBannerSize').value = String(state.effects.banner_font_size);
  $('bannerSizeVal').textContent = String(state.effects.banner_font_size);
  $('fxBannerWidth').value = String(Math.round(state.effects.banner_width_pct * 100));
  $('bannerWidthVal').textContent = String(Math.round(state.effects.banner_width_pct * 100));
  $('fxBannerRot').value = String(state.effects.banner_rotation);
  $('bannerRotVal').textContent = String(state.effects.banner_rotation);

  const lum = state.effects.lumetri;
  $('lumetriPreset').value = lum.preset;
  $('lumetriExposure').value = String(lum.exposure);
  $('lumExpVal').textContent = lum.exposure.toFixed(2);
  $('lumetriContrast').value = String(lum.contrast);
  $('lumConVal').textContent = lum.contrast.toFixed(2);
  $('lumetriSaturation').value = String(lum.saturation);
  $('lumSatVal').textContent = lum.saturation.toFixed(2);
  $('lumetriTemp').value = String(lum.temperature);
  $('lumTempVal').textContent = lum.temperature.toFixed(2);
  $('lumetriSharp').value = String(lum.sharpness);
  $('lumSharpVal').textContent = lum.sharpness.toFixed(2);
  $('lumetriVig').value = String(lum.vignette_strength);
  $('lumVigVal').textContent = lum.vignette_strength.toFixed(2);

  // Sync Pro Audio Studio
  const au = state.audio;
  $('audioPreset').value = au.audio_preset || 'youtube_clear';
  $('audioLimiter').checked = au.limiter_enabled !== false;
  $('limiterControls').classList.toggle('hidden', !au.limiter_enabled);
  $('limiterCeiling').value = String(au.limiter_ceiling_db ?? -1.0);
  $('limiterCeilingVal').textContent = Number(au.limiter_ceiling_db ?? -1.0).toFixed(1);
  $('limiterRelease').value = String(au.limiter_release_ms ?? 60);
  $('limiterReleaseVal').textContent = String(au.limiter_release_ms ?? 60);
  document.querySelectorAll('#compressorModeGroup .seg-btn').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.val === (au.compressor_mode || 'soft'));
  });
  $('eqBass').value = String(au.eq_bass_db ?? 0);
  $('eqBassVal').textContent = Number(au.eq_bass_db ?? 0).toFixed(1);
  $('eqMid').value = String(au.eq_mid_db ?? 0);
  $('eqMidVal').textContent = Number(au.eq_mid_db ?? 0).toFixed(1);
  $('eqPresence').value = String(au.eq_presence_db ?? 0);
  $('eqPresenceVal').textContent = Number(au.eq_presence_db ?? 0).toFixed(1);
  $('audioDeesser').value = String(Math.round((au.deesser_amount ?? 0.25) * 100));
  $('deesserVal').textContent = String(Math.round((au.deesser_amount ?? 0.25) * 100));
  $('audioWarmth').value = String(Math.round((au.warmth ?? 0) * 100));
  $('warmthVal').textContent = String(Math.round((au.warmth ?? 0) * 100));
  $('audioNoiseGate').checked = Boolean(au.noise_gate_enabled);
  $('noiseGateRow').classList.toggle('hidden', !au.noise_gate_enabled);
  $('noiseGateDb').value = String(au.noise_gate_db ?? -42);
  $('noiseGateDbVal').textContent = String(au.noise_gate_db ?? -42);
  $('musicStereoWidth').value = String(au.music_stereo_width ?? 1.0);
  $('musicStereoVal').textContent = Number(au.music_stereo_width ?? 1.0).toFixed(2);
  $('audioLoudnorm').checked = Boolean(au.loudnorm);
  $('audioDenoise').checked = Boolean(au.denoise);
  $('audioDucking').checked = Boolean(au.ducking);
  $('audioMusicFade').checked = Boolean(au.music_fade);
  player.applyAudioSettings();

  const panMode = ['center', 'zoom_pan', 'split_top'].includes(state.crop.mode);
  $('xOffsetRow').classList.toggle('hidden', !panMode);
  $('yOffsetRow').classList.toggle('hidden', !panMode);
  $('zoomRow').classList.toggle('hidden', !['center', 'zoom_pan'].includes(state.crop.mode));

  const isStreamer = state.crop.mode === 'streamer_layout';
  $('streamerLayoutPanel').classList.toggle('hidden', !isStreamer);
  if (state.crop.streamer) {
    const stCfg = state.crop.streamer;
    $('streamerSplitRatio').value = String(Math.round(stCfg.split_ratio * 100));
    $('streamerSplitVal').textContent = String(Math.round(stCfg.split_ratio * 100));
    $('streamerSmartSwitch').checked = Boolean(stCfg.smart_switch);
    $('streamerSmartOptions').classList.toggle('hidden', !stCfg.smart_switch);
    $('streamerTransDur').value = String(stCfg.transition_duration);
    $('streamerTransDurVal').textContent = Number(stCfg.transition_duration).toFixed(2);
    $('streamerTransDurRow').classList.toggle('hidden', stCfg.transition_mode !== 'smooth');
    $('streamerPauseSens').value = String(stCfg.pause_sensitivity);
    $('streamerPauseSensVal').textContent = Number(stCfg.pause_sensitivity).toFixed(1);
    document.querySelectorAll('#streamerTransMode .seg-btn').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.val === stCfg.transition_mode);
    });
    layoutEditor.syncFromState();
  }

  document.querySelectorAll('#cropModeGroup .seg-btn').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.val === state.crop.mode);
  });
  player.applyCropPreview();
}

/* ---------- Screen 1: Upload & Analyze ---------- */

function setLoadedProject(proj) {
  state.project = proj;
  $('dropTitle').textContent = `✅ ${proj.filename}`;
  $('dropSub').textContent = `${proj.width}×${proj.height} • ${proj.fps} FPS • ${proj.duration.toFixed(1)} сек`;
  $('btnStartAnalyze').disabled = false;
  $('projectBadge').textContent = proj.filename;
  $('projectBadge').classList.remove('hidden');
}

async function handleSelectedFile(file) {
  if (!file) return;
  $('dropTitle').textContent = `Загрузка: ${file.name}...`;
  $('dropSub').textContent = 'Анализируем метаданные видео...';
  $('btnStartAnalyze').disabled = true;

  try {
    const proj = await uploadVideo(file);
    setLoadedProject(proj);
  } catch (err) {
    $('dropTitle').textContent = 'Ошибка загрузки файла';
    $('dropSub').textContent = err.message;
  }
}

function setupUploadScreen() {
  const dz = $('dropZone');
  const fi = $('videoFileInput');

  dz.addEventListener('click', () => fi.click());
  fi.addEventListener('change', () => {
    if (fi.files[0]) handleSelectedFile(fi.files[0]);
  });

  dz.addEventListener('dragover', (e) => {
    e.preventDefault();
    dz.classList.add('drag-over');
  });
  dz.addEventListener('dragleave', () => dz.classList.remove('drag-over'));
  dz.addEventListener('drop', (e) => {
    e.preventDefault();
    dz.classList.remove('drag-over');
    if (e.dataTransfer.files[0]) handleSelectedFile(e.dataTransfer.files[0]);
  });

  $('btnPickLocal').addEventListener('click', async () => {
    $('btnPickLocal').disabled = true;
    $('dropTitle').textContent = 'Открытие окна выбора файла...';
    $('dropSub').textContent = 'Выберите видео в окне Windows (копирование не требуется)';
    try {
      const proj = await pickLocalVideo();
      setLoadedProject(proj);
    } catch (err) {
      $('dropTitle').textContent = 'Файл не открыт';
      $('dropSub').textContent = err.message;
    } finally {
      $('btnPickLocal').disabled = false;
    }
  });

  $('btnOpenLocalPath').addEventListener('click', async () => {
    const pathVal = $('localVideoPath').value.trim();
    if (!pathVal) return;
    $('btnOpenLocalPath').disabled = true;
    $('dropTitle').textContent = 'Чтение файла с диска...';
    $('dropSub').textContent = pathVal;
    try {
      const proj = await openLocalVideo(pathVal);
      setLoadedProject(proj);
    } catch (err) {
      $('dropTitle').textContent = 'Ошибка открытия файла';
      $('dropSub').textContent = err.message;
    } finally {
      $('btnOpenLocalPath').disabled = false;
    }
  });

  document.querySelectorAll('.preset-card').forEach((card) => {
    card.addEventListener('click', () => {
      document.querySelectorAll('.preset-card').forEach((c) => c.classList.remove('active'));
      card.classList.add('active');
      card.querySelector('input').checked = true;
      applyPresetDefaults(card.dataset.preset);
    });
  });

  const syncWhisperSetupVisibility = () => {
    const enabled = $('enableSubtitles').checked;
    state.enableSubtitles = enabled;
    $('whisperOptionsBox').classList.toggle('hidden', !enabled);
    $('whisperSkipHint').classList.toggle('hidden', enabled);
  };
  $('enableSubtitles').checked = state.enableSubtitles;
  syncWhisperSetupVisibility();
  $('enableSubtitles').addEventListener('change', syncWhisperSetupVisibility);

  $('llmProvider').addEventListener('change', (e) => {
    const prov = e.target.value;
    document.querySelectorAll('.llm-field').forEach((el) => {
      const allowed = (el.dataset.for || '').split(' ');
      el.classList.toggle('hidden', !allowed.includes(prov));
    });
    if (prov === 'openai') $('llmModel').value = 'gpt-4o-mini';
    if (prov === 'gemini') $('llmModel').value = 'gemini-2.0-flash';
    if (prov === 'ollama') $('llmModel').value = 'llama3.1';
  });

  $('btnStartAnalyze').addEventListener('click', async () => {
    if (!state.project) return;
    $('btnStartAnalyze').disabled = true;
    $('analyzeProgressBox').classList.remove('hidden');
    $('stepTranscribe').className = 'pipe-step active';
    $('stepHighlights').className = 'pipe-step';
    $('stepStudio').className = 'pipe-step';

    const payload = {
      project_id: state.project.project_id,
      preset: state.preset === 'gameplay' ? 'gameplay' : (state.preset === 'trailer' ? 'trailer' : 'talking'),
      enable_subtitles: state.enableSubtitles,
      model_size: $('whisperModel').value,
      language: $('whisperLang').value,
      llm: {
        provider: $('llmProvider').value,
        base_url: $('llmBaseUrl').value.trim(),
        model: $('llmModel').value.trim(),
        api_key: $('llmApiKey').value.trim(),
      },
    };

    if (!state.enableSubtitles) {
      $('stepTranscribe').textContent = '1. Без субтитров (пропущено)';
      $('stepTranscribe').className = 'pipe-step done';
      $('stepHighlights').className = 'pipe-step active';
    } else {
      $('stepTranscribe').textContent = '1. Транскрибация';
    }

    try {
      const jobId = await startAnalyze(payload);
      const res = await subscribeJobEvents(jobId, (ev) => {
        $('analyzeProgressBar').style.width = `${ev.progress || 0}%`;
        $('analyzeProgressMsg').textContent = ev.message || '';
        if (ev.stage === 'highlights') {
          $('stepTranscribe').className = 'pipe-step done';
          $('stepHighlights').className = 'pipe-step active';
        }
      });

      $('stepTranscribe').className = 'pipe-step done';
      $('stepHighlights').className = 'pipe-step done';
      $('stepStudio').className = 'pipe-step active';

      state.words = res.words || [];
      state.subtitlesEnabled = Boolean(state.words.length > 0 && state.enableSubtitles);
      $('chkRenderSubtitles').checked = state.subtitlesEnabled;
      state.clips = res.clips || [];
      openStudio();
    } catch (err) {
      $('analyzeProgressMsg').textContent = `Ошибка: ${err.message}`;
      $('btnStartAnalyze').disabled = false;
    }
  });
}

/* ---------- Screen 2: Studio ---------- */

async function openStudio() {
  $('screenUpload').classList.add('hidden');
  $('screenStudio').classList.remove('hidden');
  $('btnNewProject').classList.remove('hidden');
  $('btnPresetsMenu')?.classList.remove('hidden');
  $('btnExportTop')?.classList.remove('hidden');

  player.loadSource(state.project.media_url);
  layoutEditor.loadSource(state.project.media_url);
  syncInspectorFromState();

  if (timeline) {
    timeline.setHeatmap([]);
    timeline.updateState({
      currentTime: 0,
      duration: state.project.duration,
      activeClip: getActiveClip(),
      clips: state.clips,
      sfxMarkers: state.effects.sfx_markers,
    });
  }

  if (state.clips.length) {
    selectClip(state.clips[0].id);
  } else {
    renderClipsList();
    refreshWordsEditor();
  }

  try {
    const wf = await getWaveform(state.project.project_id, 500);
    if (timeline && wf?.peaks) timeline.setWaveform(wf.peaks);
  } catch {
    // Non-fatal if waveform fails
  }
}

function selectClip(clipId, skipSeek = false) {
  state.activeClipId = clipId;
  const clip = getActiveClip();
  renderClipsList();

  if (!clip) return;
  $('activeClipTitle').textContent = `${clip.title} (${(clip.end - clip.start).toFixed(1)} сек)`;

  const maxDur = state.project ? state.project.duration : 60;
  $('rangeStart').max = String(maxDur);
  $('rangeEnd').max = String(maxDur);
  $('rangeStart').value = String(clip.start);
  $('numStart').value = String(clip.start);
  $('rangeEnd').value = String(clip.end);
  $('numEnd').value = String(clip.end);

  if (!skipSeek) player.seekTo(clip.start);
  refreshWordsEditor();
  if (timeline) {
    timeline.updateState({
      currentTime: skipSeek ? $('mainVideo').currentTime : clip.start,
      duration: maxDur,
      activeClip: clip,
      clips: state.clips,
      sfxMarkers: state.effects.sfx_markers,
    });
  }
}

let _dragClipIdx = null;

function renderClipsList() {
  const listEl = $('clipsList');
  listEl.innerHTML = '';

  state.clips.forEach((clip, idx) => {
    const card = document.createElement('div');
    card.className = `clip-card ${clip.id === state.activeClipId ? 'active' : ''}`;
    card.draggable = true;
    card.addEventListener('dragstart', () => {
      _dragClipIdx = idx;
      card.classList.add('dragging');
    });
    card.addEventListener('dragend', () => {
      _dragClipIdx = null;
      card.classList.remove('dragging');
      document.querySelectorAll('.clip-card.drag-over').forEach((el) => el.classList.remove('drag-over'));
    });
    card.addEventListener('dragover', (e) => {
      e.preventDefault();
      if (_dragClipIdx !== null && _dragClipIdx !== idx) card.classList.add('drag-over');
    });
    card.addEventListener('dragleave', () => card.classList.remove('drag-over'));
    card.addEventListener('drop', (e) => {
      e.preventDefault();
      card.classList.remove('drag-over');
      if (_dragClipIdx === null || _dragClipIdx === idx) return;
      const [moved] = state.clips.splice(_dragClipIdx, 1);
      state.clips.splice(idx, 0, moved);
      _dragClipIdx = null;
      renderClipsList();
      timeline?.updateState({ clips: state.clips, activeClip: getActiveClip() });
    });

    card.addEventListener('click', (e) => {
      if (e.target.tagName === 'INPUT' || e.target.classList.contains('clip-del')) return;
      selectClip(clip.id);
    });

    const top = document.createElement('div');
    top.className = 'clip-top';

    const chk = document.createElement('input');
    chk.type = 'checkbox';
    chk.checked = clip.selected;
    chk.title = 'Включить клип в рендер';
    chk.addEventListener('change', () => {
      clip.selected = chk.checked;
    });

    const title = document.createElement('span');
    title.className = 'clip-title';
    title.textContent = clip.title;

    const score = document.createElement('span');
    score.className = 'clip-score';
    score.textContent = `★ ${clip.score}`;

    const delBtn = document.createElement('button');
    delBtn.className = 'clip-del';
    delBtn.textContent = '✕';
    delBtn.title = 'Удалить клип';
    delBtn.addEventListener('click', () => {
      state.clips = state.clips.filter((c) => c.id !== clip.id);
      if (state.activeClipId === clip.id) {
        selectClip(state.clips[0]?.id || null);
      } else {
        renderClipsList();
      }
    });

    top.append(chk, title, score, delBtn);

    const meta = document.createElement('div');
    meta.className = 'clip-meta';
    meta.innerHTML = `<span>${clip.start.toFixed(1)}s — ${clip.end.toFixed(1)}s</span><span>${(clip.end - clip.start).toFixed(1)} сек</span>`;

    const reason = document.createElement('div');
    reason.className = 'clip-reason';
    reason.textContent = clip.reason || '';

    card.append(top, meta, reason);
    listEl.appendChild(card);
  });
}

function refreshWordsEditor() {
  const hasWords = state.words.length > 0;
  $('noWordsBox').classList.toggle('hidden', hasWords);
  $('wordsEditorHint').classList.toggle('hidden', !hasWords);
  $('wordsEditor').classList.toggle('hidden', !hasWords);

  renderWordsEditor(
    $('wordsEditor'),
    $('wordsCountLabel'),
    state.words,
    getActiveClip(),
    $('chkShowAllWords').checked,
    (sec) => player.seekTo(sec),
    (idx, newText) => {
      if (state.words[idx]) {
        state.words[idx].word = newText;
      }
    }
  );
}

function updateActiveClipBounds(newStart, newEnd) {
  const clip = getActiveClip();
  if (!clip || !state.project) return;
  const maxDur = state.project.duration;
  const s = Math.max(0, Math.min(maxDur - 0.5, Number(newStart)));
  const e = Math.max(s + 0.5, Math.min(maxDur, Number(newEnd)));
  clip.start = Number(s.toFixed(2));
  clip.end = Number(e.toFixed(2));

  $('rangeStart').value = String(clip.start);
  $('numStart').value = String(clip.start);
  $('rangeEnd').value = String(clip.end);
  $('numEnd').value = String(clip.end);
  $('activeClipTitle').textContent = `${clip.title} (${(clip.end - clip.start).toFixed(1)} сек)`;

  renderClipsList();
  refreshWordsEditor();
}

function setupSegmented(containerId, onSelect) {
  const box = $(containerId);
  box.querySelectorAll('.seg-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      box.querySelectorAll('.seg-btn').forEach((b) => b.classList.remove('active'));
      btn.classList.add('active');
      onSelect(btn.dataset.val);
    });
  });
}

function renderSfxMarkersList() {
  const el = $('sfxMarkersList');
  if (!el) return;
  if (!state.effects.sfx_markers.length) {
    el.innerHTML = '<div class="muted-small">SFX на таймлайне пока не добавлены.</div>';
    return;
  }
  el.innerHTML = '';
  for (const m of state.effects.sfx_markers) {
    const chip = document.createElement('span');
    chip.className = 'sfx-marker-chip';
    chip.innerHTML = `🔊 ${m.name} @ ${m.time.toFixed(1)}s <button type="button" title="Удалить">✕</button>`;
    chip.querySelector('button').addEventListener('click', () => {
      pushHistory();
      state.effects.sfx_markers = state.effects.sfx_markers.filter((x) => x.id !== m.id);
      renderSfxMarkersList();
      timeline?.setSfxMarkers(state.effects.sfx_markers);
    });
    el.appendChild(chip);
  }
}

function razorSplitActiveClip() {
  const clip = getActiveClip();
  if (!clip || !state.project) return;
  const t = Number(($('mainVideo').currentTime || 0).toFixed(2));
  if (t <= clip.start + 0.4 || t >= clip.end - 0.4) {
    alert('Поставьте ползунок внутрь текущего клипа (минимум 0.4с от краёв), чтобы разрезать.');
    return;
  }
  pushHistory();
  const oldEnd = clip.end;
  clip.end = t;
  const newClip = {
    id: `split_${Date.now()}`,
    title: `${clip.title} (ч.2)`,
    start: t,
    end: oldEnd,
    score: clip.score,
    reason: 'Разрезано инструментом Бритва (C)',
    selected: true,
  };
  const idx = state.clips.findIndex((c) => c.id === clip.id);
  state.clips.splice(idx + 1, 0, newClip);
  updateActiveClipBounds(clip.start, clip.end);
}

async function initSfxCatalog() {
  const container = $('sfxCatalogList');
  if (!container) return;
  try {
    const res = await getSfxList();
    container.innerHTML = '';
    for (const item of res.items || []) {
      const row = document.createElement('div');
      row.className = 'sfx-item-row';
      row.innerHTML = `
        <span class="sfx-label">${item.label}</span>
        <div class="sfx-btns">
          <button type="button" class="btn btn-xs btn-ghost sfx-play" title="Прослушать">▶</button>
          <button type="button" class="btn btn-xs btn-secondary sfx-add" title="Добавить на текущую позицию ползунка">+ Таймлайн</button>
        </div>
      `;
      row.querySelector('.sfx-play').addEventListener('click', () => {
        const audio = new Audio(item.preview_url);
        audio.play().catch(() => {});
      });
      row.querySelector('.sfx-add').addEventListener('click', () => {
        if (!state.project) return;
        pushHistory();
        const t = Number(($('mainVideo').currentTime || 0).toFixed(2));
        state.effects.sfx_markers.push({
          id: `sfx_${Date.now()}_${Math.random().toString(16).slice(2, 6)}`,
          name: item.id,
          time: t,
          volume: 0.8,
        });
        renderSfxMarkersList();
        timeline?.setSfxMarkers(state.effects.sfx_markers);
      });
      container.appendChild(row);
    }
  } catch {
    // ignore
  }
}

function renderHookAudit(data) {
  $('hookResultsBox').classList.remove('hidden');
  const sc = Number(data.hook_score || 0);
  const circle = $('hookScoreCircle');
  circle.textContent = String(sc);
  circle.className = `hook-score-circle ${sc >= 75 ? 'good' : sc >= 50 ? 'mid' : 'low'}`;

  const bd = data.breakdown || {};
  $('hbarAudio').style.width = `${bd.audio || 0}%`;
  $('hvalAudio').textContent = String(bd.audio || 0);
  $('hbarVisual').style.width = `${bd.visual || 0}%`;
  $('hvalVisual').textContent = String(bd.visual || 0);
  $('hbarNlp').style.width = `${bd.nlp || 0}%`;
  $('hvalNlp').textContent = String(bd.nlp || 0);

  const m = data.metrics || {};
  $('hookMetricsGrid').innerHTML = `
    <div class="hm-pill">Тишина в начале: <strong>${m.leading_silence_sec ?? 0}s</strong></div>
    <div class="hm-pill">Темп речи: <strong>${m.speech_wps ?? 0} сл/с</strong></div>
    <div class="hm-pill">Лицо в кадре: <strong>${m.face_in_hook ? 'Да' : 'Нет'}</strong></div>
    <div class="hm-pill">Яркость: <strong>${m.avg_brightness ?? 0}</strong></div>
  `;

  if (timeline && data.heatmap) {
    timeline.setHeatmap(data.heatmap);
  }

  const list = $('hookSuggestionsList');
  list.innerHTML = '';
  if (!(data.suggestions || []).length) {
    list.innerHTML = '<div class="muted-small">Отлично! Критических проблем удержания не найдено.</div>';
    return;
  }
  for (const sug of data.suggestions) {
    const card = document.createElement('div');
    card.className = `sug-card sev-${sug.severity || 'medium'}`;
    card.innerHTML = `
      <div class="sug-title">${sug.title}</div>
      <div class="sug-detail">${sug.detail}</div>
      <button type="button" class="btn btn-xs btn-primary">${sug.action_label}</button>
    `;
    card.querySelector('button').addEventListener('click', () => {
      pushHistory();
      const clip = getActiveClip();
      if (sug.action === 'trim_start' && clip) {
        updateActiveClipBounds(Number(sug.value), clip.end);
      } else if (sug.action === 'enable_smart_zoom') {
        state.effects.smart_zoom = true;
        $('fxSmartZoom').checked = true;
      } else if (sug.action === 'add_hook_banner') {
        state.effects.banner_text = String(sug.value || 'Watch this...');
        $('fxBannerText').value = state.effects.banner_text;
        player.applyCropPreview();
      } else if (sug.action === 'enable_jump_cut') {
        state.silence.enabled = true;
        $('silenceEnabled').checked = true;
      } else if (sug.action === 'boost_exposure') {
        state.effects.lumetri.exposure = Number(sug.value || 0.12);
        syncInspectorFromState();
      }
      card.querySelector('button').textContent = '✓ Применено';
      card.querySelector('button').disabled = true;
    });
    list.appendChild(card);
  }
}

function setupStudioControls() {
  timeline = new StudioTimeline($('timelineCanvas'), $('timelineScrollWrap'), {
    onSeek: (sec) => player.seekTo(sec),
    onTrimChange: (s, e, commit) => {
      if (commit) pushHistory();
      updateActiveClipBounds(s, e);
    },
    onZoomChange: (z) => {
      $('timelineZoom').value = String(z);
    },
    onDeleteSfx: (id) => {
      pushHistory();
      state.effects.sfx_markers = state.effects.sfx_markers.filter((m) => m.id !== id);
      renderSfxMarkersList();
      timeline.setSfxMarkers(state.effects.sfx_markers);
    },
  });

  // Tabs (5-Tab Apple Pro Inspector)
  document.querySelectorAll('.tab-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.tab-btn').forEach((b) => b.classList.remove('active'));
      document.querySelectorAll('.tab-content').forEach((t) => t.classList.remove('active'));
      btn.classList.add('active');
      const map = {
        frame: 'tabFrame',
        fx: 'tabFx',
        text: 'tabText',
        audio: 'tabAudio',
        analyze: 'tabAnalyze',
      };
      $(map[btn.dataset.tab] || 'tabFrame')?.classList.add('active');
    });
  });

  // Bypass A/B Toggle ("До / После") & Topbar Export / Presets / Hotkeys / Select All
  const toggleBypass = () => {
    const next = !player.bypass;
    player.setBypass(next);
    $('btnBypassPreview')?.classList.toggle('active', next);
    showToast(next ? 'Режим Оригинал (До эффектов)' : 'Режим Студия (С эффектами)');
  };
  $('btnBypassPreview')?.addEventListener('click', toggleBypass);
  $('btnExportTop')?.addEventListener('click', () => $('btnRenderClips')?.click());
  $('btnToggleSelectAll')?.addEventListener('click', () => {
    const allOn = state.clips.length > 0 && state.clips.every((c) => c.selected);
    state.clips.forEach((c) => { c.selected = !allOn; });
    renderClipsList();
  });

  // Double-click any slider to reset to its HTML defaultValue
  document.querySelectorAll('input[type="range"]').forEach((rng) => {
    rng.addEventListener('dblclick', () => {
      rng.value = rng.defaultValue;
      rng.dispatchEvent(new Event('input', { bubbles: true }));
      showToast('Ползунок сброшен');
    });
  });

  // Per-section reset buttons inside <summary>
  document.querySelectorAll('.btn-reset-sec').forEach((btn) => {
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      const sec = btn.dataset.resetSection;
      if (sec === 'lumetri') {
        state.effects.lumetri = { preset: 'none', exposure: 0, contrast: 1, saturation: 1, temperature: 0, sharpness: 0, vignette_strength: 0, lut_id: null };
        state.effects.capcut_filter = 'none';
        $('fxCapcutFilter').value = 'none';
      } else if (sec === 'optics') {
        state.effects.bloom_strength = 0;
        state.effects.film_grain = 0;
        state.effects.chromatic_aberration = 0;
        state.effects.optical_flow_slowmo = false;
        state.effects.speed_ramp = 'none';
        state.effects.hook_vfx = 'none';
      } else if (sec === 'banner') {
        state.effects.banner_text = '';
        state.effects.banner_font_size = 44;
        state.effects.banner_scale_pct = 100;
        state.effects.banner_letter_spacing = 0;
        state.effects.banner_rotation = 0;
      } else if (sec === 'audio') {
        state.audio = {
          ...state.audio,
          audio_preset: 'youtube_clear',
          voice_volume: 1.0,
          limiter_enabled: true,
          limiter_ceiling_db: -1.0,
          limiter_release_ms: 60,
          compressor_mode: 'soft',
          noise_gate_enabled: false,
          noise_gate_db: -42.0,
          deesser_amount: 0.25,
          eq_bass_db: 0.0,
          eq_mid_db: 0.0,
          eq_presence_db: 0.0,
          warmth: 0.0,
          music_stereo_width: 1.0,
        };
      }
      syncInspectorFromState();
      showToast('Настройки раздела сброшены');
    });
  });

  // Custom User Presets Modal (localStorage)
  const PRESETS_KEY = 'shortscut_user_presets_v1';
  const loadUserPresets = () => {
    try { return JSON.parse(localStorage.getItem(PRESETS_KEY) || '[]'); } catch { return []; }
  };
  const renderUserPresets = () => {
    const list = $('userPresetsList');
    if (!list) return;
    const presets = loadUserPresets();
    if (!presets.length) {
      list.innerHTML = '<div class="muted-small">Пока нет сохранённых пресетов.</div>';
      return;
    }
    list.innerHTML = '';
    presets.forEach((p, idx) => {
      const row = document.createElement('div');
      row.className = 'user-preset-row';
      row.innerHTML = `<span>${p.name}</span><div class="inline-actions"><button type="button" class="btn btn-xs btn-primary apply-p">Применить</button><button type="button" class="btn btn-xs btn-ghost del-p">✕</button></div>`;
      row.querySelector('.apply-p').addEventListener('click', () => {
        if (p.effects) Object.assign(state.effects, p.effects);
        if (p.audio) Object.assign(state.audio, p.audio);
        if (p.subtitleStyle) Object.assign(state.subtitleStyle, p.subtitleStyle);
        syncInspectorFromState();
        $('presetsModal').classList.add('hidden');
        showToast(`Пресет «${p.name}» применён`);
      });
      row.querySelector('.del-p').addEventListener('click', () => {
        const next = loadUserPresets().filter((_, i) => i !== idx);
        localStorage.setItem(PRESETS_KEY, JSON.stringify(next));
        renderUserPresets();
      });
      list.appendChild(row);
    });
  };
  $('btnPresetsMenu')?.addEventListener('click', () => {
    renderUserPresets();
    $('presetsModal').classList.remove('hidden');
  });
  $('btnClosePresets')?.addEventListener('click', () => $('presetsModal').classList.add('hidden'));
  $('btnSaveUserPreset')?.addEventListener('click', () => {
    const name = ($('newPresetName')?.value || '').trim();
    if (!name) { showToast('Введите название пресета', 'error'); return; }
    const presets = loadUserPresets();
    presets.unshift({
      name,
      effects: structuredClone(state.effects),
      audio: structuredClone(state.audio),
      subtitleStyle: structuredClone(state.subtitleStyle),
    });
    localStorage.setItem(PRESETS_KEY, JSON.stringify(presets.slice(0, 20)));
    $('newPresetName').value = '';
    renderUserPresets();
    showToast(`Пресет «${name}» сохранён`);
  });

  // Hotkeys modal
  $('btnHotkeys')?.addEventListener('click', () => $('hotkeysModal').classList.remove('hidden'));
  $('btnCloseHotkeys')?.addEventListener('click', () => $('hotkeysModal').classList.add('hidden'));

  // Transport, Razor, Undo/Redo & Timeline Zoom
  $('btnStepBack').addEventListener('click', () => player.stepFrames(-1));
  $('btnStepFwd').addEventListener('click', () => player.stepFrames(1));
  $('btnRazorSplit').addEventListener('click', razorSplitActiveClip);
  $('btnUndo').addEventListener('click', undo);
  $('btnRedo').addEventListener('click', redo);
  $('timelineZoom').addEventListener('input', (e) => timeline.setZoom(Number(e.target.value)));
  $('chkSnapBeat').addEventListener('change', (e) => timeline.setSnapToBeat(e.target.checked));

  // Global Premiere/CapCut Hotkeys (outside inputs)
  window.addEventListener('keydown', (e) => {
    if ($('screenStudio').classList.contains('hidden')) return;
    const tag = (document.activeElement?.tagName || '').toUpperCase();
    if (['INPUT', 'TEXTAREA', 'SELECT'].includes(tag) || document.activeElement?.isContentEditable) return;

    if ((e.ctrlKey || e.metaKey) && e.code === 'KeyZ') {
      e.preventDefault();
      if (e.shiftKey) redo();
      else undo();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.code === 'KeyY') {
      e.preventDefault();
      redo();
      return;
    }
    if (e.code === 'Space') {
      e.preventDefault();
      player.togglePlay();
    } else if (e.code === 'ArrowLeft') {
      e.preventDefault();
      if (e.shiftKey) player.seekTo(($('mainVideo').currentTime || 0) - 1.0);
      else player.stepFrames(-1);
    } else if (e.code === 'ArrowRight') {
      e.preventDefault();
      if (e.shiftKey) player.seekTo(($('mainVideo').currentTime || 0) + 1.0);
      else player.stepFrames(1);
    } else if (e.code === 'KeyJ') {
      player.seekTo(($('mainVideo').currentTime || 0) - 2.0);
    } else if (e.code === 'KeyK') {
      $('mainVideo').pause();
    } else if (e.code === 'KeyL') {
      player.seekTo(($('mainVideo').currentTime || 0) + 2.0);
    } else if (e.code === 'KeyC' && !e.ctrlKey) {
      razorSplitActiveClip();
    } else if (e.code === 'KeyB' && !e.ctrlKey) {
      $('btnBypassPreview')?.click();
    }
  });

  initSfxCatalog();
  renderSfxMarkersList();

  $('btnAnalyzeHook').addEventListener('click', async () => {
    const clip = getActiveClip();
    if (!state.project || !clip) return;
    $('btnAnalyzeHook').disabled = true;
    $('btnAnalyzeHook').textContent = '⏳ Анализ...';
    try {
      const res = await analyzeHook({
        project_id: state.project.project_id,
        clip_start: clip.start,
        clip_end: clip.end,
        words: state.subtitlesEnabled ? state.words : [],
        banner_text: state.effects.banner_text,
      });
      renderHookAudit(res);
    } catch (err) {
      alert(err.message);
    } finally {
      $('btnAnalyzeHook').disabled = false;
      $('btnAnalyzeHook').textContent = '🔍 Анализировать';
    }
  });

  // Clips actions
  $('btnAddClip').addEventListener('click', () => {
    if (!state.project) return;
    const cur = $('mainVideo').currentTime || 0;
    const dur = state.project.duration;
    const start = Math.max(0, Number(cur.toFixed(2)));
    const end = Math.min(dur, Number((start + 25).toFixed(2)));
    const newId = `manual_${Date.now()}`;
    state.clips.unshift({
      id: newId,
      title: `Свой клип #${state.clips.length + 1}`,
      start,
      end: end > start + 1 ? end : dur,
      score: 100,
      reason: 'Добавлен вручную',
      selected: true,
    });
    selectClip(newId);
  });

  $('btnPlayPause').addEventListener('click', () => player.togglePlay());
  $('chkShowAllWords').addEventListener('change', refreshWordsEditor);
  $('chkRenderSubtitles').addEventListener('change', (e) => {
    state.subtitlesEnabled = e.target.checked;
  });

  $('btnRunWhisperNow').addEventListener('click', async () => {
    if (!state.project) return;
    $('btnRunWhisperNow').disabled = true;
    $('studioWhisperStatus').textContent = 'Запуск Whisper...';
    try {
      const jobId = await startTranscribe({
        project_id: state.project.project_id,
        model_size: $('whisperModel').value,
        language: $('whisperLang').value,
      });
      const res = await subscribeJobEvents(jobId, (ev) => {
        $('studioWhisperStatus').textContent = ev.message || `${ev.progress || 0}%`;
      });
      state.words = res.words || [];
      state.subtitlesEnabled = state.words.length > 0;
      $('chkRenderSubtitles').checked = state.subtitlesEnabled;
      $('studioWhisperStatus').textContent = '';
      refreshWordsEditor();
    } catch (err) {
      $('studioWhisperStatus').textContent = `Ошибка: ${err.message}`;
    } finally {
      $('btnRunWhisperNow').disabled = false;
    }
  });

  // Premiere Pro, AE & Lumetri controls
  const fxIds = [
    ['fxColorGrade', 'color_grade'],
    ['fxMotionZoom', 'motion_zoom'],
    ['fxSmartZoom', 'smart_zoom'],
    ['fxSharpen', 'sharpen'],
    ['fxVignette', 'vignette'],
    ['fxFades', 'fade_transitions'],
    ['fxVoiceEnhance', 'voice_enhance'],
    ['fxBlurBorder', 'blur_frame_border'],
  ];
  const syncFxDisabled = () => {
    const isClean = state.effects.preset === 'clean';
    fxIds.forEach(([elId]) => {
      $(elId).disabled = isClean;
    });
  };
  $('fxPreset').addEventListener('change', (e) => {
    pushHistory();
    state.effects.preset = e.target.value;
    syncFxDisabled();
  });
  fxIds.forEach(([elId, key]) => {
    $(elId).addEventListener('change', (e) => {
      pushHistory();
      state.effects[key] = e.target.checked;
    });
  });
  syncFxDisabled();

  $('fxSpeedRamp').addEventListener('change', (e) => {
    pushHistory();
    state.effects.speed_ramp = e.target.value;
  });
  $('fxHookVfx').addEventListener('change', (e) => {
    pushHistory();
    state.effects.hook_vfx = e.target.value;
  });

  // Lumetri Panel
  $('lumetriPreset').addEventListener('change', (e) => {
    pushHistory();
    state.effects.lumetri.preset = e.target.value;
    player.applyCropPreview();
  });
  const lumSliders = [
    ['lumetriExposure', 'exposure', 'lumExpVal'],
    ['lumetriContrast', 'contrast', 'lumConVal'],
    ['lumetriSaturation', 'saturation', 'lumSatVal'],
    ['lumetriTemp', 'temperature', 'lumTempVal'],
    ['lumetriSharp', 'sharpness', 'lumSharpVal'],
    ['lumetriVig', 'vignette_strength', 'lumVigVal'],
  ];
  lumSliders.forEach(([id, key, valId]) => {
    $(id).addEventListener('input', (e) => {
      const v = Number(e.target.value);
      state.effects.lumetri[key] = v;
      $(valId).textContent = v.toFixed(2);
      player.applyCropPreview();
    });
  });
  $('lutFileInput').addEventListener('change', async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    $('lutStatus').textContent = 'Загрузка LUT...';
    try {
      const res = await uploadLut(f);
      state.effects.lumetri.lut_id = res.lut_id;
      $('lutStatus').textContent = `✅ ${res.filename}`;
    } catch (err) {
      $('lutStatus').textContent = `Ошибка: ${err.message}`;
    }
  });

  // Trim sliders & inputs
  $('rangeStart').addEventListener('input', (e) => {
    const clip = getActiveClip();
    if (clip) updateActiveClipBounds(e.target.value, clip.end);
  });
  $('numStart').addEventListener('change', (e) => {
    const clip = getActiveClip();
    if (clip) updateActiveClipBounds(e.target.value, clip.end);
  });
  $('rangeEnd').addEventListener('input', (e) => {
    const clip = getActiveClip();
    if (clip) updateActiveClipBounds(clip.start, e.target.value);
  });
  $('numEnd').addEventListener('change', (e) => {
    const clip = getActiveClip();
    if (clip) updateActiveClipBounds(clip.start, e.target.value);
  });
  $('btnSetStartNow').addEventListener('click', () => {
    const clip = getActiveClip();
    if (clip) updateActiveClipBounds($('mainVideo').currentTime, clip.end);
  });
  $('btnSetEndNow').addEventListener('click', () => {
    const clip = getActiveClip();
    if (clip) updateActiveClipBounds(clip.start, $('mainVideo').currentTime);
  });

  // Subtitle style controls (Viral Presets, Free Positioning & Auto-fit)
  $('subViralPreset').addEventListener('change', (e) => {
    pushHistory();
    state.subtitleStyle.viral_preset = e.target.value;
  });
  $('subFont').addEventListener('change', (e) => {
    state.subtitleStyle.font_name = e.target.value;
  });
  $('subTextAnim').addEventListener('change', (e) => {
    state.subtitleStyle.text_animation = e.target.value;
  });
  $('subSpacing').addEventListener('input', (e) => {
    state.subtitleStyle.letter_spacing = Number(e.target.value);
    $('subSpacingVal').textContent = e.target.value;
  });
  $('subSize').addEventListener('input', (e) => {
    state.subtitleStyle.font_size = Number(e.target.value);
    $('subSizeVal').textContent = e.target.value;
  });
  $('subBoxWidth').addEventListener('input', (e) => {
    state.subtitleStyle.box_width_pct = Number(e.target.value) / 100;
    $('subBoxWVal').textContent = e.target.value;
  });
  $('subRot').addEventListener('input', (e) => {
    state.subtitleStyle.rotation = Number(e.target.value);
    $('subRotVal').textContent = e.target.value;
  });
  $('subScope').addEventListener('change', (e) => {
    state.subtitleStyle.apply_scope = e.target.value;
  });
  $('subAutoEmoji').addEventListener('change', (e) => {
    state.subtitleStyle.auto_emoji = e.target.checked;
  });
  $('subAutoFit').addEventListener('change', (e) => {
    state.subtitleStyle.auto_fit = e.target.checked;
  });
  $('subGroupSize').addEventListener('change', (e) => {
    state.subtitleStyle.words_per_group = Number(e.target.value);
  });
  $('subPopAnim').addEventListener('change', (e) => {
    state.subtitleStyle.pop_animation = e.target.checked;
  });

  setupSegmented('subPosGroup', (val) => {
    pushHistory();
    state.subtitleStyle.position = val;
    const posY = { top: 0.16, center: 0.5, bottom: 0.82 };
    if (posY[val] !== undefined) {
      state.subtitleStyle.x_pct = 0.5;
      state.subtitleStyle.y_pct = posY[val];
    }
  });

  document.querySelectorAll('#subColorGroup .swatch').forEach((sw) => {
    sw.addEventListener('click', () => {
      document.querySelectorAll('#subColorGroup .swatch').forEach((s) => s.classList.remove('active'));
      sw.classList.add('active');
      state.subtitleStyle.highlight_color = sw.dataset.val;
    });
  });

  // Crop, Aspect Ratio, Trailer Assembly, Zoom, Pan, Mirror & FPS
  setupSegmented('aspectRatioGroup', (val) => {
    state.crop.aspect_ratio = val;
    syncInspectorFromState();
  });
  $('trailerMerge').addEventListener('change', (e) => {
    state.trailer.merge_clips = e.target.checked;
    $('trailerSettingsBox').classList.toggle('hidden', !e.target.checked);
    $('btnRenderClips').textContent = e.target.checked ? '🎬 Собрать AAA Трейлер' : '⚡ Сгенерировать клипы';
  });
  $('trailerTransition').addEventListener('change', (e) => {
    state.trailer.transition = e.target.value;
  });
  $('trailerTransDur').addEventListener('input', (e) => {
    state.trailer.transition_duration = Number(e.target.value);
    $('trailerTransDurVal').textContent = Number(e.target.value).toFixed(2);
  });
  $('trailerBeatSync').addEventListener('change', (e) => {
    state.trailer.beat_sync = e.target.checked;
  });
  $('trailerAutoSfx').addEventListener('change', (e) => {
    state.trailer.auto_sfx = e.target.checked;
  });
  $('trailerLowpassIntro').addEventListener('change', (e) => {
    state.trailer.lowpass_intro = e.target.checked;
  });
  $('trailerIntroTitle').addEventListener('input', (e) => {
    state.trailer.intro_title = e.target.value;
  });
  $('trailerOutroTitle').addEventListener('input', (e) => {
    state.trailer.outro_title = e.target.value;
  });
  setupSegmented('cropModeGroup', (val) => {
    state.crop.mode = val;
    syncInspectorFromState();
  });
  $('cropZoom').addEventListener('input', (e) => {
    state.crop.zoom = Number(e.target.value);
    $('cropZoomVal').textContent = state.crop.zoom.toFixed(2);
    player.applyCropPreview();
  });
  $('cropXOffset').addEventListener('input', (e) => {
    state.crop.x_offset = Number(e.target.value);
    $('cropXVal').textContent = state.crop.x_offset.toFixed(2);
    player.applyCropPreview();
  });
  $('cropYOffset').addEventListener('input', (e) => {
    state.crop.y_offset = Number(e.target.value);
    $('cropYVal').textContent = state.crop.y_offset.toFixed(2);
    player.applyCropPreview();
  });
  $('cropMirror').addEventListener('change', (e) => {
    state.crop.mirror = e.target.checked;
    player.applyCropPreview();
  });
  setupSegmented('cropFpsGroup', (val) => {
    if (state.crop.upscale_4k && Number(val) !== 60) {
      syncInspectorFromState();
      return;
    }
    state.crop.fps = Number(val);
  });
  $('cropUpscale4k').addEventListener('change', (e) => {
    pushHistory();
    state.crop.upscale_4k = e.target.checked;
    if (state.crop.upscale_4k) state.crop.fps = 60;
    syncInspectorFromState();
  });
  $('cropUpscaleSharp').addEventListener('input', (e) => {
    const v = Number(e.target.value);
    state.crop.upscale_sharpness = v;
    $('cropUpscaleSharpVal').textContent = v.toFixed(2);
  });

  // Twitch Streamer Layout & Smart Pause-to-Webcam Controls
  const cornerPresets = {
    tl: { x: 0.02, y: 0.04, w: 0.28, h: 0.36 },
    bl: { x: 0.02, y: 0.60, w: 0.28, h: 0.36 },
    tr: { x: 0.70, y: 0.04, w: 0.28, h: 0.36 },
    br: { x: 0.70, y: 0.60, w: 0.28, h: 0.36 },
  };
  document.querySelectorAll('.corner-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      const rect = cornerPresets[btn.dataset.corner];
      if (!rect) return;
      pushHistory();
      state.crop.streamer.webcam_rect = { ...rect };
      layoutEditor.syncFromState();
      player.applyCropPreview();
    });
  });
  $('streamerSplitRatio').addEventListener('input', (e) => {
    const pct = Number(e.target.value);
    state.crop.streamer.split_ratio = Number((pct / 100).toFixed(2));
    $('streamerSplitVal').textContent = String(pct);
    player.applyCropPreview();
  });
  $('streamerSmartSwitch').addEventListener('change', (e) => {
    pushHistory();
    state.crop.streamer.smart_switch = e.target.checked;
    $('streamerSmartOptions').classList.toggle('hidden', !e.target.checked);
  });
  setupSegmented('streamerTransMode', (val) => {
    pushHistory();
    state.crop.streamer.transition_mode = val;
    $('streamerTransDurRow').classList.toggle('hidden', val !== 'smooth');
  });
  $('streamerTransDur').addEventListener('input', (e) => {
    const v = Number(e.target.value);
    state.crop.streamer.transition_duration = v;
    $('streamerTransDurVal').textContent = v.toFixed(2);
  });
  $('streamerPauseSens').addEventListener('input', (e) => {
    const v = Number(e.target.value);
    state.crop.streamer.pause_sensitivity = v;
    $('streamerPauseSensVal').textContent = v.toFixed(1);
  });
  $('btnTestStreamerSwitch').addEventListener('click', async () => {
    const clip = getActiveClip();
    if (!state.project || !clip) return;
    $('btnTestStreamerSwitch').disabled = true;
    $('streamerSwitchStatus').textContent = 'Анализ пауз...';
    try {
      const res = await previewStreamerSwitches({
        project_id: state.project.project_id,
        clip_start: clip.start,
        clip_end: clip.end,
        streamer: state.crop.streamer,
      });
      if (!res.count) {
        $('streamerSwitchStatus').textContent = 'Пауз видео не найдено (попробуйте поднять чувствительность)';
      } else {
        const listStr = res.intervals.map(([s, e]) => `${s.toFixed(1)}–${e.toFixed(1)}s`).join(', ');
        $('streamerSwitchStatus').textContent = `Найдено переходов на вебку: ${res.count} (${listStr})`;
      }
    } catch (err) {
      $('streamerSwitchStatus').textContent = `Ошибка: ${err.message}`;
    } finally {
      $('btnTestStreamerSwitch').disabled = false;
    }
  });

  // CapCut Speed, Filter, Top Banner & Safe Zone
  setupSegmented('fxSpeedGroup', (val) => {
    state.effects.speed = Number(val);
    $('fxSpeedVal').textContent = Number(val).toFixed(2);
    player.applyCropPreview();
  });
  $('fxCapcutFilter').addEventListener('change', (e) => {
    state.effects.capcut_filter = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerText').addEventListener('input', (e) => {
    state.effects.banner_text = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerStyle').addEventListener('change', (e) => {
    state.effects.banner_style = e.target.value;
    player.applyCropPreview();
  });
  $('fxBloom').addEventListener('input', (e) => {
    state.effects.bloom_strength = Number(e.target.value) / 100;
    $('bloomVal').textContent = e.target.value;
    player.applyCropPreview();
  });
  $('fxGrain').addEventListener('input', (e) => {
    state.effects.film_grain = Number(e.target.value) / 100;
    $('grainVal').textContent = e.target.value;
  });
  $('fxChroma').addEventListener('input', (e) => {
    state.effects.chromatic_aberration = Number(e.target.value) / 100;
    $('chromaVal').textContent = e.target.value;
  });
  $('fxOpticalFlow').addEventListener('change', (e) => {
    state.effects.optical_flow_slowmo = e.target.checked;
  });
  $('fxBannerFont').addEventListener('change', (e) => {
    state.effects.banner_font = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerAnim').addEventListener('change', (e) => {
    state.effects.banner_animation = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerColor').addEventListener('input', (e) => {
    state.effects.banner_color = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerStrokeColor').addEventListener('input', (e) => {
    state.effects.banner_stroke_color = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerStrokeW').addEventListener('input', (e) => {
    state.effects.banner_stroke_width = Number(e.target.value);
    $('bannerStrokeWVal').textContent = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerScale').addEventListener('input', (e) => {
    state.effects.banner_scale_pct = Number(e.target.value);
    $('bannerScaleVal').textContent = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerSpacing').addEventListener('input', (e) => {
    state.effects.banner_letter_spacing = Number(e.target.value);
    $('bannerSpacingVal').textContent = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerUpper').addEventListener('change', (e) => {
    state.effects.banner_uppercase = e.target.checked;
    player.applyCropPreview();
  });
  $('fxBannerShadow').addEventListener('change', (e) => {
    state.effects.banner_shadow = e.target.checked;
    player.applyCropPreview();
  });
  $('btnPreviewTextAnim')?.addEventListener('click', () => {
    const el = $('bannerOverlay');
    const txt = (state.effects.banner_text || '').trim();
    if (!el || !txt) return;
    player.applyCropPreview();
    if (state.effects.banner_animation === 'typewriter') {
      const full = state.effects.banner_uppercase ? txt.toUpperCase() : txt;
      let i = 0;
      clearInterval(window._twTimer);
      window._twTimer = setInterval(() => {
        i++;
        const slice = full.slice(0, i).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
        el.innerHTML = `${slice}<span class="overlay-resize-handle" data-resize-target="banner"></span>`;
        if (i >= full.length) clearInterval(window._twTimer);
      }, 38);
    }
  });
  $('fxBannerAutoFit').addEventListener('change', (e) => {
    state.effects.banner_auto_fit = e.target.checked;
    player.applyCropPreview();
  });
  $('fxBannerSize').addEventListener('input', (e) => {
    state.effects.banner_font_size = Number(e.target.value);
    $('bannerSizeVal').textContent = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerWidth').addEventListener('input', (e) => {
    state.effects.banner_width_pct = Number(e.target.value) / 100;
    $('bannerWidthVal').textContent = e.target.value;
    player.applyCropPreview();
  });
  $('fxBannerRot').addEventListener('input', (e) => {
    state.effects.banner_rotation = Number(e.target.value);
    $('bannerRotVal').textContent = e.target.value;
    player.applyCropPreview();
  });
  $('btnSafeZone').addEventListener('click', () => {
    $('safeZoneOverlay').classList.toggle('hidden');
    $('btnSafeZone').classList.toggle('active');
  });

  // Jump-cut silence
  $('silenceEnabled').addEventListener('change', (e) => {
    state.silence.enabled = e.target.checked;
  });
  $('silenceDb').addEventListener('input', (e) => {
    state.silence.threshold_db = Number(e.target.value);
    $('silenceDbVal').textContent = e.target.value;
  });
  $('silenceMinDur').addEventListener('input', (e) => {
    state.silence.min_duration = Number(e.target.value);
    $('silenceMinDurVal').textContent = e.target.value;
  });

  // Pro Audio Mastering Studio & Music Mixer
  $('audioPreset').addEventListener('change', (e) => {
    const p = e.target.value;
    state.audio.audio_preset = p;
    const map = {
      podcast_warm: { eq_bass_db: 2.5, eq_mid_db: -2.0, eq_presence_db: 2.5, compressor_mode: 'broadcast', deesser_amount: 0.35, warmth: 0.25 },
      youtube_clear: { eq_bass_db: 0.5, eq_mid_db: -1.5, eq_presence_db: 3.0, compressor_mode: 'punchy', deesser_amount: 0.30, warmth: 0.05 },
      gaming_stream: { eq_bass_db: 0.0, eq_mid_db: -1.0, eq_presence_db: 2.0, compressor_mode: 'broadcast', deesser_amount: 0.40, warmth: 0.0 },
      cinema_trailer: { eq_bass_db: 3.5, eq_mid_db: -1.5, eq_presence_db: 2.5, compressor_mode: 'punchy', deesser_amount: 0.20, warmth: 0.2 },
    };
    if (map[p]) Object.assign(state.audio, map[p]);
    syncInspectorFromState();
  });
  $('audioLimiter').addEventListener('change', (e) => {
    state.audio.limiter_enabled = e.target.checked;
    $('limiterControls').classList.toggle('hidden', !e.target.checked);
    player.applyAudioSettings();
  });
  $('limiterCeiling').addEventListener('input', (e) => {
    state.audio.limiter_ceiling_db = Number(e.target.value);
    $('limiterCeilingVal').textContent = Number(e.target.value).toFixed(1);
    player.applyAudioSettings();
  });
  $('limiterRelease').addEventListener('input', (e) => {
    state.audio.limiter_release_ms = Number(e.target.value);
    $('limiterReleaseVal').textContent = e.target.value;
    player.applyAudioSettings();
  });
  setupSegmented('compressorModeGroup', (val) => {
    state.audio.compressor_mode = val;
    player.applyAudioSettings();
  });
  $('eqBass').addEventListener('input', (e) => {
    state.audio.eq_bass_db = Number(e.target.value);
    $('eqBassVal').textContent = Number(e.target.value).toFixed(1);
    player.applyAudioSettings();
  });
  $('eqMid').addEventListener('input', (e) => {
    state.audio.eq_mid_db = Number(e.target.value);
    $('eqMidVal').textContent = Number(e.target.value).toFixed(1);
    player.applyAudioSettings();
  });
  $('eqPresence').addEventListener('input', (e) => {
    state.audio.eq_presence_db = Number(e.target.value);
    $('eqPresenceVal').textContent = Number(e.target.value).toFixed(1);
    player.applyAudioSettings();
  });
  $('audioDeesser').addEventListener('input', (e) => {
    state.audio.deesser_amount = Number(e.target.value) / 100;
    $('deesserVal').textContent = e.target.value;
    player.applyAudioSettings();
  });
  $('audioWarmth').addEventListener('input', (e) => {
    state.audio.warmth = Number(e.target.value) / 100;
    $('warmthVal').textContent = e.target.value;
  });
  $('audioNoiseGate').addEventListener('change', (e) => {
    state.audio.noise_gate_enabled = e.target.checked;
    $('noiseGateRow').classList.toggle('hidden', !e.target.checked);
  });
  $('noiseGateDb').addEventListener('input', (e) => {
    state.audio.noise_gate_db = Number(e.target.value);
    $('noiseGateDbVal').textContent = e.target.value;
  });
  $('musicStereoWidth').addEventListener('input', (e) => {
    state.audio.music_stereo_width = Number(e.target.value);
    $('musicStereoVal').textContent = Number(e.target.value).toFixed(2);
  });

  // Audio & Music Mixer
  $('voiceVolume').addEventListener('input', (e) => {
    state.audio.voice_volume = Number(e.target.value) / 100;
    $('voiceVolVal').textContent = e.target.value;
    $('btnMuteVoice').textContent = state.audio.voice_volume <= 0 ? 'Вкл 100%' : 'Без звука';
    player.applyCropPreview();
  });
  $('btnMuteVoice').addEventListener('click', () => {
    const mute = state.audio.voice_volume > 0;
    state.audio.voice_volume = mute ? 0 : 1.0;
    $('voiceVolume').value = mute ? '0' : '100';
    $('voiceVolVal').textContent = mute ? '0' : '100';
    $('btnMuteVoice').textContent = mute ? 'Вкл 100%' : 'Без звука';
    player.applyCropPreview();
  });
  $('audioLoudnorm').addEventListener('change', (e) => {
    state.audio.loudnorm = e.target.checked;
  });
  $('audioDenoise').addEventListener('change', (e) => {
    state.audio.denoise = e.target.checked;
  });
  $('audioDucking').addEventListener('change', (e) => {
    state.audio.ducking = e.target.checked;
  });
  $('audioMusicFade').addEventListener('change', (e) => {
    state.audio.music_fade = e.target.checked;
  });
  $('musicVolume').addEventListener('input', (e) => {
    state.audio.music_volume = Number(e.target.value) / 100;
    $('musicVolVal').textContent = e.target.value;
  });
  $('musicFileInput').addEventListener('change', async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    $('musicStatus').textContent = 'Загрузка трека и анализ битов...';
    try {
      const res = await uploadMusic(f);
      state.audio.music_id = res.music_id;
      const beatsRes = await getMusicBeats(res.music_id).catch(() => ({ beats: [] }));
      const beats = beatsRes.beats || [];
      timeline?.setBeats(beats);
      $('musicStatus').textContent = `✅ ${res.filename} (${beats.length} битов)`;
    } catch (err) {
      $('musicStatus').textContent = `Ошибка: ${err.message}`;
    }
  });

  // Render Clips
  $('btnRenderClips').addEventListener('click', async () => {
    if (!state.project) return;
    const selected = state.clips.filter((c) => c.selected);
    if (!selected.length) {
      showToast('Отметьте хотя бы одну сцену галочкой для экспорта.', 'error');
      return;
    }

    $('btnRenderClips').disabled = true;
    if ($('btnExportTop')) $('btnExportTop').disabled = true;
    $('renderProgressBox').classList.remove('hidden');
    $('renderProgressBar').style.width = '0%';
    $('renderProgressMsg').textContent = 'Запуск монтажа FFmpeg...';

    try {
      const jobId = await startRender({
        project_id: state.project.project_id,
        clips: state.clips,
        words: state.subtitlesEnabled ? state.words : [],
        subtitles_enabled: state.subtitlesEnabled,
        subtitle_style: state.subtitleStyle,
        crop: state.crop,
        silence: state.silence,
        audio: state.audio,
        effects: state.effects,
        trailer: state.trailer,
      });

      const res = await subscribeJobEvents(jobId, (ev) => {
        $('renderProgressBar').style.width = `${ev.progress || 0}%`;
        $('renderProgressMsg').textContent = ev.message || '';
      });

      const outputs = res.outputs || [];
      $('outputsList').innerHTML = outputs
        .map((o) => {
          const href = o.download_url || `/api/download/${encodeURIComponent(o.filename)}`;
          return `<a class="output-link" href="${href}" download="${o.filename}">⬇ ${o.filename} (${o.duration}s)</a>`;
        })
        .join('');
      $('outputsArea').classList.remove('hidden');
      showToast(`Экспорт завершён (${outputs.length})`);
    } catch (err) {
      $('renderProgressMsg').textContent = `Ошибка: ${err.message}`;
      showToast(err.message, 'error');
    } finally {
      $('btnRenderClips').disabled = false;
      if ($('btnExportTop')) $('btnExportTop').disabled = false;
    }
  });

  // Navigation & Output folder
  $('btnNewProject').addEventListener('click', () => {
    $('mainVideo').pause();
    $('screenStudio').classList.add('hidden');
    $('screenUpload').classList.remove('hidden');
    $('btnNewProject').classList.add('hidden');
    $('analyzeProgressBox').classList.add('hidden');
    $('btnStartAnalyze').disabled = !state.project;
  });

  const handleOpenFolder = async () => {
    try {
      const res = await openOutputFolder();
      if (res?.path) {
        $('renderProgressBox').classList.remove('hidden');
        $('renderProgressMsg').textContent = `📁 Папка с видео: ${res.path}`;
      }
    } catch (err) {
      alert(err.message);
    }
  };
  $('btnOpenOutputTop').addEventListener('click', handleOpenFolder);
  $('btnOpenOutputBottom').addEventListener('click', handleOpenFolder);
}

window.addEventListener('pagehide', () => {
  try {
    navigator.sendBeacon('/api/cleanup-temp');
  } catch {}
});

initHealth();
setupUploadScreen();
setupStudioControls();

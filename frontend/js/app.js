/** Main application state and UI wiring for ShortCut Studio. */

import {
  getHealth,
  openLocalVideo,
  openOutputFolder,
  pickLocalVideo,
  startAnalyze,
  startRender,
  startTranscribe,
  subscribeJobEvents,
  uploadMusic,
  uploadVideo,
} from './api.js';
import { StudioPlayer } from './player.js';
import { renderWordsEditor } from './subtitles.js';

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
    highlight_color: 'yellow',
    words_per_group: 3,
    pop_animation: true,
  },
  crop: {
    mode: 'autotrack',
    x_offset: 0.0,
    y_offset: 0.0,
    zoom: 1.0,
    mirror: false,
    fps: 30,
  },
  silence: {
    enabled: true,
    threshold_db: -35,
    min_duration: 0.45,
  },
  audio: {
    loudnorm: true,
    voice_volume: 1.0,
    denoise: false,
    ducking: true,
    music_fade: true,
    music_id: null,
    music_volume: 0.12,
  },
  effects: {
    preset: 'pro_reels',
    color_grade: true,
    sharpen: true,
    motion_zoom: true,
    vignette: false,
    fade_transitions: true,
    voice_enhance: true,
    blur_frame_border: true,
    speed: 1.0,
    capcut_filter: 'none',
    banner_text: '',
    banner_style: 'white_box',
  },
};

const $ = (id) => document.getElementById(id);

const player = new StudioPlayer(
  {
    mainVideo: $('mainVideo'),
    bgBlurVideo: $('bgBlurVideo'),
    previewFrame: $('previewFrame'),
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
  (newOffset) => {
    state.crop.x_offset = newOffset;
    $('cropXOffset').value = String(newOffset);
    $('cropXVal').textContent = newOffset.toFixed(2);
    player.applyCropPreview();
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
    state.crop.mode = 'center';
    state.silence.enabled = false;
  } else {
    state.crop.mode = 'autotrack';
    state.silence.enabled = true;
  }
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

  const panMode = ['center', 'zoom_pan', 'split_top'].includes(state.crop.mode);
  $('xOffsetRow').classList.toggle('hidden', !panMode);
  $('yOffsetRow').classList.toggle('hidden', !panMode);
  $('zoomRow').classList.toggle('hidden', !['center', 'zoom_pan'].includes(state.crop.mode));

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
      preset: state.preset,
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

function openStudio() {
  $('screenUpload').classList.add('hidden');
  $('screenStudio').classList.remove('hidden');
  $('btnNewProject').classList.remove('hidden');

  player.loadSource(state.project.media_url);
  syncInspectorFromState();

  if (state.clips.length) {
    selectClip(state.clips[0].id);
  } else {
    renderClipsList();
    refreshWordsEditor();
  }
}

function selectClip(clipId) {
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

  player.seekTo(clip.start);
  refreshWordsEditor();
}

function renderClipsList() {
  const listEl = $('clipsList');
  listEl.innerHTML = '';

  for (const clip of state.clips) {
    const card = document.createElement('div');
    card.className = `clip-card ${clip.id === state.activeClipId ? 'active' : ''}`;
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
  }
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

function setupStudioControls() {
  // Tabs
  document.querySelectorAll('.tab-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.tab-btn').forEach((b) => b.classList.remove('active'));
      document.querySelectorAll('.tab-content').forEach((t) => t.classList.remove('active'));
      btn.classList.add('active');
      $(btn.dataset.tab === 'subtitles' ? 'tabSubtitles' : 'tabStyle').classList.add('active');
    });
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

  // Premiere Pro & Effects controls
  const fxIds = [
    ['fxColorGrade', 'color_grade'],
    ['fxMotionZoom', 'motion_zoom'],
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
    state.effects.preset = e.target.value;
    syncFxDisabled();
  });
  fxIds.forEach(([elId, key]) => {
    $(elId).addEventListener('change', (e) => {
      state.effects[key] = e.target.checked;
    });
  });
  syncFxDisabled();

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

  // Subtitle style controls
  $('subFont').addEventListener('change', (e) => {
    state.subtitleStyle.font_name = e.target.value;
  });
  $('subSize').addEventListener('input', (e) => {
    state.subtitleStyle.font_size = Number(e.target.value);
    $('subSizeVal').textContent = e.target.value;
  });
  $('subGroupSize').addEventListener('change', (e) => {
    state.subtitleStyle.words_per_group = Number(e.target.value);
  });
  $('subPopAnim').addEventListener('change', (e) => {
    state.subtitleStyle.pop_animation = e.target.checked;
  });

  setupSegmented('subPosGroup', (val) => {
    state.subtitleStyle.position = val;
  });

  document.querySelectorAll('#subColorGroup .swatch').forEach((sw) => {
    sw.addEventListener('click', () => {
      document.querySelectorAll('#subColorGroup .swatch').forEach((s) => s.classList.remove('active'));
      sw.classList.add('active');
      state.subtitleStyle.highlight_color = sw.dataset.val;
    });
  });

  // Crop, Zoom, Pan, Mirror & FPS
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
    state.crop.fps = Number(val);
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

  // Audio & Music Mixer
  $('voiceVolume').addEventListener('input', (e) => {
    state.audio.voice_volume = Number(e.target.value) / 100;
    $('voiceVolVal').textContent = e.target.value;
    $('btnMuteVoice').textContent = state.audio.voice_volume <= 0 ? '🔊 Вкл 100%' : '🔇 Без звука';
    player.applyCropPreview();
  });
  $('btnMuteVoice').addEventListener('click', () => {
    const mute = state.audio.voice_volume > 0;
    state.audio.voice_volume = mute ? 0 : 1.0;
    $('voiceVolume').value = mute ? '0' : '100';
    $('voiceVolVal').textContent = mute ? '0' : '100';
    $('btnMuteVoice').textContent = mute ? '🔊 Вкл 100%' : '🔇 Без звука';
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
    $('musicStatus').textContent = 'Загрузка трека...';
    try {
      const res = await uploadMusic(f);
      state.audio.music_id = res.music_id;
      $('musicStatus').textContent = `✅ ${res.filename}`;
    } catch (err) {
      $('musicStatus').textContent = `Ошибка: ${err.message}`;
    }
  });

  // Render Clips
  $('btnRenderClips').addEventListener('click', async () => {
    if (!state.project) return;
    const selected = state.clips.filter((c) => c.selected);
    if (!selected.length) {
      alert('Отметьте хотя бы один клип галочкой для экспорта.');
      return;
    }

    $('btnRenderClips').disabled = true;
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
    } catch (err) {
      $('renderProgressMsg').textContent = `Ошибка: ${err.message}`;
    } finally {
      $('btnRenderClips').disabled = false;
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

  const swLead = $('switchToLeadRadar');
  if (swLead) {
    swLead.href = `${window.location.protocol}//${window.location.hostname}:8000`;
  }
}

initHealth();
setupUploadScreen();
setupStudioControls();

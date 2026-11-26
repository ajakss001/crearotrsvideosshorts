/** Studio 9:16 video player, crop framing preview, blur mirror, and RAF subtitle loop. */

import { renderLiveSubtitles } from './subtitles.js';

export class StudioPlayer {
  constructor(els, getState, onOffsetDrag) {
    this.els = els;
    this.getState = getState;
    this.onOffsetDrag = onOffsetDrag;
    this.rafId = null;
    this.isDragging = false;
    this.dragStartX = 0;
    this.dragStartOffset = 0;

    this._bindEvents();
  }

  _bindEvents() {
    const { mainVideo, bgBlurVideo, previewFrame } = this.els;

    mainVideo.addEventListener('play', () => {
      if (!bgBlurVideo.classList.contains('hidden')) {
        bgBlurVideo.currentTime = mainVideo.currentTime;
        bgBlurVideo.play().catch(() => {});
      }
      this._startLoop();
    });

    mainVideo.addEventListener('pause', () => {
      bgBlurVideo.pause();
      this._renderTick();
    });

    mainVideo.addEventListener('seeked', () => {
      if (!bgBlurVideo.classList.contains('hidden')) {
        bgBlurVideo.currentTime = mainVideo.currentTime;
      }
      this._renderTick();
    });

    // Horizontal drag in 'center' / 'zoom_pan' / 'split_top' crop mode to pan 9:16 crop X-offset
    previewFrame.addEventListener('pointerdown', (e) => {
      const { crop } = this.getState();
      if (!['center', 'zoom_pan', 'split_top'].includes(crop.mode)) return;
      this.isDragging = true;
      this.dragStartX = e.clientX;
      this.dragStartOffset = crop.x_offset;
      previewFrame.setPointerCapture(e.pointerId);
    });

    previewFrame.addEventListener('pointermove', (e) => {
      if (!this.isDragging) return;
      const dx = e.clientX - this.dragStartX;
      const next = Math.max(-1, Math.min(1, this.dragStartOffset - dx / 140));
      this.onOffsetDrag(Number(next.toFixed(2)));
    });

    previewFrame.addEventListener('pointerup', () => {
      this.isDragging = false;
    });
  }

  loadSource(url) {
    this.els.mainVideo.src = url;
    this.els.bgBlurVideo.src = url;
    this.els.mainVideo.load();
    this.els.bgBlurVideo.load();
    this._startLoop();
  }

  seekTo(sec) {
    this.els.mainVideo.currentTime = Math.max(0, sec);
    if (!this.els.bgBlurVideo.classList.contains('hidden')) {
      this.els.bgBlurVideo.currentTime = Math.max(0, sec);
    }
    this._renderTick();
  }

  togglePlay() {
    if (this.els.mainVideo.paused) {
      this.els.mainVideo.play().catch(() => {});
    } else {
      this.els.mainVideo.pause();
    }
  }

  applyCropPreview() {
    const { crop, effects, audio } = this.getState();
    const { mainVideo, bgBlurVideo, autotrackGuide, previewFrame, cropModeBadge, bannerOverlay } = this.els;

    mainVideo.classList.remove('mode-blur', 'mode-fit-black', 'mode-split-bottom');
    bgBlurVideo.classList.remove('mode-split-top');
    bgBlurVideo.classList.add('hidden');
    autotrackGuide.classList.add('hidden');
    previewFrame.classList.remove('draggable');

    const xPct = ((crop.x_offset + 1) * 0.5) * 100;
    const yPct = ((crop.y_offset + 1) * 0.5) * 100;
    const zoom = Number(crop.zoom || 1);
    const mirrorScale = crop.mirror ? -1 : 1;

    mainVideo.style.transform = `scale(${mirrorScale * zoom}, ${zoom})`;
    mainVideo.style.objectPosition = `${xPct.toFixed(1)}% ${yPct.toFixed(1)}%`;

    if (crop.mode === 'blur_bg') {
      mainVideo.classList.add('mode-blur');
      mainVideo.style.transform = `scale(${mirrorScale}, 1)`;
      mainVideo.style.objectPosition = '50% 50%';
      bgBlurVideo.classList.remove('hidden');
      bgBlurVideo.currentTime = mainVideo.currentTime;
      if (!mainVideo.paused) bgBlurVideo.play().catch(() => {});
      cropModeBadge.textContent = 'Режим: Размытый фон';
    } else if (crop.mode === 'fit_black') {
      mainVideo.classList.add('mode-fit-black');
      mainVideo.style.transform = `scale(${mirrorScale}, 1)`;
      mainVideo.style.objectPosition = '50% 50%';
      cropModeBadge.textContent = 'Режим: Вписать (чёрный)';
    } else if (crop.mode === 'split_top') {
      mainVideo.classList.add('mode-split-bottom');
      mainVideo.style.transform = `scale(${mirrorScale}, 1)`;
      mainVideo.style.objectPosition = '50% 50%';
      bgBlurVideo.classList.remove('hidden');
      bgBlurVideo.classList.add('mode-split-top');
      bgBlurVideo.style.objectPosition = `${xPct.toFixed(1)}% ${yPct.toFixed(1)}%`;
      bgBlurVideo.style.transform = `scale(${mirrorScale}, 1)`;
      bgBlurVideo.currentTime = mainVideo.currentTime;
      if (!mainVideo.paused) bgBlurVideo.play().catch(() => {});
      previewFrame.classList.add('draggable');
      cropModeBadge.textContent = 'Режим: Split (верх+низ)';
    } else if (crop.mode === 'autotrack') {
      mainVideo.style.transform = `scale(${mirrorScale}, 1)`;
      mainVideo.style.objectPosition = '50% 50%';
      autotrackGuide.classList.remove('hidden');
      cropModeBadge.textContent = 'Режим: Авто-трекинг OpenCV';
    } else if (crop.mode === 'zoom_pan') {
      previewFrame.classList.add('draggable');
      cropModeBadge.textContent = `Zoom ${zoom.toFixed(2)}x (X:${crop.x_offset.toFixed(2)} Y:${crop.y_offset.toFixed(2)})`;
    } else {
      previewFrame.classList.add('draggable');
      cropModeBadge.textContent = `Режим: Центр (X: ${crop.x_offset.toFixed(2)})`;
    }

    // Live CSS preview of CapCut filter, speed, voice volume, and top banner
    const filterMap = {
      none: '',
      warm_sunset: 'contrast(1.06) saturate(1.22) sepia(0.18)',
      cold_ice: 'contrast(1.08) saturate(0.92) hue-rotate(12deg)',
      bw_noir: 'grayscale(1) contrast(1.25)',
      vhs_rgb: 'contrast(1.1) saturate(0.85)',
      film_grain: 'contrast(1.06)',
    };
    mainVideo.style.filter = filterMap[effects?.capcut_filter || 'none'] || '';
    const spd = Number(effects?.speed || 1);
    mainVideo.playbackRate = spd;
    bgBlurVideo.playbackRate = spd;

    const vol = Number(audio?.voice_volume ?? 1);
    mainVideo.muted = vol <= 0.005;
    mainVideo.volume = Math.max(0, Math.min(1, vol));

    if (bannerOverlay) {
      const bText = (effects?.banner_text || '').trim();
      if (bText) {
        bannerOverlay.textContent = bText;
        bannerOverlay.className = `banner-overlay style-${effects.banner_style || 'white_box'}`;
      } else {
        bannerOverlay.className = 'banner-overlay hidden';
      }
    }
  }

  _startLoop() {
    if (this.rafId) return;
    const tick = () => {
      this._renderTick();
      this.rafId = requestAnimationFrame(tick);
    };
    this.rafId = requestAnimationFrame(tick);
  }

  _renderTick() {
    const state = this.getState();
    const { mainVideo, subtitleOverlay, previewFrame, timeReadout, chkLoopClip } = this.els;
    const t = mainVideo.currentTime || 0;
    const clip = state.activeClip;

    if (clip && chkLoopClip.checked && !mainVideo.paused && t >= clip.end) {
      mainVideo.currentTime = clip.start;
    }

    if (timeReadout) {
      const total = state.project ? state.project.duration : 0;
      timeReadout.textContent = `${this._fmt(t)} / ${this._fmt(total)}`;
    }

    renderLiveSubtitles(subtitleOverlay, previewFrame, state.words, t, state.subtitleStyle);
  }

  _fmt(sec) {
    const m = Math.floor(sec / 60);
    const s = (sec % 60).toFixed(1).padStart(4, '0');
    return `${String(m).padStart(2, '0')}:${s}`;
  }
}

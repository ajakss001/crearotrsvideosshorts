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

    // Horizontal drag in 'center' crop mode to pan 9:16 crop X-offset
    previewFrame.addEventListener('pointerdown', (e) => {
      const { crop } = this.getState();
      if (crop.mode !== 'center') return;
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
    const { crop } = this.getState();
    const { mainVideo, bgBlurVideo, autotrackGuide, previewFrame, cropModeBadge } = this.els;

    mainVideo.classList.remove('mode-blur');
    bgBlurVideo.classList.add('hidden');
    autotrackGuide.classList.add('hidden');
    previewFrame.classList.remove('draggable');

    if (crop.mode === 'blur_bg') {
      mainVideo.classList.add('mode-blur');
      mainVideo.style.objectPosition = '50% 50%';
      bgBlurVideo.classList.remove('hidden');
      bgBlurVideo.currentTime = mainVideo.currentTime;
      if (!mainVideo.paused) bgBlurVideo.play().catch(() => {});
      cropModeBadge.textContent = 'Режим: Размытый фон';
    } else if (crop.mode === 'autotrack') {
      mainVideo.style.objectPosition = '50% 50%';
      autotrackGuide.classList.remove('hidden');
      cropModeBadge.textContent = 'Режим: Авто-трекинг OpenCV';
    } else {
      const pct = ((crop.x_offset + 1) * 0.5) * 100;
      mainVideo.style.objectPosition = `${pct.toFixed(1)}% 50%`;
      previewFrame.classList.add('draggable');
      cropModeBadge.textContent = `Режим: Центр (X: ${crop.x_offset.toFixed(2)})`;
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

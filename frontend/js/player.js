/** Studio 9:16 video player, crop framing preview, direct overlay Drag-and-Drop, Snap Guides, Resize, and RAF loop. */

import { renderLiveSubtitles } from './subtitles.js';

export class StudioPlayer {
  constructor(els, getState, callbacks) {
    this.els = els;
    this.getState = getState;
    this.cb = typeof callbacks === 'function' ? { onOffsetDrag: callbacks } : (callbacks || {});
    this.rafId = null;

    this.dragMode = null; // 'video_x' | 'overlay' | 'resize'
    this.dragTarget = null; // 'banner' | 'subtitle'
    this.dragStartX = 0;
    this.dragStartY = 0;
    this.dragStartOffset = 0;
    this.dragStartXPct = 0.5;
    this.dragStartYPct = 0.5;
    this.dragStartSize = 44;

    this._bindEvents();
  }

  _snapCoord(val, targets) {
    for (const t of targets) {
      if (Math.abs(val - t) <= 0.02) return { val: t, snapped: t };
    }
    return { val, snapped: null };
  }

  _showSnapGuides(snapX, snapY) {
    const { snapGuideX, snapGuideY } = this.els;
    if (snapGuideX) {
      snapGuideX.classList.toggle('hidden', snapX === null);
      if (snapX !== null) snapGuideX.style.left = `${(snapX * 100).toFixed(2)}%`;
    }
    if (snapGuideY) {
      snapGuideY.classList.toggle('hidden', snapY === null);
      if (snapY !== null) snapGuideY.style.top = `${(snapY * 100).toFixed(2)}%`;
    }
  }

  _bindEvents() {
    const { mainVideo, bgBlurVideo, previewFrame, bannerOverlay, subtitleOverlay } = this.els;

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

    // Drag or resize Banner / Subtitle overlays directly on the 9:16 preview
    const bindOverlayPointer = (el, targetName) => {
      if (!el) return;
      el.addEventListener('pointerdown', (e) => {
        e.stopPropagation();
        const isResize = e.target.closest('.overlay-resize-handle');
        const st = this.getState();

        this.dragTarget = targetName;
        this.dragStartX = e.clientX;
        this.dragStartY = e.clientY;

        if (isResize) {
          this.dragMode = 'resize';
          this.dragStartSize =
            targetName === 'banner' ? (st.effects?.banner_font_size || 44) : (st.subtitleStyle?.font_size || 68);
        } else {
          this.dragMode = 'overlay';
          if (targetName === 'banner') {
            this.dragStartXPct = st.effects?.banner_x_pct ?? 0.5;
            this.dragStartYPct = st.effects?.banner_y_pct ?? 0.14;
          } else {
            const gIdx = Number(subtitleOverlay?.dataset.groupIndex ?? -1);
            const ov = (st.subtitleStyle?.segment_overrides || []).find((o) => o.group_index === gIdx);
            this.dragStartXPct = ov ? ov.x_pct : (st.subtitleStyle?.x_pct ?? 0.5);
            const posMap = { top: 0.16, center: 0.5, bottom: 0.82, custom: st.subtitleStyle?.y_pct ?? 0.82 };
            this.dragStartYPct = ov ? ov.y_pct : (posMap[st.subtitleStyle?.position] ?? 0.82);
          }
        }
        previewFrame.setPointerCapture(e.pointerId);
      });
    };

    bindOverlayPointer(bannerOverlay, 'banner');
    bindOverlayPointer(subtitleOverlay, 'subtitle');

    // Horizontal drag on video background to pan crop X-offset
    previewFrame.addEventListener('pointerdown', (e) => {
      const { crop } = this.getState();
      if (!['center', 'zoom_pan', 'split_top'].includes(crop.mode)) return;
      this.dragMode = 'video_x';
      this.dragStartX = e.clientX;
      this.dragStartOffset = crop.x_offset;
      previewFrame.setPointerCapture(e.pointerId);
    });

    previewFrame.addEventListener('pointermove', (e) => {
      if (!this.dragMode) return;
      const rect = previewFrame.getBoundingClientRect();
      const fw = rect.width || 360;
      const fh = rect.height || 640;

      if (this.dragMode === 'video_x') {
        const dx = e.clientX - this.dragStartX;
        const next = Math.max(-1, Math.min(1, this.dragStartOffset - dx / 140));
        this.cb.onOffsetDrag?.(Number(next.toFixed(2)));
        return;
      }

      if (this.dragMode === 'overlay') {
        const rawX = Math.max(0.06, Math.min(0.94, this.dragStartXPct + (e.clientX - this.dragStartX) / fw));
        const rawY = Math.max(0.05, Math.min(0.95, this.dragStartYPct + (e.clientY - this.dragStartY) / fh));
        const sx = this._snapCoord(rawX, [0.5]);
        const sy = this._snapCoord(rawY, [0.14, 0.5, 0.82]);
        this._showSnapGuides(sx.snapped, sy.snapped);

        const gIdx = Number(subtitleOverlay?.dataset.groupIndex ?? -1);
        this.cb.onOverlayTransform?.({
          target: this.dragTarget,
          x_pct: Number(sx.val.toFixed(3)),
          y_pct: Number(sy.val.toFixed(3)),
          group_index: gIdx,
          commit: false,
        });
        return;
      }

      if (this.dragMode === 'resize') {
        const delta = ((e.clientX - this.dragStartX) + (e.clientY - this.dragStartY)) * 0.22;
        const maxSz = this.dragTarget === 'banner' ? 120 : 160;
        const nextSize = Math.round(Math.max(20, Math.min(maxSz, this.dragStartSize + delta)));
        const gIdx = Number(subtitleOverlay?.dataset.groupIndex ?? -1);
        this.cb.onOverlayTransform?.({
          target: this.dragTarget,
          font_size: nextSize,
          group_index: gIdx,
          commit: false,
        });
      }
    });

    const endDrag = () => {
      if (this.dragMode === 'overlay' || this.dragMode === 'resize') {
        this._showSnapGuides(null, null);
        this.cb.onOverlayTransform?.({ target: this.dragTarget, commit: true });
      }
      this.dragMode = null;
      this.dragTarget = null;
    };
    previewFrame.addEventListener('pointerup', endDrag);
    previewFrame.addEventListener('pointercancel', endDrag);
  }

  loadSource(url) {
    this.els.mainVideo.src = url;
    this.els.bgBlurVideo.src = url;
    this.els.mainVideo.load();
    this.els.bgBlurVideo.load();
    this._startLoop();
  }

  seekTo(sec) {
    const v = this.els.mainVideo;
    const dur = Number.isFinite(v.duration) ? v.duration : (this.getState().project?.duration || 9999);
    const clamped = Math.max(0, Math.min(dur, sec));
    v.currentTime = clamped;
    if (!this.els.bgBlurVideo.classList.contains('hidden')) {
      this.els.bgBlurVideo.currentTime = clamped;
    }
    this._renderTick();
  }

  stepFrames(frames = 1) {
    const fps = this.getState().project?.fps || 30;
    this.els.mainVideo.pause();
    this.seekTo((this.els.mainVideo.currentTime || 0) + frames / fps);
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

    // Live CSS preview of Lumetri + CapCut filters
    const filterMap = {
      none: '',
      warm_sunset: 'contrast(1.06) saturate(1.22) sepia(0.18)',
      cold_ice: 'contrast(1.08) saturate(0.92) hue-rotate(12deg)',
      bw_noir: 'grayscale(1) contrast(1.25)',
      vhs_rgb: 'contrast(1.1) saturate(0.85)',
      film_grain: 'contrast(1.06)',
    };
    const lum = effects?.lumetri || {};
    const lumBrightness = 1 + (Number(lum.exposure) || 0) * 1.4;
    const lumContrast = Number(lum.contrast) || 1;
    const lumSat = Number(lum.saturation) || 1;
    const lumCss = `brightness(${lumBrightness.toFixed(2)}) contrast(${lumContrast.toFixed(2)}) saturate(${lumSat.toFixed(2)})`;
    const capCss = filterMap[effects?.capcut_filter || 'none'] || '';
    mainVideo.style.filter = `${lumCss} ${capCss}`.trim();

    const spd = Number(effects?.speed || 1);
    mainVideo.playbackRate = spd;
    bgBlurVideo.playbackRate = spd;

    const vol = Number(audio?.voice_volume ?? 1);
    mainVideo.muted = vol <= 0.005;
    mainVideo.volume = Math.max(0, Math.min(1, vol));

    // Free-positioned Banner preview matching ASS output 1-to-1
    if (bannerOverlay) {
      const bText = (effects?.banner_text || '').trim();
      if (bText) {
        const previewH = previewFrame.clientHeight || 640;
        const widthPct = effects?.banner_width_pct ?? 0.86;
        let bFont = effects?.banner_font_size ?? 44;
        if (effects?.banner_auto_fit) {
          const estLines = Math.ceil((bText.length * bFont * 0.58) / Math.max(320, 1080 * widthPct));
          if (estLines > 3) bFont = Math.max(22, Math.round(bFont * (3.2 / estLines)));
        }
        const scaledPx = Math.max(10, Math.round((bFont / 1920) * previewH));
        const bx = (effects?.banner_x_pct ?? 0.5) * 100;
        const by = (effects?.banner_y_pct ?? 0.14) * 100;
        const brot = effects?.banner_rotation ?? 0;

        bannerOverlay.className = `banner-overlay draggable-overlay style-${effects.banner_style || 'white_box'}`;
        bannerOverlay.style.left = `${bx.toFixed(2)}%`;
        bannerOverlay.style.top = `${by.toFixed(2)}%`;
        bannerOverlay.style.width = `${(widthPct * 100).toFixed(1)}%`;
        bannerOverlay.style.transform = `translate(-50%, -50%) rotate(${brot}deg)`;
        bannerOverlay.style.fontSize = `${scaledPx}px`;
        bannerOverlay.innerHTML = `${bText.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')}<span class="overlay-resize-handle" data-resize-target="banner" title="Потяните для масштаба"></span>`;
      } else {
        bannerOverlay.className = 'banner-overlay hidden';
        bannerOverlay.innerHTML = '';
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
    this.cb.onTick?.(t);
  }

  _fmt(sec) {
    const m = Math.floor(sec / 60);
    const s = (sec % 60).toFixed(1).padStart(4, '0');
    return `${String(m).padStart(2, '0')}:${s}`;
  }
}

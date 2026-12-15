/** Studio 9:16 video player, crop framing preview, direct overlay Drag-and-Drop, Snap Guides, Resize, and RAF loop. */

import { StudioAudioEngine } from './audio_engine.js';
import { renderLiveSubtitles } from './subtitles.js';

export class StudioPlayer {
  constructor(els, getState, callbacks) {
    this.els = els;
    this.getState = getState;
    this.cb = typeof callbacks === 'function' ? { onOffsetDrag: callbacks } : (callbacks || {});
    this.rafId = null;
    this.bypass = false;
    this.audioEngine = els.mainVideo ? new StudioAudioEngine(els.mainVideo) : null;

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
      if (this.audioEngine) {
        this.audioEngine.ensureConnected();
        this.audioEngine.resume();
        this.applyAudioSettings();
      }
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

    const { splitDividerHandle } = this.els;
    if (splitDividerHandle) {
      splitDividerHandle.addEventListener('pointerdown', (e) => {
        e.stopPropagation();
        e.preventDefault();
        this.dragMode = 'split_divider';
        previewFrame.setPointerCapture(e.pointerId);
      });
    }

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

      if (this.dragMode === 'split_divider') {
        const ratio = Math.max(0.2, Math.min(0.65, (e.clientY - rect.top) / fh));
        this.cb.onSplitDrag?.(Number(ratio.toFixed(2)), false);
        return;
      }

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
      } else if (this.dragMode === 'split_divider') {
        const st = this.getState();
        this.cb.onSplitDrag?.(st.crop?.streamer?.split_ratio ?? 0.38, true);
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

  _applyRectToVideo(videoEl, paneEl, rect, mirrorScale, project) {
    if (!videoEl || !paneEl || !rect) return;
    const pw = paneEl.clientWidth || 360;
    const ph = paneEl.clientHeight || 320;
    const boxAspect = pw / Math.max(1, ph);

    const srcW = videoEl.videoWidth || project?.width || 1920;
    const srcH = videoEl.videoHeight || project?.height || 1080;
    const vidAspect = srcW / Math.max(1, srcH);

    const rw = Math.max(0.05, Number(rect.w || 1));
    const rh = Math.max(0.05, Number(rect.h || 1));
    const rx = Math.max(0, Number(rect.x || 0));
    const ry = Math.max(0, Number(rect.y || 0));

    const cropAspect = (rw / rh) * vidAspect;
    let vidW;
    let vidH;
    if (cropAspect >= boxAspect) {
      vidH = ph / rh;
      vidW = vidH * vidAspect;
    } else {
      vidW = pw / rw;
      vidH = vidW / vidAspect;
    }

    const left = pw * 0.5 - (rx + rw * 0.5) * vidW;
    const top = ph * 0.5 - (ry + rh * 0.5) * vidH;

    videoEl.style.position = 'absolute';
    videoEl.style.maxWidth = 'none';
    videoEl.style.maxHeight = 'none';
    videoEl.style.width = `${vidW.toFixed(1)}px`;
    videoEl.style.height = `${vidH.toFixed(1)}px`;
    videoEl.style.left = `${left.toFixed(1)}px`;
    videoEl.style.top = `${top.toFixed(1)}px`;
    videoEl.style.objectFit = 'fill';
    videoEl.style.transform = mirrorScale < 0 ? 'scaleX(-1)' : '';
  }

  applyCropPreview() {
    const { crop, effects, audio, project } = this.getState();
    const {
      mainVideo,
      bgBlurVideo,
      streamerTopPane,
      streamerBotPane,
      splitDividerHandle,
      autotrackGuide,
      previewFrame,
      cropModeBadge,
      bannerOverlay,
    } = this.els;

    mainVideo.classList.remove('mode-blur', 'mode-fit-black', 'mode-split-bottom');
    bgBlurVideo.classList.remove('mode-split-top', 'mode-streamer-cam');
    bgBlurVideo.classList.add('hidden');
    autotrackGuide.classList.add('hidden');
    previewFrame.classList.remove('draggable', 'aspect-9-16', 'aspect-16-9', 'aspect-239-1');
    const aspect = crop.aspect_ratio || '9:16';
    previewFrame.classList.add(aspect === '16:9' ? 'aspect-16-9' : aspect === '2.39:1' ? 'aspect-239-1' : 'aspect-9-16');
    if (splitDividerHandle) splitDividerHandle.classList.add('hidden');

    // Reset panes and video inline geometry used by streamer_layout
    if (streamerTopPane) {
      streamerTopPane.style.top = '0';
      streamerTopPane.style.height = '100%';
      streamerTopPane.style.bottom = '0';
    }
    if (streamerBotPane) {
      streamerBotPane.style.top = '0';
      streamerBotPane.style.height = '100%';
      streamerBotPane.style.bottom = '0';
    }
    for (const v of [mainVideo, bgBlurVideo]) {
      v.style.position = '';
      v.style.width = '';
      v.style.height = '';
      v.style.left = '';
      v.style.top = '';
      v.style.maxWidth = '';
      v.style.maxHeight = '';
      v.style.objectFit = '';
    }

    const xPct = ((crop.x_offset + 1) * 0.5) * 100;
    const yPct = ((crop.y_offset + 1) * 0.5) * 100;
    const zoom = Number(crop.zoom || 1);
    const mirrorScale = crop.mirror ? -1 : 1;

    mainVideo.style.transform = `scale(${mirrorScale * zoom}, ${zoom})`;
    mainVideo.style.objectPosition = `${xPct.toFixed(1)}% ${yPct.toFixed(1)}%`;

    if (crop.mode === 'streamer_layout') {
      const stCfg = crop.streamer || {};
      const split = Math.max(0.2, Math.min(0.65, Number(stCfg.split_ratio ?? 0.38)));
      const splitPct = split * 100;

      if (streamerTopPane) {
        streamerTopPane.style.top = '0';
        streamerTopPane.style.height = `${splitPct.toFixed(1)}%`;
        streamerTopPane.style.bottom = 'auto';
      }
      if (streamerBotPane) {
        streamerBotPane.style.top = `${splitPct.toFixed(1)}%`;
        streamerBotPane.style.height = `${(100 - splitPct).toFixed(1)}%`;
        streamerBotPane.style.bottom = '0';
      }
      if (splitDividerHandle) {
        splitDividerHandle.classList.remove('hidden');
        splitDividerHandle.style.top = `${splitPct.toFixed(1)}%`;
      }

      bgBlurVideo.classList.remove('hidden');
      bgBlurVideo.classList.add('mode-streamer-cam');
      bgBlurVideo.currentTime = mainVideo.currentTime;
      if (!mainVideo.paused) bgBlurVideo.play().catch(() => {});

      this._applyRectToVideo(bgBlurVideo, streamerTopPane, stCfg.webcam_rect, mirrorScale, project);
      this._applyRectToVideo(mainVideo, streamerBotPane, stCfg.content_rect, mirrorScale, project);
      cropModeBadge.textContent = `Вебка + Видео (${Math.round(splitPct)}% / ${Math.round(100 - splitPct)}%)`;
    } else if (crop.mode === 'blur_bg') {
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
    const bloomBoost = Number(effects?.bloom_strength || 0) * 0.14;
    const lumBrightness = 1 + (Number(lum.exposure) || 0) * 1.4 + bloomBoost * 0.5;
    const lumContrast = (Number(lum.contrast) || 1) + bloomBoost;
    const lumSat = Number(lum.saturation) || 1;
    const lumCss = `brightness(${lumBrightness.toFixed(2)}) contrast(${lumContrast.toFixed(2)}) saturate(${lumSat.toFixed(2)})`;
    const capCss = filterMap[effects?.capcut_filter || 'none'] || '';
    mainVideo.style.filter = this.bypass ? '' : `${lumCss} ${capCss}`.trim();

    const spd = Number(effects?.speed || 1);
    mainVideo.playbackRate = spd;
    bgBlurVideo.playbackRate = spd;

    const vol = Number(audio?.voice_volume ?? 1);
    mainVideo.muted = vol <= 0.005;
    mainVideo.volume = this.audioEngine?.connected ? 1.0 : Math.max(0, Math.min(1, vol));
    this.applyAudioSettings();

    // Free-positioned CapCut Banner preview (font, letter-spacing, scale, stroke, color, animation)
    if (bannerOverlay) {
      const rawText = (effects?.banner_text || '').trim();
      if (rawText) {
        const bText = effects?.banner_uppercase ? rawText.toUpperCase() : rawText;
        const previewH = previewFrame.clientHeight || 640;
        const isWide = aspect === '16:9' || aspect === '2.39:1';
        const designH = isWide ? 1080 : 1920;
        const widthPct = effects?.banner_width_pct ?? 0.86;
        let bFont = effects?.banner_font_size ?? 44;
        if (isWide) bFont = Math.max(22, Math.round(bFont * (1080 / 1920) * 1.25));
        if (effects?.banner_auto_fit) {
          const baseCanvasW = isWide ? 1920 : 1080;
          const estLines = Math.ceil((bText.length * bFont * 0.58) / Math.max(320, baseCanvasW * widthPct));
          if (estLines > 3) bFont = Math.max(22, Math.round(bFont * (3.2 / estLines)));
        }
        const scaleMult = Math.max(0.5, Math.min(2.0, (effects?.banner_scale_pct ?? 100) / 100));
        const scaledPx = Math.max(10, Math.round((bFont / designH) * previewH));
        const bx = (effects?.banner_x_pct ?? 0.5) * 100;
        const by = (effects?.banner_y_pct ?? 0.14) * 100;
        const brot = effects?.banner_rotation ?? 0;
        const bAnim = effects?.banner_animation || 'fade_zoom';
        const bStyle = effects?.banner_style || 'white_box';
        const bSpacing = Number(effects?.banner_letter_spacing || 0);

        bannerOverlay.className = `banner-overlay draggable-overlay style-${bStyle} anim-${bAnim}`;
        bannerOverlay.style.left = `${bx.toFixed(2)}%`;
        bannerOverlay.style.top = `${by.toFixed(2)}%`;
        bannerOverlay.style.width = `${(widthPct * 100).toFixed(1)}%`;
        bannerOverlay.style.transform = `translate(-50%, -50%) rotate(${brot}deg) scale(${scaleMult.toFixed(2)})`;
        bannerOverlay.style.fontFamily = `"${effects?.banner_font || 'Montserrat ExtraBold'}", "Segoe UI", sans-serif`;
        bannerOverlay.style.fontSize = `${scaledPx}px`;
        bannerOverlay.style.letterSpacing = `${(bSpacing * 0.55).toFixed(1)}px`;

        if (bStyle === 'clean_text' || bStyle === 'cinema_glass' || bStyle === 'neon_glow') {
          bannerOverlay.style.color = effects?.banner_color || '#FFFFFF';
        } else {
          bannerOverlay.style.color = '';
        }

        if (bStyle === 'clean_text') {
          const sw = Number(effects?.banner_stroke_width ?? 4);
          const sc = effects?.banner_stroke_color || '#000000';
          bannerOverlay.style.webkitTextStroke = sw > 0 ? `${Math.max(0.5, sw * 0.28).toFixed(1)}px ${sc}` : '0px';
          bannerOverlay.style.textShadow = effects?.banner_shadow === false ? 'none' : '0 2px 6px #000, 0 0 4px #000';
        } else {
          bannerOverlay.style.webkitTextStroke = '';
          bannerOverlay.style.textShadow = '';
        }

        const esc = bText.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
        bannerOverlay.innerHTML = `${esc}<span class="overlay-resize-handle" data-resize-target="banner" title="Потяните для масштаба"></span>`;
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

    if (this.audioEngine && this.audioEngine.connected) {
      const db = mainVideo.paused ? -60 : this.audioEngine.getPeakDb();
      const fillEl = document.getElementById('vuMeterFill');
      const lblEl = document.getElementById('vuPeakLabel');
      if (fillEl) {
        const pct = Math.max(0, Math.min(100, ((db + 54) / 54) * 100));
        fillEl.style.width = `${pct.toFixed(0)}%`;
      }
      if (lblEl) {
        lblEl.textContent = db <= -58 ? '-∞' : `${db.toFixed(0)}dB`;
      }
    }
  }

  setBypass(flag) {
    this.bypass = Boolean(flag);
    this.applyCropPreview();
  }

  applyAudioSettings() {
    if (!this.audioEngine) return;
    const { audio } = this.getState();
    this.audioEngine.applySettings(audio, this.bypass);
  }

  _fmt(sec) {
    const m = Math.floor(sec / 60);
    const s = (sec % 60).toFixed(1).padStart(4, '0');
    return `${String(m).padStart(2, '0')}:${s}`;
  }
}

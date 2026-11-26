/** Interactive Premiere/CapCut-style multi-lane canvas timeline with scrubbing, waveform, heatmap, beat-sync & SFX markers. */

export class StudioTimeline {
  constructor(canvasEl, scrollWrapEl, callbacks) {
    this.canvas = canvasEl;
    this.scrollWrap = scrollWrapEl;
    this.cb = callbacks || {};

    this.peaks = [];
    this.heatmap = [];
    this.beats = [];
    this.sfxMarkers = [];
    this.clips = [];
    this.activeClip = null;
    this.duration = 0;
    this.currentTime = 0;
    this.zoom = 1.0;
    this.snapToBeat = true;

    this.dragMode = null; // 'playhead' | 'in' | 'out'
    this._lastState = {};

    this._bindEvents();
  }

  setWaveform(peaks) {
    this.peaks = Array.isArray(peaks) ? peaks : [];
    this.render();
  }

  setHeatmap(heatmap) {
    this.heatmap = Array.isArray(heatmap) ? heatmap : [];
    this.render();
  }

  setBeats(beats) {
    this.beats = Array.isArray(beats) ? beats : [];
    this.render();
  }

  setSfxMarkers(markers) {
    this.sfxMarkers = Array.isArray(markers) ? markers : [];
    this.render();
  }

  setSnapToBeat(enabled) {
    this.snapToBeat = Boolean(enabled);
  }

  setZoom(zoom) {
    this.zoom = Math.max(1.0, Math.min(8.0, Number(zoom) || 1.0));
    this.render();
  }

  updateState({ currentTime, duration, activeClip, clips, sfxMarkers }) {
    if (typeof currentTime === 'number') this.currentTime = currentTime;
    if (typeof duration === 'number') this.duration = duration;
    if (activeClip !== undefined) this.activeClip = activeClip;
    if (clips !== undefined) this.clips = clips;
    if (sfxMarkers !== undefined) this.sfxMarkers = sfxMarkers;
    this.render();
  }

  _getCanvasMetrics() {
    const wrapW = (this.scrollWrap && this.scrollWrap.clientWidth) || 640;
    const width = Math.max(320, Math.round(wrapW * this.zoom));
    const height = 112;
    return { width, height };
  }

  _xToTime(x, width) {
    if (this.duration <= 0) return 0;
    return Math.max(0, Math.min(this.duration, (x / width) * this.duration));
  }

  _timeToX(t, width) {
    if (this.duration <= 0) return 0;
    return (t / this.duration) * width;
  }

  _maybeSnapTime(t) {
    if (!this.snapToBeat || !this.beats.length) return t;
    // Beat timestamps are relative to clip start when music starts at clip start;
    // support matching against either clip-relative or project time
    const clipStart = this.activeClip ? this.activeClip.start : 0;
    let bestT = t;
    let bestDist = 0.18;
    for (const b of this.beats) {
      const candidates = [b, clipStart + b];
      for (const c of candidates) {
        const d = Math.abs(c - t);
        if (d < bestDist) {
          bestDist = d;
          bestT = c;
        }
      }
    }
    return bestT;
  }

  _bindEvents() {
    if (!this.canvas) return;

    this.canvas.addEventListener('pointerdown', (e) => {
      if (this.duration <= 0) return;
      const rect = this.canvas.getBoundingClientRect();
      const x = e.clientX - rect.left;
      const y = e.clientY - rect.top;
      const width = rect.width || 1;

      // Check SFX badge click in SFX lane (y >= 88)
      if (y >= 86) {
        for (const m of this.sfxMarkers) {
          const mx = this._timeToX(m.time, width);
          if (Math.abs(x - mx) <= 22) {
            if (e.button === 2 || e.shiftKey) {
              this.cb.onDeleteSfx?.(m.id);
              return;
            }
            this.cb.onSeek?.(m.time);
            return;
          }
        }
      }

      // Check In / Out handles if activeClip is set
      if (this.activeClip && y >= 26 && y <= 84) {
        const inX = this._timeToX(this.activeClip.start, width);
        const outX = this._timeToX(this.activeClip.end, width);
        if (Math.abs(x - inX) <= 9) {
          this.dragMode = 'in';
          this.canvas.setPointerCapture(e.pointerId);
          return;
        }
        if (Math.abs(x - outX) <= 9) {
          this.dragMode = 'out';
          this.canvas.setPointerCapture(e.pointerId);
          return;
        }
      }

      this.dragMode = 'playhead';
      this.canvas.setPointerCapture(e.pointerId);
      const t = this._xToTime(x, width);
      this.cb.onSeek?.(t);
    });

    this.canvas.addEventListener('pointermove', (e) => {
      const rect = this.canvas.getBoundingClientRect();
      const x = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
      const y = e.clientY - rect.top;
      const width = rect.width || 1;

      if (!this.dragMode) {
        // Hover cursor hint for handles
        if (this.activeClip && y >= 26 && y <= 84) {
          const inX = this._timeToX(this.activeClip.start, width);
          const outX = this._timeToX(this.activeClip.end, width);
          this.canvas.style.cursor =
            Math.abs(x - inX) <= 9 || Math.abs(x - outX) <= 9 ? 'ew-resize' : 'pointer';
        } else {
          this.canvas.style.cursor = 'pointer';
        }
        return;
      }

      let t = this._xToTime(x, width);
      if (this.dragMode === 'playhead') {
        this.cb.onSeek?.(t);
      } else if (this.dragMode === 'in' && this.activeClip) {
        t = this._maybeSnapTime(t);
        const clamped = Math.max(0, Math.min(this.activeClip.end - 0.5, t));
        this.cb.onTrimChange?.(Number(clamped.toFixed(2)), this.activeClip.end, false);
      } else if (this.dragMode === 'out' && this.activeClip) {
        t = this._maybeSnapTime(t);
        const clamped = Math.min(this.duration, Math.max(this.activeClip.start + 0.5, t));
        this.cb.onTrimChange?.(this.activeClip.start, Number(clamped.toFixed(2)), false);
      }
    });

    const endDrag = () => {
      if (this.dragMode === 'in' || this.dragMode === 'out') {
        if (this.activeClip) {
          this.cb.onTrimChange?.(this.activeClip.start, this.activeClip.end, true);
        }
      }
      this.dragMode = null;
    };
    this.canvas.addEventListener('pointerup', endDrag);
    this.canvas.addEventListener('pointercancel', endDrag);
    this.canvas.addEventListener('contextmenu', (e) => e.preventDefault());

    if (this.scrollWrap) {
      this.scrollWrap.addEventListener(
        'wheel',
        (e) => {
          if (e.ctrlKey) {
            e.preventDefault();
            const delta = e.deltaY < 0 ? 0.5 : -0.5;
            const next = Math.max(1.0, Math.min(8.0, Number((this.zoom + delta).toFixed(1))));
            this.setZoom(next);
            this.cb.onZoomChange?.(next);
          }
        },
        { passive: false }
      );
    }

    window.addEventListener('resize', () => this.render());
  }

  render() {
    if (!this.canvas) return;
    const { width, height } = this._getCanvasMetrics();
    const dpr = window.devicePixelRatio || 1;
    if (this.canvas.width !== Math.round(width * dpr) || this.canvas.height !== Math.round(height * dpr)) {
      this.canvas.width = Math.round(width * dpr);
      this.canvas.height = Math.round(height * dpr);
      this.canvas.style.width = `${width}px`;
      this.canvas.style.height = `${height}px`;
    }

    const ctx = this.canvas.getContext('2d');
    if (!ctx) return;
    ctx.save();
    ctx.scale(dpr, dpr);

    // 1. Background lanes
    ctx.fillStyle = '#0d121d';
    ctx.fillRect(0, 0, width, height);

    ctx.fillStyle = '#121928';
    ctx.fillRect(0, 0, width, 20); // Ruler
    ctx.fillRect(0, 28, width, 24); // Video clip lane
    ctx.fillRect(0, 54, width, 32); // Waveform lane
    ctx.fillRect(0, 88, width, 22); // SFX lane

    // Lane labels
    ctx.fillStyle = 'rgba(148, 163, 184, 0.55)';
    ctx.font = '10px Segoe UI, sans-serif';
    ctx.fillText('КЛИП', 6, 44);
    ctx.fillText('ЗВУК', 6, 73);
    ctx.fillText('SFX', 6, 103);

    const dur = this.duration;
    if (dur > 0) {
      // 2. Time Ruler ticks
      const stepSec = dur / this.zoom > 120 ? 15 : dur / this.zoom > 45 ? 5 : dur / this.zoom > 15 ? 2 : 1;
      ctx.strokeStyle = 'rgba(148, 163, 184, 0.28)';
      ctx.fillStyle = '#94a3b8';
      ctx.font = '10px monospace';
      for (let t = 0; t <= dur; t += stepSec) {
        const x = this._timeToX(t, width);
        ctx.beginPath();
        ctx.moveTo(x, 12);
        ctx.lineTo(x, 20);
        ctx.stroke();
        if (x < width - 26) {
          const mm = Math.floor(t / 60);
          const ss = Math.floor(t % 60);
          ctx.fillText(`${mm}:${String(ss).padStart(2, '0')}`, x + 3, 11);
        }
      }

      // 3. Beat-Sync markers (cyan ticks across waveform & ruler)
      if (this.beats.length) {
        const baseOffset = this.activeClip ? this.activeClip.start : 0;
        const maxClipEnd = this.activeClip ? this.activeClip.end : dur;
        ctx.strokeStyle = 'rgba(0, 229, 255, 0.36)';
        ctx.fillStyle = '#00e5ff';
        for (const b of this.beats) {
          const bt = baseOffset + b;
          if (bt > maxClipEnd || bt > dur) continue;
          const bx = this._timeToX(bt, width);
          ctx.beginPath();
          ctx.moveTo(bx, 18);
          ctx.lineTo(bx, 86);
          ctx.stroke();
          ctx.fillRect(bx - 1.5, 16, 3, 4);
        }
      }

      // 4. Other clips dim outlines
      for (const c of this.clips) {
        if (this.activeClip && c.id === this.activeClip.id) continue;
        const cx1 = this._timeToX(c.start, width);
        const cx2 = this._timeToX(c.end, width);
        ctx.fillStyle = 'rgba(56, 189, 248, 0.10)';
        ctx.fillRect(cx1, 30, Math.max(2, cx2 - cx1), 20);
      }

      // 5. Active clip region + In/Out handles
      if (this.activeClip) {
        const ax1 = this._timeToX(this.activeClip.start, width);
        const ax2 = this._timeToX(this.activeClip.end, width);
        const aw = Math.max(4, ax2 - ax1);

        // Dim outside active clip
        ctx.fillStyle = 'rgba(2, 6, 14, 0.45)';
        ctx.fillRect(0, 28, ax1, 58);
        ctx.fillRect(ax2, 28, width - ax2, 58);

        // Active bar
        ctx.fillStyle = 'rgba(0, 229, 255, 0.22)';
        ctx.fillRect(ax1, 29, aw, 22);
        ctx.strokeStyle = '#00e5ff';
        ctx.lineWidth = 1.5;
        ctx.strokeRect(ax1, 29, aw, 22);

        // In / Out Handles
        ctx.fillStyle = '#00e5ff';
        ctx.fillRect(ax1 - 3, 27, 6, 26);
        ctx.fillRect(ax2 - 3, 27, 6, 26);

        // Retention Heatmap strip under active clip (y=21..27)
        if (this.heatmap.length) {
          const binW = Math.max(2, aw / this.heatmap.length);
          this.heatmap.forEach((h, idx) => {
            ctx.fillStyle =
              h.level === 'hot' ? '#00e676' : h.level === 'mid' ? '#ffd60a' : '#ff4d6d';
            ctx.fillRect(ax1 + idx * binW, 21, Math.ceil(binW), 5);
          });
        }
      }

      // 6. Audio Waveform Peaks (y=54..86)
      if (this.peaks.length) {
        const n = this.peaks.length;
        const barW = Math.max(1, width / n);
        const midY = 70;
        for (let i = 0; i < n; i++) {
          const p = this.peaks[i] || 0;
          const barH = Math.max(1.5, p * 14);
          const x = (i / n) * width;
          const t = (i / n) * dur;
          const inActive = this.activeClip && t >= this.activeClip.start && t <= this.activeClip.end;
          ctx.fillStyle = inActive ? '#38bdf8' : 'rgba(148, 163, 184, 0.42)';
          ctx.fillRect(x, midY - barH, Math.max(1, barW - 0.4), barH * 2);
        }
      }

      // 7. SFX Markers lane (y=88..110)
      for (const m of this.sfxMarkers) {
        const mx = this._timeToX(m.time, width);
        ctx.fillStyle = '#a855f7';
        ctx.beginPath();
        ctx.roundRect?.(mx - 20, 91, 40, 16, 4);
        if (!ctx.roundRect) ctx.rect(mx - 20, 91, 40, 16);
        ctx.fill();
        ctx.fillStyle = '#ffffff';
        ctx.font = 'bold 9px Segoe UI, sans-serif';
        ctx.textAlign = 'center';
        ctx.fillText(m.name.toUpperCase(), mx, 102);
        ctx.textAlign = 'left';
      }

      // 8. Playhead cursor
      const px = this._timeToX(this.currentTime, width);
      ctx.strokeStyle = '#ffffff';
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(px, 0);
      ctx.lineTo(px, height);
      ctx.stroke();

      ctx.fillStyle = '#ff4d6d';
      ctx.beginPath();
      ctx.moveTo(px - 6, 0);
      ctx.lineTo(px + 6, 0);
      ctx.lineTo(px, 9);
      ctx.closePath();
      ctx.fill();
    }

    ctx.restore();
  }
}

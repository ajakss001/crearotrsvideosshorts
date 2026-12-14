/** Interactive Apple Pro-style multi-lane virtualized canvas timeline with scrubbing, waveform, heatmap, beat-sync & SFX markers. */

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
    this.spacer = null;

    this._ensureSpacer();
    this._bindEvents();
  }

  _ensureSpacer() {
    if (!this.canvas || !this.scrollWrap) return;
    let spacer = this.scrollWrap.querySelector('.timeline-spacer');
    if (!spacer) {
      spacer = document.createElement('div');
      spacer.className = 'timeline-spacer';
      spacer.style.position = 'relative';
      spacer.style.height = '112px';
      spacer.style.minWidth = '100%';
      if (this.canvas.parentElement === this.scrollWrap) {
        this.scrollWrap.insertBefore(spacer, this.canvas);
        spacer.appendChild(this.canvas);
      } else {
        this.scrollWrap.appendChild(spacer);
        spacer.appendChild(this.canvas);
      }
    }
    this.canvas.style.position = 'sticky';
    this.canvas.style.left = '0px';
    this.canvas.style.top = '0px';
    this.canvas.style.display = 'block';
    this.spacer = spacer;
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
    const nextZoom = Math.max(1.0, Math.min(8.0, Number(zoom) || 1.0));
    const oldZoom = this.zoom || 1.0;
    this.zoom = nextZoom;

    if (this.scrollWrap && nextZoom !== oldZoom) {
      const viewportW = Math.max(320, this.scrollWrap.clientWidth || 640);
      const nextTotalW = Math.max(viewportW, Math.round(viewportW * nextZoom));
      if (this.spacer) {
        this.spacer.style.width = `${nextTotalW}px`;
      }
      if (this.duration > 0) {
        const focusX = (this.currentTime / this.duration) * nextTotalW;
        this.scrollWrap.scrollLeft = Math.max(0, Math.min(nextTotalW - viewportW, focusX - viewportW * 0.5));
      } else {
        this.scrollWrap.scrollLeft = 0;
      }
    }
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
    const viewportW = Math.max(320, (this.scrollWrap && this.scrollWrap.clientWidth) || 640);
    const totalW = Math.max(viewportW, Math.round(viewportW * this.zoom));
    const height = 112;
    return { viewportW, totalW, height };
  }

  _xToTime(x, totalW) {
    if (this.duration <= 0) return 0;
    return Math.max(0, Math.min(this.duration, (x / totalW) * this.duration));
  }

  _timeToX(t, totalW) {
    if (this.duration <= 0) return 0;
    return (t / this.duration) * totalW;
  }

  _maybeSnapTime(t) {
    if (!this.snapToBeat || !this.beats.length) return t;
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

  _virtualX(clientX) {
    const rect = this.canvas.getBoundingClientRect();
    const scrollLeft = (this.scrollWrap && this.scrollWrap.scrollLeft) || 0;
    const { totalW } = this._getCanvasMetrics();
    return Math.max(0, Math.min(totalW, clientX - rect.left + scrollLeft));
  }

  _bindEvents() {
    if (!this.canvas) return;

    this.canvas.addEventListener('pointerdown', (e) => {
      if (this.duration <= 0) return;
      const rect = this.canvas.getBoundingClientRect();
      const { totalW } = this._getCanvasMetrics();
      const x = this._virtualX(e.clientX);
      const y = e.clientY - rect.top;

      // Check SFX badge click in SFX lane (y >= 86)
      if (y >= 86) {
        for (const m of this.sfxMarkers) {
          const mx = this._timeToX(m.time, totalW);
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
        const inX = this._timeToX(this.activeClip.start, totalW);
        const outX = this._timeToX(this.activeClip.end, totalW);
        if (Math.abs(x - inX) <= 10) {
          this.dragMode = 'in';
          this.canvas.setPointerCapture(e.pointerId);
          return;
        }
        if (Math.abs(x - outX) <= 10) {
          this.dragMode = 'out';
          this.canvas.setPointerCapture(e.pointerId);
          return;
        }
      }

      this.dragMode = 'playhead';
      this.canvas.setPointerCapture(e.pointerId);
      const t = this._xToTime(x, totalW);
      this.cb.onSeek?.(t);
    });

    this.canvas.addEventListener('pointermove', (e) => {
      const rect = this.canvas.getBoundingClientRect();
      const { totalW } = this._getCanvasMetrics();
      const x = this._virtualX(e.clientX);
      const y = e.clientY - rect.top;

      if (!this.dragMode) {
        if (this.activeClip && y >= 26 && y <= 84) {
          const inX = this._timeToX(this.activeClip.start, totalW);
          const outX = this._timeToX(this.activeClip.end, totalW);
          this.canvas.style.cursor =
            Math.abs(x - inX) <= 10 || Math.abs(x - outX) <= 10 ? 'ew-resize' : 'pointer';
        } else {
          this.canvas.style.cursor = 'pointer';
        }
        return;
      }

      let t = this._xToTime(x, totalW);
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
        'scroll',
        () => {
          this.render();
        },
        { passive: true }
      );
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
    this._ensureSpacer();

    const { viewportW, totalW, height } = this._getCanvasMetrics();
    if (this.spacer && this.spacer.style.width !== `${totalW}px`) {
      this.spacer.style.width = `${totalW}px`;
    }

    // Never grow canvas pixel width with zoom — keep bitmap locked to visible viewport
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const targetPxW = Math.round(viewportW * dpr);
    const targetPxH = Math.round(height * dpr);
    if (this.canvas.width !== targetPxW || this.canvas.height !== targetPxH) {
      this.canvas.width = targetPxW;
      this.canvas.height = targetPxH;
    }
    if (this.canvas.style.width !== `${viewportW}px`) {
      this.canvas.style.width = `${viewportW}px`;
      this.canvas.style.height = `${height}px`;
    }

    const ctx = this.canvas.getContext('2d');
    if (!ctx) return;

    const scrollLeft = (this.scrollWrap && this.scrollWrap.scrollLeft) || 0;
    const visMin = scrollLeft - 60;
    const visMax = scrollLeft + viewportW + 60;

    ctx.save();
    ctx.scale(dpr, dpr);

    // 1. Apple Pro dark background lanes across viewport
    ctx.fillStyle = '#09090b';
    ctx.fillRect(0, 0, viewportW, height);

    ctx.fillStyle = '#121215';
    ctx.fillRect(0, 0, viewportW, 20); // Ruler
    ctx.fillRect(0, 28, viewportW, 24); // Video clip lane
    ctx.fillRect(0, 54, viewportW, 32); // Waveform lane
    ctx.fillRect(0, 88, viewportW, 22); // SFX lane

    const dur = this.duration;
    if (dur > 0) {
      ctx.save();
      ctx.translate(-scrollLeft, 0);

      // 2. Time Ruler ticks (adaptive density)
      const pxPerSec = totalW / dur;
      const stepSec = pxPerSec < 8 ? 15 : pxPerSec < 20 ? 5 : pxPerSec < 50 ? 2 : 1;
      ctx.strokeStyle = 'rgba(255, 255, 255, 0.16)';
      ctx.fillStyle = '#8e8e93';
      ctx.font = '10px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';

      const tStart = Math.max(0, Math.floor((visMin / totalW) * dur / stepSec) * stepSec);
      const tEnd = Math.min(dur, Math.ceil((visMax / totalW) * dur / stepSec) * stepSec);
      for (let t = tStart; t <= tEnd; t += stepSec) {
        const x = this._timeToX(t, totalW);
        ctx.beginPath();
        ctx.moveTo(x, 12);
        ctx.lineTo(x, 20);
        ctx.stroke();
        if (x < totalW - 26) {
          const mm = Math.floor(t / 60);
          const ss = Math.floor(t % 60);
          ctx.fillText(`${mm}:${String(ss).padStart(2, '0')}`, x + 3, 11);
        }
      }

      // 3. Beat-Sync markers
      if (this.beats.length) {
        const baseOffset = this.activeClip ? this.activeClip.start : 0;
        const maxClipEnd = this.activeClip ? this.activeClip.end : dur;
        ctx.strokeStyle = 'rgba(255, 255, 255, 0.22)';
        ctx.fillStyle = '#d1d1d6';
        for (const b of this.beats) {
          const bt = baseOffset + b;
          if (bt > maxClipEnd || bt > dur) continue;
          const bx = this._timeToX(bt, totalW);
          if (bx < visMin || bx > visMax) continue;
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
        const cx1 = this._timeToX(c.start, totalW);
        const cx2 = this._timeToX(c.end, totalW);
        if (cx2 < visMin || cx1 > visMax) continue;
        ctx.fillStyle = 'rgba(255, 255, 255, 0.06)';
        ctx.fillRect(cx1, 30, Math.max(2, cx2 - cx1), 20);
      }

      // 5. Active clip region + In/Out handles
      if (this.activeClip) {
        const ax1 = this._timeToX(this.activeClip.start, totalW);
        const ax2 = this._timeToX(this.activeClip.end, totalW);
        const aw = Math.max(4, ax2 - ax1);

        // Dim outside active clip (only within visible span)
        ctx.fillStyle = 'rgba(0, 0, 0, 0.48)';
        if (ax1 > visMin) {
          const leftStart = Math.max(0, visMin);
          ctx.fillRect(leftStart, 28, Math.max(0, Math.min(ax1, visMax) - leftStart), 58);
        }
        if (ax2 < visMax) {
          const rightStart = Math.max(ax2, visMin);
          const rightEnd = Math.min(totalW, visMax);
          if (rightEnd > rightStart) {
            ctx.fillRect(rightStart, 28, rightEnd - rightStart, 58);
          }
        }

        // Active bar (Apple silver/graphite glass highlight)
        if (ax2 >= visMin && ax1 <= visMax) {
          ctx.fillStyle = 'rgba(255, 255, 255, 0.14)';
          ctx.fillRect(ax1, 29, aw, 22);
          ctx.strokeStyle = '#f5f5f7';
          ctx.lineWidth = 1.5;
          ctx.strokeRect(ax1, 29, aw, 22);

          // In / Out Handles
          ctx.fillStyle = '#f5f5f7';
          ctx.fillRect(ax1 - 3, 27, 6, 26);
          ctx.fillRect(ax2 - 3, 27, 6, 26);
        }

        // Retention Heatmap strip under active clip (y=21..26)
        if (this.heatmap.length && ax2 >= visMin && ax1 <= visMax) {
          const binW = Math.max(2, aw / this.heatmap.length);
          this.heatmap.forEach((h, idx) => {
            const hx = ax1 + idx * binW;
            if (hx + binW < visMin || hx > visMax) return;
            ctx.fillStyle =
              h.level === 'hot' ? '#30d158' : h.level === 'mid' ? '#ffd60a' : '#ff453a';
            ctx.fillRect(hx, 21, Math.ceil(binW), 5);
          });
        }
      }

      // 6. Audio Waveform Peaks (y=54..86)
      if (this.peaks.length) {
        const n = this.peaks.length;
        const barW = Math.max(1, totalW / n);
        const midY = 70;
        const iStart = Math.max(0, Math.floor((visMin / totalW) * n));
        const iEnd = Math.min(n - 1, Math.ceil((visMax / totalW) * n));
        for (let i = iStart; i <= iEnd; i++) {
          const p = this.peaks[i] || 0;
          const barH = Math.max(1.5, p * 14);
          const x = (i / n) * totalW;
          const t = (i / n) * dur;
          const inActive = this.activeClip && t >= this.activeClip.start && t <= this.activeClip.end;
          ctx.fillStyle = inActive ? '#e5e5ea' : 'rgba(142, 142, 147, 0.42)';
          ctx.fillRect(x, midY - barH, Math.max(1, barW - 0.4), barH * 2);
        }
      }

      // 7. SFX Markers lane (y=88..110)
      for (const m of this.sfxMarkers) {
        const mx = this._timeToX(m.time, totalW);
        if (mx < visMin || mx > visMax) continue;
        ctx.fillStyle = '#3a3a3c';
        ctx.strokeStyle = 'rgba(255, 255, 255, 0.28)';
        ctx.lineWidth = 1;
        ctx.beginPath();
        if (ctx.roundRect) {
          ctx.roundRect(mx - 20, 91, 40, 16, 4);
        } else {
          ctx.rect(mx - 20, 91, 40, 16);
        }
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = '#f5f5f7';
        ctx.font = 'bold 9px -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif';
        ctx.textAlign = 'center';
        ctx.fillText(m.name.toUpperCase(), mx, 102);
        ctx.textAlign = 'left';
      }

      // 8. Playhead cursor
      const px = this._timeToX(this.currentTime, totalW);
      if (px >= visMin && px <= visMax) {
        ctx.strokeStyle = '#ffffff';
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(px, 0);
        ctx.lineTo(px, height);
        ctx.stroke();

        ctx.fillStyle = '#ff453a';
        ctx.beginPath();
        ctx.moveTo(px - 6, 0);
        ctx.lineTo(px + 6, 0);
        ctx.lineTo(px, 9);
        ctx.closePath();
        ctx.fill();
      }

      ctx.restore();
    }

    // 9. Sticky left lane labels
    ctx.fillStyle = 'rgba(18, 18, 21, 0.85)';
    ctx.fillRect(0, 28, 38, 82);
    ctx.fillStyle = 'rgba(174, 174, 178, 0.72)';
    ctx.font = '600 9px -apple-system, BlinkMacSystemFont, Segoe UI, sans-serif';
    ctx.fillText('КЛИП', 6, 44);
    ctx.fillText('ЗВУК', 6, 73);
    ctx.fillText('SFX', 6, 103);

    ctx.restore();
  }
}

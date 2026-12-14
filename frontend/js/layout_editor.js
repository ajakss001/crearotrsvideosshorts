/** Twitch-style 16:9 interactive crop box editor for Webcam + Content split layout. */

export class StreamerLayoutEditor {
  constructor(els, getStreamerState, onChange) {
    this.els = els;
    this.getStreamerState = getStreamerState;
    this.onChange = onChange;

    this.dragTarget = null; // 'webcam_rect' | 'content_rect'
    this.dragAction = null; // 'move' | 'resize'
    this.startX = 0;
    this.startY = 0;
    this.origRect = null;

    this._bindEvents();
  }

  loadSource(url) {
    if (!this.els.sourceVideo) return;
    this.els.sourceVideo.src = url;
    this.els.sourceVideo.load();
  }

  syncVideoTime(sec) {
    const v = this.els.sourceVideo;
    if (!v || !v.src || this.els.panel?.classList.contains('hidden')) return;
    if (Math.abs((v.currentTime || 0) - sec) > 0.25 && v.paused) {
      v.currentTime = Math.max(0, sec);
    }
  }

  syncFromState() {
    const st = this.getStreamerState();
    if (!st) return;
    this._applyBox(this.els.webcamBox, st.webcam_rect);
    this._applyBox(this.els.contentBox, st.content_rect);
  }

  _applyBox(boxEl, rect) {
    if (!boxEl || !rect) return;
    boxEl.style.left = `${(rect.x * 100).toFixed(2)}%`;
    boxEl.style.top = `${(rect.y * 100).toFixed(2)}%`;
    boxEl.style.width = `${(rect.w * 100).toFixed(2)}%`;
    boxEl.style.height = `${(rect.h * 100).toFixed(2)}%`;
  }

  _bindEvents() {
    const { container, webcamBox, contentBox } = this.els;
    if (!container || !webcamBox || !contentBox) return;

    const bindBox = (boxEl, rectKey) => {
      boxEl.addEventListener('pointerdown', (e) => {
        e.stopPropagation();
        e.preventDefault();
        const st = this.getStreamerState();
        this.dragTarget = rectKey;
        this.dragAction = e.target.closest('.le-resize') ? 'resize' : 'move';
        this.startX = e.clientX;
        this.startY = e.clientY;
        this.origRect = { ...st[rectKey] };
        container.setPointerCapture(e.pointerId);
      });
    };

    bindBox(webcamBox, 'webcam_rect');
    bindBox(contentBox, 'content_rect');

    container.addEventListener('pointermove', (e) => {
      if (!this.dragTarget || !this.origRect) return;
      const bounds = container.getBoundingClientRect();
      const cw = bounds.width || 1;
      const ch = bounds.height || 1;
      const dx = (e.clientX - this.startX) / cw;
      const dy = (e.clientY - this.startY) / ch;

      const next = { ...this.origRect };
      if (this.dragAction === 'move') {
        next.x = Math.max(0, Math.min(1 - next.w, next.x + dx));
        next.y = Math.max(0, Math.min(1 - next.h, next.y + dy));
      } else {
        next.w = Math.max(0.08, Math.min(1 - next.x, next.w + dx));
        next.h = Math.max(0.08, Math.min(1 - next.y, next.h + dy));
      }

      next.x = Number(next.x.toFixed(3));
      next.y = Number(next.y.toFixed(3));
      next.w = Number(next.w.toFixed(3));
      next.h = Number(next.h.toFixed(3));

      this.onChange?.(this.dragTarget, next, false);
      this.syncFromState();
    });

    const endDrag = () => {
      if (this.dragTarget) {
        const st = this.getStreamerState();
        this.onChange?.(this.dragTarget, { ...st[this.dragTarget] }, true);
      }
      this.dragTarget = null;
      this.dragAction = null;
      this.origRect = null;
    };

    container.addEventListener('pointerup', endDrag);
    container.addEventListener('pointercancel', endDrag);
  }
}

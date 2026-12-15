/** Live Web Audio API Mastering Preview (3-Band EQ, De-Esser, Compressor, Limiter & Real-Time Peak VU Meter). */

const AUDIO_PRESET_OFFSETS = {
  custom: { bass: 0, mid: 0, presence: 0, comp: 'soft', deesser: 0.25 },
  podcast_warm: { bass: 2.5, mid: -2.0, presence: 2.5, comp: 'broadcast', deesser: 0.35 },
  youtube_clear: { bass: 0.5, mid: -1.5, presence: 3.0, comp: 'punchy', deesser: 0.3 },
  gaming_stream: { bass: 0.0, mid: -1.0, presence: 2.0, comp: 'broadcast', deesser: 0.4 },
  cinema_trailer: { bass: 3.5, mid: -1.5, presence: 2.5, comp: 'punchy', deesser: 0.2 },
};

export class StudioAudioEngine {
  constructor(videoEl) {
    this.videoEl = videoEl;
    this.ctx = null;
    this.source = null;
    this.bassFilter = null;
    this.midFilter = null;
    this.presenceFilter = null;
    this.deessFilter = null;
    this.compressor = null;
    this.limiter = null;
    this.masterGain = null;
    this.analyser = null;
    this.connected = false;
    this.failed = false;
    this._tdBuf = null;
  }

  ensureConnected() {
    if (this.connected || this.failed || !this.videoEl) return this.connected;
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) {
      this.failed = true;
      return false;
    }
    try {
      this.ctx = new AudioCtx();
      this.source = this.ctx.createMediaElementSource(this.videoEl);

      this.bassFilter = this.ctx.createBiquadFilter();
      this.bassFilter.type = 'lowshelf';
      this.bassFilter.frequency.value = 110;

      this.midFilter = this.ctx.createBiquadFilter();
      this.midFilter.type = 'peaking';
      this.midFilter.frequency.value = 350;
      this.midFilter.Q.value = 1.2;

      this.presenceFilter = this.ctx.createBiquadFilter();
      this.presenceFilter.type = 'highshelf';
      this.presenceFilter.frequency.value = 3500;

      this.deessFilter = this.ctx.createBiquadFilter();
      this.deessFilter.type = 'peaking';
      this.deessFilter.frequency.value = 6800;
      this.deessFilter.Q.value = 2.0;

      this.compressor = this.ctx.createDynamicsCompressor();
      this.limiter = this.ctx.createDynamicsCompressor();
      this.limiter.knee.value = 0;
      this.limiter.ratio.value = 20;
      this.limiter.attack.value = 0.002;

      this.masterGain = this.ctx.createGain();
      this.analyser = this.ctx.createAnalyser();
      this.analyser.fftSize = 1024;
      this._tdBuf = new Float32Array(this.analyser.fftSize);

      this.source
        .connect(this.bassFilter)
        .connect(this.midFilter)
        .connect(this.presenceFilter)
        .connect(this.deessFilter)
        .connect(this.compressor)
        .connect(this.limiter)
        .connect(this.masterGain)
        .connect(this.analyser)
        .connect(this.ctx.destination);

      this.connected = true;
    } catch {
      this.failed = true;
      this.connected = false;
    }
    return this.connected;
  }

  resume() {
    if (this.ctx && this.ctx.state === 'suspended') {
      this.ctx.resume().catch(() => {});
    }
  }

  applySettings(audio, bypass = false) {
    if (!this.connected || !this.ctx) return;
    const now = this.ctx.currentTime;
    const a = audio || {};

    if (bypass) {
      this.bassFilter.gain.setTargetAtTime(0, now, 0.02);
      this.midFilter.gain.setTargetAtTime(0, now, 0.02);
      this.presenceFilter.gain.setTargetAtTime(0, now, 0.02);
      this.deessFilter.gain.setTargetAtTime(0, now, 0.02);
      this.compressor.threshold.setTargetAtTime(0, now, 0.02);
      this.compressor.ratio.setTargetAtTime(1, now, 0.02);
      this.limiter.threshold.setTargetAtTime(0, now, 0.02);
      this.masterGain.gain.setTargetAtTime(Math.max(0, Math.min(2, Number(a.voice_volume ?? 1))), now, 0.02);
      return;
    }

    const base = AUDIO_PRESET_OFFSETS[a.audio_preset || 'youtube_clear'] || AUDIO_PRESET_OFFSETS.custom;
    const bass = Math.max(-10, Math.min(10, (Number(a.eq_bass_db) || 0) + (a.audio_preset === 'custom' ? 0 : base.bass * 0.5)));
    const mid = Math.max(-10, Math.min(10, (Number(a.eq_mid_db) || 0) + (a.audio_preset === 'custom' ? 0 : base.mid * 0.5)));
    const pres = Math.max(-10, Math.min(10, (Number(a.eq_presence_db) || 0) + (a.audio_preset === 'custom' ? 0 : base.presence * 0.5)));
    const deess = Math.max(0, Math.min(1, Number(a.deesser_amount ?? 0.25)));

    this.bassFilter.gain.setTargetAtTime(bass, now, 0.02);
    this.midFilter.gain.setTargetAtTime(mid, now, 0.02);
    this.presenceFilter.gain.setTargetAtTime(pres, now, 0.02);
    this.deessFilter.gain.setTargetAtTime(-deess * 7.5, now, 0.02);

    const compMode = a.compressor_mode || 'soft';
    if (compMode === 'off') {
      this.compressor.threshold.setTargetAtTime(0, now, 0.02);
      this.compressor.ratio.setTargetAtTime(1, now, 0.02);
    } else if (compMode === 'broadcast') {
      this.compressor.threshold.setTargetAtTime(-24, now, 0.02);
      this.compressor.ratio.setTargetAtTime(5.0, now, 0.02);
    } else if (compMode === 'punchy') {
      this.compressor.threshold.setTargetAtTime(-20, now, 0.02);
      this.compressor.ratio.setTargetAtTime(3.6, now, 0.02);
    } else {
      this.compressor.threshold.setTargetAtTime(-17, now, 0.02);
      this.compressor.ratio.setTargetAtTime(2.4, now, 0.02);
    }

    const limOn = a.limiter_enabled !== false;
    const limCeil = Number(a.limiter_ceiling_db ?? -1.0);
    const limRel = Math.max(0.01, Math.min(0.3, Number(a.limiter_release_ms ?? 60) / 1000));
    this.limiter.threshold.setTargetAtTime(limOn ? limCeil : 0, now, 0.02);
    this.limiter.release.setTargetAtTime(limRel, now, 0.02);

    const vol = Math.max(0, Math.min(2, Number(a.voice_volume ?? 1)));
    this.masterGain.gain.setTargetAtTime(vol, now, 0.02);
  }

  getPeakDb() {
    if (!this.connected || !this.analyser || !this._tdBuf) return -60;
    this.analyser.getFloatTimeDomainData(this._tdBuf);
    let peak = 0;
    for (let i = 0; i < this._tdBuf.length; i++) {
      const a = Math.abs(this._tdBuf[i]);
      if (a > peak) peak = a;
    }
    if (peak <= 0.001) return -60;
    const db = 20 * Math.log10(peak);
    return Math.max(-60, Math.min(0, db));
  }
}

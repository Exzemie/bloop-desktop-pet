'use strict';
// The little of Web Audio that renderer.js uses for its chirps (oscillator -> gain -> speakers), turned into a WAV file.
const RATE = 22050;

class Param {
  constructor(v) { this.steps = [[0, v, 'set']]; }
  get value() { return this.steps[0][1]; }
  set value(v) { this.steps = [[0, v, 'set']]; }
  setValueAtTime(v, t) { this.steps.push([t, v, 'set']); }
  linearRampToValueAtTime(v, t) { this.steps.push([t, v, 'linear']); }
  exponentialRampToValueAtTime(v, t) { this.steps.push([t, v, 'exp']); }
  at(t) {
    let i = 0;
    while (i + 1 < this.steps.length && this.steps[i + 1][0] <= t) i++;
    const [t0, v0] = this.steps[i], next = this.steps[i + 1];
    if (!next || next[2] === 'set') return v0;
    const k = (t - t0) / (next[0] - t0);
    return next[2] === 'exp' ? v0 * (next[1] / v0) ** k : v0 + (next[1] - v0) * k;
  }
}
const WAVES = {
  sine: (p) => Math.sin(2 * Math.PI * p), square: (p) => (p % 1 < 0.5 ? 1 : -1),
  sawtooth: (p) => 2 * ((p + 0.5) % 1) - 1, triangle: (p) => 1 - 4 * Math.abs(((p + 0.75) % 1) - 0.5),
};

function wav(voices) {
  const n = Math.ceil(Math.max(...voices.map((v) => v.to)) * RATE);
  const out = Buffer.alloc(44 + n * 2), mix = new Float64Array(n);
  for (const v of voices) {
    let phase = 0;
    for (let i = Math.round(v.from * RATE); i < Math.min(n, v.to * RATE); i++) { phase += v.freq.at(i / RATE) / RATE; mix[i] += WAVES[v.type](phase) * v.gain.at(i / RATE); }
  }
  out.write('RIFF', 0); out.writeUInt32LE(36 + n * 2, 4); out.write('WAVEfmt ', 8); out.writeUInt32LE(16, 16); out.writeUInt16LE(1, 20); out.writeUInt16LE(1, 22);
  out.writeUInt32LE(RATE, 24); out.writeUInt32LE(RATE * 2, 28); out.writeUInt16LE(2, 32); out.writeUInt16LE(16, 34); out.write('data', 36); out.writeUInt32LE(n * 2, 40);
  mix.forEach((v, i) => out.writeInt16LE(Math.round(Math.max(-1, Math.min(1, v)) * 32767), 44 + i * 2));
  return out;
}

// play(wavBuffer) is called once per chirp.
module.exports = (play) => class AudioContext {
  constructor() { this.destination = {}; this.voices = []; }
  get currentTime() { return 0; }
  createGain() { return { gain: new Param(1), connect: (to) => to }; }
  createOscillator() {
    const v = { type: 'sine', freq: new Param(440), from: 0, to: 0, gain: new Param(1) };
    const ctx = this;
    return {
      set type(t) { v.type = t; }, frequency: v.freq,
      connect(g) { v.gain = g.gain; return g; },
      start(t) { v.from = t; },
      stop(t) {
        v.to = t;
        if (!ctx.voices.length) setTimeout(() => { const all = ctx.voices; ctx.voices = []; play(wav(all)); }, 0); // all tones of this chirp are in by then
        ctx.voices.push(v);
      },
    };
  }
};
module.exports.wav = wav;
module.exports.Param = Param;

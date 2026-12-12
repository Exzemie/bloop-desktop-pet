// Speech-to-text for hold-to-talk, on this computer: Moonshine base (English) through Transformers.js, run as WebAssembly
// in a worker so Bloop keeps moving. Moonshine only processes the audio actually spoken (Whisper always works on a
// 30-second window), so a short command takes about 0.25 s instead of 1.5 s. The model is downloaded from Hugging Face
// once, then cached; audio never leaves this computer.
import { pipeline, env } from './node_modules/@huggingface/transformers/dist/transformers.min.js';

env.allowLocalModels = false;
env.backends.onnx.wasm.wasmPaths = new URL('./node_modules/@huggingface/transformers/dist/', import.meta.url).href; // not the CDN

let asr = null;
const load = () => (asr ||= pipeline('automatic-speech-recognition', 'onnx-community/moonshine-base-ONNX', {
  device: 'wasm', dtype: 'q8', // the CPU is fast enough here, and the graphics chip timed out with this model
  progress_callback: (p) => { if (p.status === 'progress' && p.total > 1e6) postMessage({ type: 'progress', file: p.file, pct: Math.round(p.progress) }); },
}));

onmessage = async ({ data }) => {
  try {
    if (data.type === 'load') {
      await (await load())(new Float32Array(16000)); // warm-up on a second of silence: the first run is the slow one
      postMessage({ type: 'ready' });
    } else if (data.type === 'transcribe') {
      const out = await (await load())(data.audio);
      postMessage({ type: 'text', text: String((out && out.text) || '').trim() });
    }
  } catch (e) {
    asr = null; // try again next time (e.g. the download failed)
    postMessage({ type: 'error', text: String((e && e.message) || e).slice(0, 200) });
  }
};

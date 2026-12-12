// Speech-to-text for hold-to-talk, on this computer: Whisper base (English) through Transformers.js, run as WebAssembly
// in a worker so Bloop keeps moving. The model is downloaded from Hugging Face once, then cached; audio never leaves.
import { pipeline, env } from './node_modules/@huggingface/transformers/dist/transformers.min.js';

env.allowLocalModels = false;
env.backends.onnx.wasm.wasmPaths = new URL('./node_modules/@huggingface/transformers/dist/', import.meta.url).href; // not the CDN

const progress_callback = (p) => { if (p.status === 'progress' && p.total > 1e6) postMessage({ type: 'progress', file: p.file, pct: Math.round(p.progress) }); };
const open = (gpu) => pipeline('automatic-speech-recognition', 'Xenova/whisper-base.en', gpu
  ? { device: 'webgpu', dtype: { encoder_model: 'fp32', decoder_model_merged: 'q4' }, progress_callback } // graphics chip: several times faster
  : { device: 'wasm', dtype: 'q8', progress_callback }); // CPU, one core (a local page cannot use more)
let asr = null;
const load = () => (asr ||= (self.navigator.gpu ? open(true).catch(() => open(false)) : open(false)));

onmessage = async ({ data }) => {
  try {
    if (data.type === 'load') {
      await (await load())(new Float32Array(16000)); // warm-up on a second of silence: the first run is the slow one
      postMessage({ type: 'ready' });
    }
    else if (data.type === 'transcribe') {
      const out = await (await load())(data.audio);
      postMessage({ type: 'text', text: String((out && out.text) || '').trim() });
    }
  } catch (e) {
    asr = null; // try again next time (e.g. the download failed)
    postMessage({ type: 'error', text: String((e && e.message) || e).slice(0, 200) });
  }
};

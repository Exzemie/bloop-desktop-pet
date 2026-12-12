// Speech-to-text for hold-to-talk, on this computer, through Transformers.js in a worker so Bloop keeps moving.
// The user picks the model in Settings (renderer.js VOICE_MODELS, same keys). Moonshine only processes the audio actually
// spoken, so it is the fastest; Whisper always works on a 30-second window but is a little more accurate. Each model is
// downloaded from Hugging Face once, then cached; audio never leaves this computer.
import { pipeline, env } from './node_modules/@huggingface/transformers/dist/transformers.min.js';

env.allowLocalModels = false;
env.backends.onnx.wasm.wasmPaths = new URL('./node_modules/@huggingface/transformers/dist/', import.meta.url).href; // not the CDN

const progress_callback = (p) => { if (p.status === 'progress' && p.total > 1e6) postMessage({ type: 'progress', file: p.file, pct: Math.round(p.progress) }); };
const cpu = (id) => () => pipeline('automatic-speech-recognition', id, { device: 'wasm', dtype: 'q8', progress_callback });
// Whisper on the graphics chip is several times faster than on one CPU core; Moonshine on it timed out, so it stays on the CPU.
const gpu = (id) => () => (self.navigator.gpu
  ? pipeline('automatic-speech-recognition', id, { device: 'webgpu', dtype: { encoder_model: 'fp32', decoder_model_merged: 'q4' }, progress_callback }).catch(cpu(id))
  : cpu(id)());
const MODELS = {
  'moonshine-base': cpu('onnx-community/moonshine-base-ONNX'),
  'moonshine-tiny': cpu('onnx-community/moonshine-tiny-ONNX'),
  'whisper-base': gpu('Xenova/whisper-base.en'),
  'whisper-tiny': gpu('Xenova/whisper-tiny.en'),
};
const DEFAULT = 'moonshine-base';

let current = '';
let asr = null; // Promise of the loaded pipeline for `current`
async function load(key) {
  if (!MODELS[key]) key = DEFAULT;
  if (key !== current || !asr) {
    const old = asr;
    current = key;
    asr = MODELS[key]();
    if (old) old.then((p) => p.dispose()).catch(() => {}); // free the previous model's memory
  }
  return asr;
}

onmessage = async ({ data }) => {
  try {
    if (data.type === 'load') {
      await (await load(data.model))(new Float32Array(16000)); // warm-up on a second of silence: the first run is the slow one
      postMessage({ type: 'ready', model: current });
    } else if (data.type === 'transcribe') {
      const out = await (await load(data.model))(data.audio);
      postMessage({ type: 'text', text: String((out && out.text) || '').trim() });
    }
  } catch (e) {
    asr = null; // try again next time (e.g. the download failed)
    postMessage({ type: 'error', text: String((e && e.message) || e).slice(0, 200) });
  }
};

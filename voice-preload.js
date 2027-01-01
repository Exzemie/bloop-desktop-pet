'use strict';
// Runs the speech-to-text worker in a hidden window for the chat without a browser (headless.js): messages in, messages out.
const { ipcRenderer } = require('electron');
const worker = new Worker('stt-worker.js', { type: 'module' });
worker.onmessage = ({ data }) => ipcRenderer.send('voice', data);
worker.onerror = (e) => ipcRenderer.send('voice', { type: 'error', text: String(e.message || 'could not start') });
ipcRenderer.on('voice', (_e, m) => worker.postMessage(m));

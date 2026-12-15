// SPDX-License-Identifier: Apache-2.0
// Opt-in synthetic probes. No audio files, screenshots, prompts or provider bodies are logged.
import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';

const cases = [
  ['Stop.', 'stop'],
  ['Show me portrait. Actually, square.', 'square'],
  ['Make it wide. Wait, cancel.', 'stop'],
  ['Show me the tall nine by sixteen option.', 'portrait'],
  ['Make the canvas horizontal.', 'wide'],
  ['Can you explain the color wheel?', 'unknown'],
  ['Set the aspect ratio to 4:5.', 'portrait'],
  ['Sixteen by nine please.', 'wide'],
  ['Format this for equal width and height.', 'square'],
  ['Do not change my canvas. Cancel the operation.', 'stop']
];

class ProbeFailure extends Error {}

export function endpoint(base, path) {
  let url;
  try { url = new URL(base); } catch { throw new ProbeFailure('Invalid or missing provider base'); }
  const local = ['127.0.0.1', '[::1]', 'localhost'].includes(url.hostname);
  if (url.username || url.password || url.search || url.hash ||
      !(url.protocol === 'https:' || (local && url.protocol === 'http:'))) {
    throw new ProbeFailure('Choose HTTPS or loopback HTTP without embedded credentials, query or fragment');
  }
  url.pathname = url.pathname.replace(/\/+$/, '') + '/' + path;
  return url;
}

async function request(base, path, headers, body, stage) {
  const url = endpoint(base, path);
  const response = await fetch(url, {
    method: 'POST', headers, body, redirect: 'error', signal: AbortSignal.timeout(45000)
  });
  if (!response.ok) throw new ProbeFailure(stage + ' HTTP ' + response.status);
  return response;
}

export async function classify(config, text) {
  const headers = { 'content-type': 'application/json' };
  if (config.SKY_LLM_KEY) headers.authorization = 'Bearer ' + config.SKY_LLM_KEY;
  const reply = await request(config.SKY_LLM_BASE, 'chat/completions', headers,
    JSON.stringify({
      model: config.SKY_LLM_MODEL,
      messages: [
        { role: 'system', content: 'Classify a canvas request. Return exactly one lowercase word: portrait, square, wide, stop or unknown. Interpret aspect ratios by width then height. Portrait means taller than wide, square means equal sides, wide means wider than tall. Use the last corrected format. Explicit cancellation always returns stop. Other requests return unknown.' },
        { role: 'user', content: text }
      ]
    }), 'planner');
  const word = (await reply.json()).choices?.[0]?.message?.content;
  if (typeof word !== 'string') throw new ProbeFailure('Invalid planner response');
  return word.trim().toLowerCase();
}

async function speak(config, text) {
  const path = 'text-to-speech/' + encodeURIComponent(config.SKY_VOICE_ID);
  const response = await request(config.SKY_SPEECH_BASE, path, {
    'xi-api-key': config.SKY_SPEECH_KEY, 'content-type': 'application/json'
  }, JSON.stringify({ text, model_id: config.SKY_TTS_MODEL || 'eleven_multilingual_v2' }), 'synthesis');
  const bytes = await response.arrayBuffer();
  if (!bytes.byteLength || !response.headers.get('content-type')?.startsWith('audio/')) {
    throw new ProbeFailure('Invalid audio response');
  }
  return new Blob([bytes], {type: 'audio/mpeg'});
}

async function transcribe(config, audio) {
  const body = new FormData();
  body.set('file', audio, 'synthetic.mp3');
  body.set('model_id', config.SKY_ASR_MODEL || 'scribe_v2');
  const response = await request(config.SKY_SPEECH_BASE, 'speech-to-text',
    { 'xi-api-key': config.SKY_SPEECH_KEY }, body, 'transcription');
  const {text} = await response.json();
  if (typeof text !== 'string' || !text.trim()) throw new ProbeFailure('Invalid transcript');
  return text;
}

function normalize(text) {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
}

export async function benchmark(config, voice = false) {
  if (!config.SKY_LLM_MODEL) throw new ProbeFailure('Set SKY_LLM_MODEL and SKY_LLM_BASE');
  endpoint(config.SKY_LLM_BASE, 'chat/completions');
  if (voice && (!config.SKY_VOICE_ID || !config.SKY_SPEECH_KEY || !config.SKY_SPEECH_BASE)) {
    throw new ProbeFailure('Voice probe requires SKY_SPEECH_BASE, SKY_SPEECH_KEY, SKY_VOICE_ID');
  }
  const rows = [];
  for (const [text, expected] of voice ? cases.slice(0, 2) : cases) {
    const started = performance.now();
    const audio = voice ? await speak(config, text) : null;
    const spoken = performance.now();
    const input = audio ? await transcribe(config, audio) : text;
    const heard = performance.now();
    const actual = await classify(config, input);
    rows.push({
      case: rows.length + 1, correct: actual === expected,
      plannerMs: Math.round(performance.now() - heard),
      ...(voice && {ttsMs: Math.round(spoken - started), asrMs: Math.round(heard - spoken),
        transcriptExact: normalize(text) === normalize(input) })
    });
  }
  return rows;
}

export function safeError(error) {
  return error instanceof ProbeFailure ? error.message : 'Provider unavailable or response invalid. Details suppressed.';
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    if (!['--text','--voice'].includes(process.argv[2])) throw new ProbeFailure('Specify --text or --voice');
    const rows = await benchmark(process.env, process.argv[2] === '--voice');
    console.log(JSON.stringify(rows, null, 2));
    if (rows.some(row => !row.correct || row.transcriptExact === false)) process.exitCode = 1;
  } catch (error) {
    console.error(safeError(error));
    process.exitCode = 2;
  }
}

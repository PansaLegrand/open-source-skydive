import { test } from 'node:test';
import assert from 'node:assert/strict';
import { benchmark, endpoint, safeError } from './provider.mjs';

test('explicit base, local HTTP only, no credentials in URLs', () => {
  assert.equal(endpoint('http://127.0.0.1:9101/v1/', 'chat/completions').pathname, '/v1/chat/completions');
  for (const base of [undefined, '', 'http://remote.invalid', 'https://u:p@example.invalid', 'https://example.invalid/?k=abcd', 'file:///tmp']) {
    assert.throws(() => endpoint(base,'path'));
  }
});

test('no provider call by default', async () => {
  await assert.rejects(benchmark({}), /SKY_LLM_MODEL/);
});

test('voice fixture keeps credentials separate and reports only metrics', async t => {
  const calls = [];
  const config = { SKY_LLM_MODEL: 'demo', SKY_LLM_KEY: 'fixture-A', SKY_VOICE_ID: 'voice',
    SKY_LLM_BASE: 'https://a.invalid/v1', SKY_SPEECH_BASE: 'https://b.invalid/v1', SKY_SPEECH_KEY: 'fixture-B' };
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    calls.push({ url, init });
    if (url.pathname.includes('text-to-speech')) return new Response('synthetic',{headers:{'content-type':'audio/mpeg'}});
    if (url.pathname.includes('speech-to-text')) return Response.json({ text: 'stop' });
    return Response.json({ choices: [{ message: { content: 'stop' } }] });
  });
  const rows = await benchmark(config,true);
  assert.deepEqual(rows.map(r => r.correct), [true,false]);
  assert.equal(calls.length,6);
  for (const {url,init} of calls) {
    assert.equal(init.redirect, 'error');
    assert.equal(init.headers.authorization, url.hostname === 'a.invalid' ? 'Bearer fixture-A' : undefined);
    assert.equal(init.headers['xi-api-key'], url.hostname === 'b.invalid' ? 'fixture-B' : undefined);
  }
  assert.doesNotMatch(JSON.stringify(rows), /invalid|fixture-|stop/);
  assert.doesNotMatch(safeError(new Error('fixture-A')), /fixture-/);
});

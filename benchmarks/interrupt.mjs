// SPDX-License-Identifier: Apache-2.0
// The model is scripted. Pi's agent loop, queue, tool execution and hooks are real.
import assert from 'node:assert/strict';
import { Agent } from '@earendil-works/pi-agent-core';
import { createFauxCore, fauxAssistantMessage, fauxToolCall } from '@earendil-works/pi-ai';
import { obj, str } from '@earendil-works/pi-schema';

async function trial(mode) {
  const provider = createFauxCore({});
  const calls = [], blocked = [];
  const epoch = 1;
  let current = epoch;
  provider.setResponses([
    fauxAssistantMessage(['first', 'second'].map(label => fauxToolCall('preview', { label })),
      { stopReason: 'toolUse' }),
    fauxAssistantMessage('finished')
  ]);
  const preview = {
    name: 'preview', label: 'Preview', description: 'Record a simulated UI action',
    parameters: obj({ label: str() }),
    async execute(_id, { label }) {
      calls.push(label);
      if (label === 'first' && mode !== 'uninterrupted') {
        ++current;
        if (mode === 'abort') agent.abort();
        else agent.steer({ role: 'user', content: 'Stop', timestamp: Date.now() });
      }
      return { content: [{ type: 'text', text: 'ok' }], details: {} };
    }
  };
  const agent = new Agent({
    initialState: { model: provider.getModel(), tools: [preview], systemPrompt: 'Simulate a UI.' },
    streamFn: provider.streamSimple,
    toolExecution: 'sequential',
    beforeToolCall: mode === 'guard' ? ({ args }) => {
      if (current !== epoch) {
        blocked.push(args.label);
        return { block: true, reason: 'Superseded instruction' };
      }
    } : undefined
  });
  await agent.prompt('Preview two steps');
  assert.deepEqual(calls, ['guard', 'abort'].includes(mode) ? ['first'] : ['first', 'second']);
  assert.deepEqual(blocked, mode === 'guard' ? ['second'] : []);
  return calls.length - 1;
}

const repeats = 25;
for (const mode of ['uninterrupted', 'steer', 'abort', 'guard']) {
  let second = 0;
  for (let n = 0; n < repeats; ++n) second += await trial(mode);
  console.log(mode.padEnd(14), 'second action executed', second + '/' + repeats);
}

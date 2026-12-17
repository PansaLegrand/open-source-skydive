import assert from "node:assert/strict";

const request = "open a new doc in pages";

// Production dispatch resolves a native card. A separate final text event
// and a partial preview are both optional.
function finalCard(state, text) {
  state.speech_partial = null;
  state.voice_activity = "review";
  state.speech_card = { turn: state.turn_id, text, route: { kind: "ask" } };
}

export async function micActivity(t, fixture) {
  const f = await fixture(t, true, null, true);
  const { page, state, notify } = f;
  await page.setViewportSize({ width: 460, height: 620 });
  await page.clock.install();
  const cue = page.locator("#voice-activity");
  const field = page.locator("#request");
  const mode = page.locator("#mode");
  const update = (phase, text) => notify("handsfree:update", { turn: state.turn_id, phase, text });
  const activity = async (activity) => {
    state.voice_activity = activity;
    await notify("handsfree:activity", { turn: state.turn_id, activity });
  };

  f.audio.starting = true;
  await page.locator("#mic").click();
  await mode.filter({ hasText: "Starting microphone" }).waitFor();
  assert.equal(await cue.isVisible(), false);
  Object.assign(state, { starting_voice: false, listening: true, voice_activity: "quiet" });
  await update("listening", "Listening on this device");
  assert.equal(f.audio.collapsed, undefined);
  assert.match(await cue.innerText(), /^Speak now/);
  await page.clock.fastForward(2200);
  assert.match(await cue.innerText(), /No sound yet/);
  await activity("low");
  assert.match(await cue.innerText(), /quiet input/);
  await activity("sound");
  await notify("handsfree:activity", { turn: state.turn_id, activity: "<img src=x>" });
  assert.match(await cue.innerText(), /^Sound detected/);
  assert.equal(await cue.locator("*").count(), 0);

  const turn = ++state.turn_id;
  state.voice_activity = "speech";
  await update("onset");
  await notify("handsfree:activity", { turn: turn - 1, activity: "quiet" });
  assert.match(await cue.innerText(), /Speech detected/);
  state.speech_partial = "open a new <doc>";
  await update("partial", state.speech_partial);
  assert.equal(await page.locator("#interim-text").innerText(), state.speech_partial);
  assert.equal(await field.inputValue(), "");
  state.speech_partial = null;
  state.voice_activity = "transcribing";
  await update("transcribing");
  assert.match(await cue.innerText(), /Transcribing/);
  finalCard(state, request);
  await update("resolved");
  const task = f.button("Plan task with app list");
  await task.waitFor();
  await notify("handsfree:activity", { turn, activity: "unclear" });
  await page.clock.fastForward(2500);
  assert.equal(await cue.isVisible(), false);
  assert.match(await mode.innerText(), /Mic on.*Review/);
  assert.equal(await field.inputValue(), request);
  assert.equal(await page.locator("#body").innerText(), "“" + request + "”");
  const disclosure = await page.locator("#details").innerText();
  assert.match(disclosure, /installed app names and default browser.*actions can run automatically/);
  assert.match(disclosure, /Share text only sends just your words.*cannot run actions/);
  assert.doesNotMatch(disclosure, /Only this text is sent/);
  assert.match(await page.locator("#result").innerText(), /Nothing sent yet/);
  assert.equal(await page.locator("#actions .primary").count(), 1);
  assert.equal(await page.locator("#actions .primary").innerText(), "Plan task with app list");
  assert.equal(await f.button("Share text only").isVisible(), true);
  assert.equal(await task.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight), true);
  assert.equal(f.plans.length, 0);
  await task.click();
  await f.eventually(() => f.plans.length === 1);
  assert.deepEqual(f.plans[0].args, {
    task: request,
    image: null,
    previewId: null,
    speechTurn: turn,
    expectedTurn: turn,
    speechPlan: true,
  });
  await f.deliver(0, {
    plan: { kind: "create_document", app: "Pages" },
    review: { kind: "create", target: "Pages", detail: "One blank document." },
  });
  await f.button("Create document").waitFor();
  await page.keyboard.press("Escape");
  await f.stopped();
  await notify("handsfree:activity", { turn, activity: "sound" });
  assert.equal(await cue.isVisible(), false);
  assert.equal(f.effects.length + f.starts.length, 0);
}

export async function micRestore(t, fixture) {
  const f = await fixture(t, true, null, true);
  const { page, state, notify } = f;
  const field = page.locator("#request");
  const cue = page.locator("#voice-activity");
  await f.button("More options").click();
  await page.locator("#settings").click();
  await f.stopped();
  await page.locator("#voice-plan").check();
  await page.keyboard.press("Escape");
  await page.locator("#mic").click();
  await cue.waitFor();
  await f.button("Collapse Skydive").click();
  await cue.waitFor({ state: "hidden" });

  // The sleeping composer missed every word. Opening it is not a fresh final.
  const old = ++state.turn_id;
  finalCard(state, request);
  await notify("symbol:open", "type");
  await notify("handsfree:update", { turn: old, phase: "resolved" });
  const stale = await f.button("Plan task with app list").elementHandle();
  assert.equal(await field.inputValue(), request);
  assert.equal(f.plans.length, 0);
  const turn = ++state.turn_id;
  state.speech_card = null;
  state.voice_activity = "speech";
  await notify("handsfree:update", { turn, phase: "onset" });
  await stale.evaluate((button) => button.click());
  state.voice_activity = "unclear";
  await notify("handsfree:update", { turn, phase: "listening" });
  assert.match(await cue.innerText(), /speak again/);
  assert.equal(await field.inputValue(), request);
  assert.equal(await page.locator("#review").isVisible(), false);
  await field.press("Enter");
  assert.equal(f.plans.length, 0);

  const fresh = ++state.turn_id;
  finalCard(state, "Explain how to set a margin");
  await notify("handsfree:update", { turn: fresh, phase: "resolved" });
  await f.eventually(() => f.plans.length === 1);
  assert.equal(f.plans[0].args.speechTurn, fresh);
  assert.equal(f.plans[0].args.speechPlan, true);
  await f.deliver(0, { plan: { kind: "answer", text: "Use the Format menu." } });
  assert.equal(f.starts.length + f.effects.length, 0);
}

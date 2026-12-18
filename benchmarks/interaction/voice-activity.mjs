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
  await f.eventually(() => f.plans.length === 1);
  await notify("handsfree:activity", { turn, activity: "unclear" });
  await page.clock.fastForward(2500);
  assert.equal(await cue.isVisible(), false);
  assert.match(await mode.innerText(), /Working/);
  assert.equal(await field.inputValue(), request);
  assert.equal(await page.locator("#review").isVisible(), false);
  assert.equal(await page.locator("#actions button").count(), 0);
  assert.equal(f.state.listening, false);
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
    automatic: "blank",
  });
  await f.eventually(() => f.launches.length === 1);
  assert.deepEqual(f.launches, [{ id: f.plans[0].id }]);
  await update("resolved");
  assert.equal(f.plans.length, 1);
  assert.equal(f.effects.length, 1);
}

export async function micDefault(t, fixture) {
  // The compact native symbol and the open composer enter the same path.
  for (const compact of [true, false]) {
    const f = await fixture(t, true, { app_name: "Private", title: "Secret", token: 7, remaining_ms: 1200 }, true);
    const { page, state, notify } = f;
    const mic = page.locator("#mic");
    const disclosure = await page.locator("#sharing").innerText();
    assert.match(disclosure, /Offline test planner/);
    assert.match(disclosure, /installed app names/);
    if (compact) {
      await f.button("Collapse Skydive").click();
      await f.eventually(() => f.audio.collapsed);
      await notify("symbol:open", { voice_turn: state.turn_id - 1 });
      assert.deepEqual(f.audio.starts, []);
      await notify("symbol:open", { voice_turn: state.turn_id });
    } else await mic.click();
    await f.eventually(() => state.listening);
    const task = compact ? "Open the browser." : "How do I open the browser?";
    const turn = await f.speak(task, true);
    assert.deepEqual(f.plans[0].args, {
      task, speechPlan: true, speechTurn: turn, expectedTurn: turn, image: null, previewId: null,
    });
    assert.equal(state.listening, false);
    assert.equal(await page.locator("#review").isVisible(), false);
    assert.doesNotMatch(await page.locator("main").innerText(), /Cancel|Esc|Plan task|Share text|Secret/);
    await notify("handsfree:update", { turn, phase: "resolved" });
    if (compact) {
      await f.deliver(0, { plan: { kind: "open_app", app: "Safari" }, automatic: "launch" });
      await page.getByText("Browser is open.", { exact: true }).waitFor();
      assert.deepEqual(f.launches, [{ id: f.plans[0].id }]);
    } else {
      await f.deliver(0, { plan: { kind: "answer", text: "Click Safari in the Dock." } });
      assert.equal(await page.locator("#body").innerText(), "Click Safari in the Dock.");
      assert.equal(await page.locator("#heading").innerText(), "Skydive");
      assert.equal(await page.locator("#actions button").count(), 0);
      assert.equal(f.effects.length + f.starts.length, 0);
    }
    assert.equal(f.plans.length, 1);
    await f.eventually(() => state.listening && f.audio.starts.length === 2);
    assert.equal(await page.locator("#stop").isVisible(), true);
  }
}

export async function micRetire(t, fixture) {
  for (const change of ["offline", "identity", "protocol", "hidden", "stop", "edit", "interrupt"]) {
    const f = await fixture(t, true, null, true);
    const { page, state, notify } = f;
    await page.locator("#mic").click();
    await f.eventually(() => state.listening);
    const task = "Open the browser.";
    if (change === "offline") state.planner_connected = false;
    if (change === "identity") state.model = "Other";
    if (change === "protocol") state.protocol = "other";
    if (change === "hidden") {
      await f.button("Collapse Skydive").click();
      await f.eventually(() => f.audio.collapsed);
    }
    const turn = ++state.turn_id;
    finalCard(state, task);
    await notify("handsfree:update", { turn, phase: "resolved" });
    if (["stop", "edit", "interrupt"].includes(change)) {
      await f.eventually(() => f.plans.length === 1);
      if (change === "edit") await page.locator("#request").fill("Actually, leave it.");
      if (change === "stop") await page.locator("#stop").click();
      if (change === "interrupt") await page.locator("#mic").click();
      await f.stopped();
      await f.deliver(0, { plan: { kind: "open_app", app: "Safari" }, automatic: "launch" });
      if (change === "interrupt") {
        await f.eventually(() => state.listening);
        await f.speak("What is Safari?", true);
        await f.deliver(1, { plan: { kind: "answer", text: "A web browser." } });
        assert.equal(await page.locator("#body").innerText(), "A web browser.");
      }
    } else {
      await notify("symbol:open", "type");
      assert.equal(await page.locator("#request").inputValue(), task);
      assert.equal(f.plans.length, 0);
    }
    assert.equal(f.effects.length + f.starts.length, 0);
  }
}

export async function micRestore(t, fixture) {
  const f = await fixture(t, true, null, true);
  const { page, state, notify } = f;
  const field = page.locator("#request");
  const cue = page.locator("#voice-activity");
  await page.locator("#mic").click();
  await cue.waitFor();
  await f.button("Collapse Skydive").click();
  await cue.waitFor({ state: "hidden" });

  // The sleeping composer missed every word. Opening it is not a fresh final.
  const old = ++state.turn_id;
  finalCard(state, request);
  await notify("symbol:open", "type");
  await notify("handsfree:update", { turn: old, phase: "resolved" });
  assert.equal(await page.locator("#actions button").count(), 0);
  assert.equal(await field.inputValue(), request);
  assert.equal(f.plans.length, 0);
  const turn = ++state.turn_id;
  state.speech_card = null;
  state.voice_activity = "speech";
  await notify("handsfree:update", { turn, phase: "onset" });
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

export async function micContinuous(t, fixture) {
  const f = await fixture(t, true, null, true);
  const { page, state } = f;
  // Continuous listening is enabled by default while keeping the mic off at startup.
  assert.equal(state.listening, false);
  assert.equal(f.audio.starts.length, 0);
  await page.locator("#more").click();
  await page.locator("#settings").click();
  assert.equal(await page.locator("#continuous-voice").isChecked(), true);
  await page.locator("#continuous-voice").uncheck();
  assert.equal(await page.evaluate(() => localStorage.getItem("skydive.continuous-voice.v1")), "0");
  await page.locator("#continuous-voice").check();
  assert.equal(await page.evaluate(() => localStorage.getItem("skydive.continuous-voice.v1")), "1");
  await page.locator("#close").click();

  // Start the microphone once; Turn 1 (launch) and Turn 2 (answer) auto-rearm.
  await page.locator("#mic").click();
  await f.eventually(() => state.listening && f.audio.starts.length === 1);

  await f.speak("Open the browser.", true);
  await f.deliver(0, { plan: { kind: "open_app", app: "Safari" }, automatic: "launch" });
  await page.getByText("Browser is open.", { exact: true }).waitFor();
  await f.eventually(() => state.listening && f.audio.starts.length === 2);

  await f.speak("What is Safari?", true);
  await f.deliver(1, { plan: { kind: "answer", text: "A web browser." } });
  assert.equal(await page.locator("#body").innerText(), "A web browser.");
  await f.eventually(() => state.listening && f.audio.starts.length === 3);

  // In-window assist yielding the composer to Chrome still auto-rearms and accepts
  // the next spoken turn without stealing focus or requiring another mic click.
  await f.speak("Open the first video.", true);
  await f.deliver(2, {
    automatic: "window",
    plan: { kind: "window_action", tool: { operation: "wider" } },
    action_label: "Press video link",
    more_steps: false,
  });
  await f.eventually(() => f.starts.length === 1);
  const assistToken = f.starts[0].token;
  await f.notify("symbol:yielded", assistToken);
  await f.complete(f.starts[0]);
  await f.eventually(() => state.listening && f.audio.starts.length === 4);
  const bgTurn = ++state.turn_id;
  await f.notify("handsfree:update", { phase: "onset", turn: bgTurn });
  finalCard(state, "Pause it.");
  await f.notify("handsfree:update", { phase: "resolved", turn: bgTurn });
  await f.eventually(() => f.plans.length === 4);
  await f.deliver(3, { plan: { kind: "answer", text: "Paused." } });
  await f.eventually(() => state.listening && f.audio.starts.length === 5);

  // Spoken site-search follow-up while yielded to Chrome also runs and auto-rearms.
  const searchTurn = ++state.turn_id;
  await f.notify("handsfree:update", { phase: "onset", turn: searchTurn });
  finalCard(state, "Search Red Bull on YouTube.");
  await f.notify("handsfree:update", { phase: "resolved", turn: searchTurn });
  await f.eventually(() => f.plans.length === 5);
  await f.deliver(4, {
    automatic: "search",
    plan: {
      kind: "window_action",
      tool: { operation: "request_search_scope", host: "www.youtube.com", query: "Red Bull" },
    },
  });
  await f.eventually(() => f.launches.length === 2 && state.listening && f.audio.starts.length === 6);

  // Preference persists in localStorage.
  assert.equal(await page.evaluate(() => localStorage.getItem("skydive.continuous-voice.v1")), "1");

  // Reopen the composer before testing error recovery, Mute, Stop and Typing controls.
  await f.notify("symbol:open", "type");

  // A failed spoken search/task keeps the error visible AND auto-rearms continuous voice.
  state.applyError = "Search interrupted. Check the browser before retrying.";
  await f.speak("Search sports on YouTube.", true);
  await f.deliver(5, {
    automatic: "search",
    plan: {
      kind: "window_action",
      tool: { operation: "request_search_scope", host: "www.youtube.com", query: "sports" },
    },
  });
  await f.eventually(() => state.listening && f.audio.starts.length === 7);
  await f.notify("handsfree:update", {
    phase: "listening",
    turn: state.turn_id,
    text: "Listening on this device · en",
  });
  assert.equal(await page.locator("#result").innerText(), "Search interrupted. Check the browser before retrying.");

  // Mute disarms continuous mode cleanly.
  await page.locator("#mic").click();
  await f.eventually(() => !state.listening);
  assert.equal(f.audio.starts.length, 7);

  // Re-arming once resumes continuous mode, and Stop disarms it immediately.
  await page.locator("#mic").click();
  await f.eventually(() => state.listening && f.audio.starts.length === 8);
  await page.locator("#stop").click();
  await f.stopped();
  await f.eventually(() => !state.listening);
  assert.equal(f.audio.starts.length, 8);

  // Typing disarms continuous mode and never restarts the microphone after a typed reply.
  await page.locator("#mic").click();
  await f.eventually(() => state.listening && f.audio.starts.length === 9);
  await page.locator("#request").fill("Check status.");
  await f.eventually(() => !state.listening);
  await page.locator("#request").press("Enter");
  await f.eventually(() => f.plans.length === 7);
  await f.deliver(6, { plan: { kind: "answer", text: "All clear." } });
  assert.equal(await page.locator("#body").innerText(), "All clear.");
  assert.equal(state.listening, false);
  assert.equal(f.audio.starts.length, 9);
}

import assert from "node:assert/strict";

const question = "How do I open a new document in Pages?";
const proposal = { plan: { kind: "open_for_task", app: "Pages" }, launch_review: true };

async function ask(f, task, spoken = false) {
  if (spoken) {
    await f.page.locator("#mic").click();
    await f.eventually(() => f.state.listening);
    await f.speak(task, true);
    await f.eventually(() => f.plans.length === 1);
  } else await f.submit(task);
  await f.deliver(0, proposal);
  const open = f.button("Open Pages");
  await open.waitFor();
  assert.equal(await f.page.locator("#sharing").isVisible(), false);
  assert.equal(await f.page.locator("#body").textContent(), task);
  assert.match(await f.page.locator("#details").textContent(), /only.*shar.*separate/i);
  assert.deepEqual(await f.page.locator("#actions button").allTextContents(), ["Open Pages", "Cancel"]);
  assert.equal(f.launches.length, 0);
  return { open: await open.elementHandle(), cancel: await f.button("Cancel").elementHandle() };
}

export async function launchReview(t, fixture) {
  // A planner can misclassify a question. Neither the legacy automatic
  // flag nor a missing, malformed or conflicting review marker can open it.
  for (const flags of [
    { automatic: "launch" },
    {},
    { launch_review: 1 },
    { launch_review: true, automatic: "launch" },
  ]) {
    const f = await fixture(t);
    await f.submit(question);
    await f.deliver(0, { plan: proposal.plan, ...flags });
    assert.deepEqual(f.launches, []);
    assert.equal(await f.button("Open Pages").count(), 0);
    assert.equal(await f.input.inputValue(), question);
  }

  for (const intervention of ["late", "cancel", "stop", "edit"]) {
    const f = await fixture(t);
    if (intervention === "late") {
      await f.submit(question);
      await f.page.keyboard.press("Escape");
      await f.stopped();
      await f.deliver(0, proposal);
    } else {
      const { open } = await ask(f, question);
      await f.page.keyboard.press("Enter");
      assert.equal(f.plans.length, 1);
      if (intervention === "cancel") await f.button("Cancel").click();
      if (intervention === "stop") await f.page.locator("#stop").click();
      if (intervention === "edit") {
        await f.input.fill("Actually, keep my current window.");
        await f.input.fill(question);
      }
      await f.stopped();
      await open.evaluate((button) => button.click());
    }
    assert.equal(await f.page.locator("#review").isVisible(), false);
    assert.equal(await f.input.inputValue(), question);
    assert.equal(f.launches.length + f.effects.length + f.starts.length, 0);
    assert.equal(f.plans.length, 1);
  }

  for (const spoken of [false, true]) {
    const f = await fixture(t);
    const task = "Open Pages and show me where the format menu is.";
    const { open, cancel } = await ask(f, task, spoken);
    const id = f.plans[0].id;
    f.state.continuation_window = { id: 88, pid: 52, app_name: "Pages", title: "Untitled" };
    await open.evaluate((button) => Promise.all([button.onclick(), button.onclick()]));
    await f.button("Continue with labels").waitFor();
    // The launch and disclosure share an ID but are distinct reviews.
    await open.evaluate((button) => button.click());
    await cancel.evaluate((button) => button.click());
    assert.deepEqual(f.launches, [{ id, reviewedTask: task }]);
    assert.equal(f.plans.length, 1);
    assert.equal(await f.page.locator("#request").inputValue(), task);
    assert.equal(await f.button("Continue with labels").isVisible(), true);
    await f.button("Continue with labels").click();
    await f.eventually(() => f.plans.length === 2);
    assert.equal(f.plans[1].args.continueTurn, id);
    assert.equal(f.plans[1].args.task, task);
    await f.deliver(1, { plan: { kind: "answer", text: "Look in the toolbar." } });
    assert.deepEqual(f.effects, [id]);
  }
}

export async function searchReview(t, fixture) {
  const task = "search sport in youtube";
  const tool = { operation: "request_search_scope", host: "www.youtube.com", query: "sport" };
  for (const change of ["grant", "stop", "edit", "changed"]) {
    const f = await fixture(t, false);
    await f.page.locator("#mic").click();
    await f.eventually(() => f.state.listening);
    await f.speak(task, true);
    await f.deliver(0, { plan: { kind: "window_action", tool } });
    assert.match(await f.page.locator("#heading").innerText(), /Global stop.*www.youtube.com/);
    assert.equal(await f.page.locator("#body").innerText(), "sport");
    assert.equal(await f.button("Search once").count(), 0);
    assert.deepEqual(f.permissions, []);
    await f.button("Review Input Monitoring").click();
    await f.eventually(() => f.permissions.length === 1);
    assert.deepEqual(f.permissions, ["input"]);
    const recheck = await f.button("Recheck access").elementHandle();
    await recheck.evaluate(b => b.onclick());
    assert.equal(await f.button("Search once").count(), 0);
    if (change === "stop") await f.page.locator("#stop").click();
    if (change === "edit") await f.page.locator("#request").fill("Other search");
    if (change === "changed") f.state.model = "Another model";
    f.state.capabilities.global_stop = true;
    await recheck.evaluate(b => b.onclick());
    assert.equal(f.plans.length, 1);
    assert.deepEqual(f.effects, []);
    if (change === "grant") {
      await f.button("Search once").click();
      await f.eventually(() => f.launches.length === 1);
      assert.deepEqual(f.launches, [{ id: f.plans[0].id, reviewedTask: task }]);
    } else assert.equal(await f.button("Search once").count(), 0);
  }

  for (const mode of ["enter", "space", "blur", "stop"]) {
    const f = await fixture(t);
    await f.submit(task);
    await f.deliver(0, { plan: { kind: "window_action", tool } });
    const submit = f.button("Search once");
    await submit.focus();
    assert.match(await f.page.locator("#result").innerText(), /pointer still/);
    const key = mode === "space" ? "Space" : "Enter";
    await f.page.keyboard.down(key);
    if (key === "Enter") await f.page.keyboard.down(key);
    assert.equal(f.launches.length, 0);
    if (mode === "blur") {
      await f.button("Cancel").focus();
      await submit.focus();
    }
    if (mode === "stop") await f.page.keyboard.press("Escape");
    await f.page.keyboard.up(key);
    if (mode === "enter" || mode === "space") {
      await f.eventually(() => f.launches.length === 1);
      assert.deepEqual(f.launches, [{ id: f.plans[0].id, reviewedTask: task }]);
    } else assert.equal(f.effects.length, 0);
  }

  for (const mode of ["cancel", "edit", "accept", "voice"]) {
    const f = await fixture(t);
    if (mode === "voice") {
      await f.page.locator("#mic").click();
      await f.eventually(() => f.state.listening);
      await f.speak(task, true);
      await f.eventually(() => f.plans.length === 1);
    } else await f.submit(task);
    await f.deliver(0, { plan: { kind: "window_action", tool } });
    const submit = await f.button("Search once").elementHandle();
    assert.equal(await f.page.locator("#heading").textContent(), "Search www.youtube.com?");
    assert.equal(await f.page.locator("#body").textContent(), "sport");
    assert.match(await f.page.locator("#details").textContent(), /chooses each step/);
    assert.deepEqual(f.effects, []);
    if (mode === "cancel" || mode === "edit") {
      if (mode === "edit") await f.input.fill("wait, change that");
      else await f.button("Cancel").click();
      await f.stopped();
      await submit.evaluate(b => b.click());
      assert.deepEqual(f.effects, []);
    } else {
      await submit.evaluate(b => Promise.all([b.onclick(), b.onclick()]));
      assert.deepEqual(f.launches, [{id:f.plans[0].id, reviewedTask:task}]);
    }
  }
}

export async function launchActions(t, fixture) {
  const f = await fixture(t);
  const task = "Open Pages and widen its window.";
  const { open } = await ask(f, task);
  const id = f.plans[0].id;
  f.state.continuation_window = { id: 88, pid: 52, app_name: "Pages", title: "Untitled" };
  await open.evaluate(button => button.click());
  await f.button("Run window steps").click();
  await f.eventually(() => f.plans.length === 2);
  assert.equal(f.plans[1].args.continueTurn, id);
  assert.equal(f.plans[1].args.continueActions, true);
  assert.equal(f.plans[1].args.task, task);
  f.state.selected_window = f.state.continuation_window;
  await f.deliver(1, {
    plan: { kind: "window_action", tool: { operation: "wider", app: null } },
    automatic: "window", action_label: "Widen window by 80",
  });
  await f.eventually(() => f.starts.length === 1);
  assert.equal(f.launches.length, 1);
}

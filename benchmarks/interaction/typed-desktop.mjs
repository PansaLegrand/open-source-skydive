// Real composer, scripted native replies. All desktop state stays in this fixture.
// Only a committed IPC effect can change the synthetic selection or document.
import assert from "node:assert/strict";

const finder = { id: 41, pid: 17, app_name: "Finder", title: "Skydive Reports" };
const editor = { id: 73, pid: 9, app_name: "TextEdit", title: "Agenda" };
const bystander = { ...editor, id: 74, title: "Agenda copy" };
const unrelated = { ...bystander, pid: 24, app_name: "Preview", title: "Agenda" };
const title = (w) => w.app_name + " — " + w.title;

async function choose(f, window) {
  const count = f.plans.length;
  await f.button("More options").click();
  await f.page.getByRole("combobox", { name: "Target window" }).selectOption({ label: title(window) });
  await f.page.getByText("Using " + title(window), { exact: true }).waitFor();
  await f.button("More options").click();
  assert.deepEqual(f.state.selected_window, window);
  assert.equal(f.plans.length, count);
}

async function type(f, task, scope) {
  await f.submit(task);
  const step = f.plans.at(-1);
  assert.equal(step.args.task, task);
  assert.deepEqual(step.scope, scope);
  assert.equal(step.args.image, null);
  assert.equal(step.args.speechTurn, undefined);
  return step;
}

export async function typedBlank(t, fixture, warm) {
  const documents = warm
    ? [
        { id: 18, body: "Agenda", saved: false },
        { id: 32, body: "Prior notes", saved: true },
      ]
    : [];
  const baseline = structuredClone(documents);
  const windows = [
    bystander,
    ...documents.map((d) => ({
      id: d.id,
      pid: 25,
      app_name: "Pages",
      title: d.saved ? "Notes" : "Untitled",
    })),
  ];
  const plan = { kind: "create_document", app: "Pages" };
  const task = "open a new doc in pages";
  const f = await fixture(t, {
    windows,
    apply(step) {
      assert.deepEqual(step.answer.plan, plan);
      assert.equal(step.scope, null);
      const id = 101 + documents.length;
      documents.push({ id, body: "", saved: false });
      return {
        app_name: "Pages",
        title: warm ? "Untitled 2" : "Untitled",
        created: true,
        token: id,
        remaining_ms: 30000,
      };
    },
  });
  const first = await type(f, task, null);
  assert.equal(first.args.reviewTurn, undefined);
  await f.deliver(0, {
    plan,
    review: {
      kind: "create",
      target: "Pages",
      detail: warm ? "Create a blank and preserve both documents." : "Open Pages and create a blank.",
    },
  });
  const approve = f.button("Create document");
  await approve.waitFor();
  assert.deepEqual(documents, baseline);
  assert.equal(f.effects.length, 0);
  const old = await approve.elementHandle();
  await approve.click();
  await f.page.getByText("Checking your approved step…", { exact: true }).waitFor();
  await f.eventually(() => f.plans.length === 2);
  await old.evaluate((button) => button.click());
  assert.equal(f.plans.length, 2);
  const approved = f.plans[1];
  assert.equal(approved.args.reviewTurn, first.id);
  assert.equal(approved.args.task, task);
  assert.equal(approved.args.expectedTurn, first.id);
  assert.equal(f.effects.length, 0);
  await f.deliver(1, { plan, automatic: "blank" });
  await f.button("Continue editing in Pages — " + (warm ? "Untitled 2" : "Untitled")).waitFor();
  assert.deepEqual(f.effects, [approved.id]);
  assert.deepEqual(documents.slice(0, -1), baseline);
  assert.deepEqual(documents.at(-1), { id: f.state.previous_window.token, body: "", saved: false });
  assert.equal(await f.input.inputValue(), "");
  assert.equal(f.starts.length + f.audio.starts.length + f.permissions.length, 0);
}

const action = (tool, action_label) => ({
  automatic: "window",
  plan: { kind: "window_action", tool },
  action_label,
});

async function preview(f, text, scope, answer) {
  const step = await type(f, text, scope);
  return deliverPreview(f, step, answer);
}

async function deliverPreview(f, step, answer) {
  await f.deliver(f.plans.length - 1, answer);
  const status = f.page.locator("#result");
  await status.filter({ hasText: answer.action_label }).waitFor();
  await f.eventually(() => f.starts.at(-1)?.args.expectedTurn === step.id);
  const start = f.starts.at(-1);
  assert.deepEqual(start.args, { shortcut: null, expectedTurn: step.id });
  await f.notify("assist:update", { token: start.token, phase: "preview", message: answer.action_label });
  assert.equal(await status.innerText(), answer.action_label);
  return start;
}

const resizeTask = "Make the TextEdit window wider";
const resizeAnswer = action({ operation: "wider" }, "Widen window by 80");

async function requestWindow(f, spoken = false) {
  const count = f.starts.length;
  if (spoken) {
    await f.reviewSpeech();
    await f.page.locator("#mic").click();
    await f.eventually(() => f.state.listening);
    await f.speak(resizeTask);
    await f.button("Plan in Finder").click();
    await f.eventually(() => f.plans.length === 1);
  } else await type(f, resizeTask, finder);
  const pending = f.plans.at(-1);
  pending.windowTarget = { ...editor };
  const detail = "Bring this window forward and widen it by 80 points.";
  await f.deliver(f.plans.length - 1, {
    plan: { kind: "window_action", tool: { operation: "wider", app: "TextEdit" } },
    review: { kind: "window", target: "TextEdit · Agenda", detail },
  });
  const approve = f.button("Use this window");
  await approve.waitFor();
  assert.deepEqual(await f.page.locator("#actions button").allTextContents(), [
    "Use this window",
    "Cancel",
  ]);
  assert.match(await f.page.locator("#heading").innerText(), /TextEdit · Agenda/);
  assert.equal(await f.page.locator("#body").innerText(), detail);
  assert.match(
    await f.page.locator("#details").innerText(),
    /locally.*image.*labels.*future window requests/i,
  );
  assert.equal(await f.page.locator("#sharing").isVisible(), false);
  assert.deepEqual(f.state.selected_window, finder);
  assert.equal(f.starts.length, count);
  return { approve, pending };
}

async function approveWindow(f, { approve, pending }) {
  const count = f.plans.length;
  const old = await approve.elementHandle();
  await approve.click();
  await f.eventually(() => f.plans.length === count + 1);
  await old.evaluate((button) => button.click());
  assert.equal(f.plans.length, count + 1);
  const step = f.plans.at(-1);
  const { previewId, ...args } = step.args;
  assert.ok(Number.isSafeInteger(previewId));
  assert.deepEqual(args, {
    task: resizeTask,
    reviewTurn: pending.id,
    expectedTurn: pending.id,
    image: null,
    continueTurn: null,
    taskTurn: null,
  });
  assert.deepEqual(step.scope, editor);
  assert.match(await f.page.locator("#sharing").innerText(), /window locally/);
  return step;
}

async function guide(f, text, rows, index) {
  const step = await type(f, text, finder);
  const label = rows[index];
  const element_id = "view-" + step.id + "-row-" + index;
  const instruction = label + " is in row " + (index + 1);
  f.state.active_mark_count = 1;
  await f.deliver(f.plans.length - 1, {
    plan: { kind: "guide_element", label, element_id, instruction },
    marks: [{ label, element_id, instruction, window_id: finder.id }],
    overlay_shown: true,
  });
  await f.page.getByText(instruction, { exact: true }).waitFor();
  assert.equal(await f.page.locator("#heading").innerText(), label);
  return { id: step.id, element_id, label };
}

export async function typedCorrection(t, fixture) {
  const frame = { x: 120, y: 88, width: 760, height: 512, text: "Agenda" };
  const before = structuredClone(frame);
  let selection = null;
  let corrected;
  const f = await fixture(t, {
    windows: [unrelated, finder, editor],
    apply({
      scope,
      answer: {
        plan: { tool },
      },
    }) {
      if (tool.operation === "select_row") {
        assert.deepEqual(scope, finder);
        assert.equal(tool.element_id, corrected.element_id);
        selection = corrected.label;
      } else {
        assert.deepEqual(scope, editor);
        if (tool.operation === "wider") frame.width += 80;
        else {
          assert.equal(tool.operation, "undo");
          frame.width = before.width;
        }
      }
    },
  });
  await choose(f, finder);
  const reports = ["Amber", "Beige", "Blue", "Coral", "Olive", "Red"].map((c) => c + " Report.txt");
  let cancelled;
  for (const attempt of [0, 1]) {
    const first = await guide(f, "Find the second report", reports, 1);
    assert.equal(first.label, "Beige Report.txt");
    corrected = await guide(f, "Wait, the blue one", reports.toReversed(), 3);
    assert.equal(corrected.label, "Blue Report.txt");
    assert.equal(f.edits.at(-1), first.id);
    assert.equal(f.starts.length, attempt);
    const start = await preview(
      f,
      "Select it",
      finder,
      action({ operation: "select_row", element_id: corrected.element_id }, "Select Blue Report.txt"),
    );
    assert.equal(f.edits.at(-1), corrected.id);
    assert.equal(f.effects.length, 0);
    if (!attempt) {
      cancelled = start;
      await f.page.locator("#stop").click();
      await f.page.locator("#stop").waitFor({ state: "hidden" });
      assert.equal(f.state.assisting, false);
      assert.equal(selection, null);
    } else {
      // The cancelled completion arrives while a new preview is outstanding.
      await f.complete(cancelled);
      assert.equal(await f.page.locator("#result").innerText(), "Select Blue Report.txt");
      assert.equal(selection, null);
      await f.complete(start);
      assert.equal(selection, "Blue Report.txt");
      assert.deepEqual(f.effects, [start.token]);
    }
  }

  const request = await requestWindow(f);
  const approved = await approveWindow(f, request);
  assert.equal(f.starts.length, 2);
  const wider = await deliverPreview(f, approved, resizeAnswer);
  assert.equal(await f.page.locator("#context").innerText(), "Using " + title(editor));
  assert.match(
    await f.page.locator("#sharing").innerText(),
    /Local window change.*no image or control labels/,
  );
  assert.deepEqual(frame, before);
  await f.complete(wider);
  assert.match(await f.page.locator("#sharing").innerText(), /window title, control text/);
  assert.deepEqual(frame, { ...before, width: before.width + 80 });
  const undo = await preview(f, "Undo", editor, action({ operation: "undo" }, "Undo resize"));
  assert.equal(frame.width, before.width + 80);
  await f.complete(undo);
  assert.deepEqual(frame, before);
  assert.deepEqual(
    f.effects,
    f.starts.slice(1).map((s) => s.token),
  );
  assert.equal(f.starts.length, 4);
  assert.equal(f.plans.length, 9);
  assert.equal(f.audio.starts.length + f.permissions.length, 0);
}

export async function windowReview(t, fixture) {
  for (const interrupt of ["cancel", "edit", "target", "stop", "unbound"]) {
    const windows = [unrelated, finder, editor];
    const f = await fixture(t, {
      windows,
      apply() {
        assert.fail("Unexpected window change");
      },
    });
    await choose(f, finder);
    if (interrupt === "unbound") {
      await type(f, resizeTask, finder);
      await f.deliver(0, action({ operation: "wider", app: "TextEdit" }, "Widen window by 80"));
      await f.page.locator("#result").filter({ hasText: "verify the window change" }).waitFor();
      assert.deepEqual(f.state.selected_window, finder);
      assert.equal(f.starts.length + f.effects.length, 0);
      assert.equal(await f.input.inputValue(), resizeTask);
      continue;
    }
    const review = await requestWindow(f, interrupt === "edit" || interrupt === "stop");
    if (interrupt === "target") {
      windows[2] = { ...editor, pid: editor.pid + 1 };
      await review.approve.click();
      await f.page
        .getByText("The reviewed window changed. No action was taken.", { exact: true })
        .waitFor();
      assert.deepEqual(f.state.selected_window, finder);
    } else if (interrupt === "stop") {
      await approveWindow(f, review);
      await f.page.locator("#stop").click();
      await f.stopped();
      await f.deliver(1, resizeAnswer);
    } else {
      const old = await review.approve.elementHandle();
      if (interrupt === "cancel") await f.button("Cancel").click();
      else await f.page.locator("#request").fill("Keep Finder selected");
      await f.stopped();
      await old.evaluate((button) => button.click());
      assert.deepEqual(f.state.selected_window, finder);
      assert.equal(f.plans.length, 1);
    }
    assert.equal(
      await f.page.locator("#request").inputValue(),
      interrupt === "edit" ? "Keep Finder selected" : resizeTask,
    );
    assert.equal(f.starts.length + f.effects.length, 0);
  }
}

export async function typedScopeLoss(t, fixture) {
  const windows = [bystander, finder];
  const f = await fixture(t, {
    windows,
    apply() {
      assert.fail("Unexpected effect");
    },
  });
  await choose(f, finder);
  windows.push(editor);
  await f.button("More options").click();
  const picker = f.page.getByRole("combobox", { name: "Target window" });
  await picker.getByRole("option", { name: title(editor), exact: true }).waitFor({ state: "attached" });
  // Same ID and title, different process since enumeration. The host must
  // receive the old PID and clear the old scope before checking the new one.
  windows[2] = { ...editor, pid: editor.pid + 1 };
  await picker.selectOption({ label: title(editor) });
  await f.page.getByText("The window changed. Select it again.", { exact: true }).waitFor();
  assert.equal(f.state.selected_window, null);
  assert.equal(await picker.inputValue(), "");
  assert.equal(f.plans.length, 0);
  await f.button("More options").click();

  windows[2] = { ...windows[2], title: "Reopened agenda" };
  await choose(f, windows[2]);
  const task = "Make the TextEdit window wider";
  await type(f, task, windows[2]);
  f.retire();
  f.state.selected_window = null;
  await f.notify("session:stopped", { reason: "window_invalidated" });
  await f.deliver(0, action({ operation: "wider" }, "Widen window by 80"));
  assert.match(await f.page.locator("#result").innerText(), /Target window closed/);
  assert.equal(await f.input.inputValue(), task);
  assert.equal(f.starts.length + f.effects.length, 0);
}

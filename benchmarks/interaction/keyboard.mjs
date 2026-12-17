// Exercise default focus, tab order and native browser key handling. The
// fixture supplies the IPC boundary, never pointer clicks or forced focus.
import assert from "node:assert/strict";

const task = "open a new doc in pages";
const card = {
  plan: { kind: "create_document", app: "Pages" },
  review: { kind: "create", target: "Pages", detail: "One blank, unsaved document." },
};
const focus = (page) => page.evaluate(() => document.activeElement?.id || document.activeElement?.tagName);
const settle = (page) =>
  page.evaluate(
    () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
  );

async function tabTo(page, selector) {
  for (let i = 0; i < 24; i++) {
    if (await page.locator(selector).evaluate((el) => el === document.activeElement)) return;
    await page.keyboard.press("Tab");
  }
  assert.fail("Cannot tab to " + selector + " from the composer");
}

async function compact(t, fixture, configure) {
  const f = await fixture(t, true, null, true, {
    windows: [],
    configure,
    apply() {
      assert.fail("Unexpected effect");
    },
  });
  await f.page.setViewportSize({ width: 360, height: 320 });
  assert.equal(await focus(f.page), "request");
  return f;
}

export async function keyboardReview(t, fixture) {
  const f = await compact(t, fixture);
  const { page, input } = f;
  await page.keyboard.type(task);
  await page.keyboard.press("Enter");
  await f.eventually(() => f.plans.length === 1);
  await f.deliver(0, card);
  const create = f.button("Create document");
  await create.waitFor();
  assert.equal(await focus(page), "request");
  // Another Enter on the unchanged field must not request a new proposal
  // or operate the review button. A deliberate edit remains possible.
  await page.keyboard.press("Enter");
  await settle(page);
  assert.equal(f.plans.length, 1);
  assert.equal(await create.isVisible(), true);
  assert.equal(await page.locator("#submit").isDisabled(), true);
  assert.equal(await page.getByRole("region", { name: "Create in Pages?" }).isVisible(), true);
  await tabTo(page, "#actions button.primary");
  const old = await create.elementHandle();
  await page.keyboard.press("Tab");
  assert.equal(await f.button("Cancel").evaluate((el) => el === document.activeElement), true);
  await page.keyboard.press("Enter");
  await f.stopped();
  await settle(page);
  assert.equal(await focus(page), "request");
  assert.equal(await input.inputValue(), task);
  await old.evaluate((el) => el.click());
  await page.keyboard.type(" instead");
  assert.equal(await input.inputValue(), task + " instead");
  assert.equal(f.plans.length, 1);
  await page.keyboard.press("Enter");
  await f.eventually(() => f.plans.length === 2);
  await f.deliver(1, card);
  await tabTo(page, "#actions button.primary");
  await page.keyboard.press("Enter");
  await f.eventually(() => f.plans.length === 3);
  assert.equal(f.plans[2].args.reviewTurn, f.plans[1].id);
  assert.equal(f.plans[2].args.task, task + " instead");
  const turn = f.state.turn_id;
  await page.keyboard.press("Escape");
  await f.eventually(() => f.state.turn_id > turn);
  await f.deliver(2, { plan: card.plan, automatic: "blank" });
  assert.equal(f.starts.length + f.effects.length, 0);
}

export async function keyboardStop(t, fixture) {
  const f = await compact(t, fixture);
  const { page } = f;
  await page.keyboard.type(task);
  await page.keyboard.down("Enter");
  await f.eventually(() => f.plans.length === 1);
  const turn = f.state.turn_id;
  await page.keyboard.down("Enter");
  await settle(page);
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await settle(page);
  assert.equal(f.plans.length, 1);
  assert.equal(f.state.turn_id, turn);
  await tabTo(page, "#stop");
  assert.equal(await page.locator("#stop").getAttribute("aria-keyshortcuts"), "Escape");
  await page.keyboard.press("Space");
  await f.stopped();
  await f.deliver(0, card);
  assert.equal(await focus(page), "request");
  assert.equal(await f.input.inputValue(), task);
  assert.equal(await page.locator("#review").isVisible(), false);
  assert.equal(f.starts.length + f.effects.length, 0);

  const late = await compact(t, fixture);
  const gate = Promise.withResolvers();
  late.audio.stopDelay = gate.promise;
  await late.page.keyboard.type(task);
  await late.page.keyboard.press("Enter");
  await late.eventually(() => late.plans.length === 1);
  await tabTo(late.page, "#stop");
  await late.page.keyboard.press("Space");
  await late.stopped();
  await tabTo(late.page, "#more");
  gate.resolve();
  await late.deliver(0, card);
  assert.equal(await focus(late.page), "more");
  assert.equal(late.plans.length, 1);
}

export async function keyboardSetup(t, fixture) {
  const f = await compact(t, fixture, (config) => {
    assert.equal(config.base, "https://planner.invalid");
    assert.equal(config.model, "local-test");
    assert.equal(config.key, "");
    return { planner_connected: true, model: config.model };
  });
  const { page } = f;
  f.state.voice_engine = null;
  f.state.planner_connected = false;
  await f.notify("symbol:open", "type");
  await page.emulateMedia({ forcedColors: "active" });
  await page.keyboard.type(task);
  await page.keyboard.press("Enter");
  await page.locator("#result").filter({ hasText: "Settings" }).waitFor();
  await tabTo(page, "#more");
  await page.keyboard.press("Enter");
  await tabTo(page, "#window-select");
  await page.keyboard.press("Escape");
  assert.equal(await focus(page), "more");
  await page.keyboard.press("Enter");
  await tabTo(page, "#settings");
  await page.keyboard.press("Enter");
  await tabTo(page, "#key");
  await page.keyboard.type("synthetic");
  await page.keyboard.press("Escape");
  assert.equal(await page.locator("#key").inputValue(), "");
  assert.equal(await focus(page), "request");
  assert.equal(await f.input.inputValue(), task);
  const outline = await f.input.evaluate((el) => getComputedStyle(el).outlineStyle);
  assert.notEqual(outline, "none");
  await tabTo(page, "#more");
  await page.keyboard.press("Enter");
  await tabTo(page, "#settings");
  await page.keyboard.press("Enter");
  await page.keyboard.type("https://planner.invalid");
  await page.keyboard.press("Tab");
  await page.keyboard.type("local-test");
  await page.keyboard.press("Enter");
  await page.locator("#config").waitFor({ state: "hidden" });
  assert.equal(f.state.planner_connected, true);
  assert.equal(await focus(page), "request");
  assert.equal(await f.input.inputValue(), task);
  assert.equal(f.plans.length + f.effects.length + f.audio.starts.length + f.permissions.length, 0);
}

export async function keyboardPayload(t, fixture) {
  const f = await fixture(t);
  const { page } = f;
  await page.setViewportSize({ width: 360, height: 320 });
  const text = Array.from({ length: 40 }, (_, index) => "Agenda item " + (index + 1)).join("\n");
  await page.keyboard.type("Append my agenda to the focused field.");
  await page.keyboard.press("Enter");
  await f.eventually(() => f.plans.length === 1);
  await f.deliver(0, {
    plan: { kind: "edit_draft", mode: "append", text },
    review: { kind: "edit", target: "Reports", detail: text },
  });
  await f.button("Apply edit once").waitFor();
  await tabTo(page, "#body");
  const body = page.locator("#body");
  assert.equal(await body.getAttribute("tabindex"), "0");
  assert.ok(await body.evaluate((el) => el.scrollHeight > el.clientHeight));
  const bounds = await body.evaluate((el) => {
    const { top, bottom } = el.getBoundingClientRect();
    return {
      top,
      bottom,
      toolbar: document.querySelector("header").getBoundingClientRect().bottom,
      height: innerHeight,
    };
  });
  assert.ok(bounds.top >= bounds.toolbar && bounds.bottom <= bounds.height, JSON.stringify(bounds));
  await page.keyboard.press("End");
  await page.waitForFunction(() => {
    const el = document.getElementById("body");
    return el.scrollTop + el.clientHeight >= el.scrollHeight - 1;
  });
  await page.keyboard.press("Tab");
  assert.equal(await f.button("Apply edit once").evaluate((el) => el === document.activeElement), true);
  assert.equal(await f.button("Apply edit once").getAttribute("aria-describedby"), "heading details");
  assert.ok(
    await page.locator("#stop").evaluate((el) => {
      const r = el.getBoundingClientRect();
      return (
        r.top >= 0 &&
        r.bottom <= innerHeight &&
        document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === el
      );
    }),
  );
  await page.keyboard.press("Escape");
  await f.stopped();
  await settle(page);
  assert.equal(await focus(page), "request");
  assert.equal(f.plans.length, 1);
  assert.equal(f.starts.length + f.effects.length, 0);
}

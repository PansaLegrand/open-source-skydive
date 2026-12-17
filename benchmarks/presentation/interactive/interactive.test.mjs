import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { setTimeout as wait } from "node:timers/promises";
import { brief } from "../scenario.mjs";
import { openPanel } from "./index.mjs";

const empty = {
  goal: "",
  revision: 0,
  selected: null,
  paused: false,
  pending: 0,
  unresolved: false,
  pages: [],
};
const cover = {
  id: 1,
  objects: [
    {
      id: 2,
      kind: "title",
      text: "Harbor Printworks",
      points: 60,
      x: 76,
      y: 170,
      width: 1128,
      height: 160,
    },
    { id: 3, kind: "body", text: "Annual review", points: 26, x: 76, y: 370, width: 1050, height: 160 },
  ],
};
const metrics = {
  id: 4,
  objects: [
    { id: 5, kind: "title", text: "Visits doubled", points: 42, x: 76, y: 100, width: 1128, height: 100 },
    { id: 6, kind: "body", text: "From 120 to 240", points: 22, x: 76, y: 240, width: 396, height: 240 },
    {
      id: 7,
      kind: "chart",
      labels: ["Q1", "Q2", "Q3", "Q4"],
      values: [120, 165, 190, 240],
      x: 536,
      y: 232,
      width: 580,
      height: 320,
    },
    {
      id: 8,
      kind: "caption",
      text: "Quarterly visits",
      points: 14,
      x: 76,
      y: 606,
      width: 1128,
      height: 56,
    },
  ],
};
const initial = { ...empty, goal: brief, revision: 1, selected: 1, pending: 1, pages: [cover] };
const complete = { ...initial, revision: 2, selected: 4, pending: 0, pages: [cover, metrics] };

async function until(test) {
  for (let i = 0; i < 200; i++) {
    if (test()) return;
    await wait(10);
  }
  assert.fail("No matching host event");
}

// Replies, interrupts and late arrivals are controlled independently.
async function fixture(t, start = empty) {
  const calls = [],
    saves = [];
  let current = structuredClone(start),
    stops = 0;
  const host = {
    snapshot: async () => structuredClone(current),
    async stop() {
      stops++;
      current.paused = current.pending > 0;
      return structuredClone(current);
    },
    async request(task, script, { observe, stepDelay }) {
      const result = Promise.withResolvers();
      let steps = 0;
      calls.push({
        task,
        script,
        stepDelay,
        async commit(next, edit) {
          current = structuredClone(next);
          steps++;
          await observe({ state: next, edit, revision: next.revision });
        },
        late: (state) => observe({ state, edit: { op: "advance" }, revision: state.revision }),
        finish: (options = {}) =>
          result.resolve({ state: structuredClone(current), interrupted: false, steps, ...options }),
        reject: () => result.reject(Error("SECRET_HOST_FAILURE")),
      });
      return result.promise;
    },
  };
  const save = Promise.withResolvers();
  const ui = await openPanel(
    host,
    async (state) => {
      saves.push(state);
      return save.promise;
    },
    { model: "test-model" },
    { headless: true },
  );
  const { page } = ui;
  page.setDefaultTimeout(4000);
  const errors = [];
  page.on("pageerror", () => errors.push("page error"));
  t.after(async () => {
    save.resolve({ file: "trial/Review.pptx" });
    for (const call of calls) call.finish({ interrupted: true });
    await ui.close();
    assert.deepEqual(errors, []);
  });
  const task = page.locator("#request");
  const submit = async (text) => {
    const n = calls.length;
    await task.fill(text);
    await task.press("Enter");
    await until(() => calls.length > n);
    return calls[n];
  };
  const expectStatus = async (text) => page.locator("#status").filter({ hasText: text }).waitFor();
  return {
    page,
    ui,
    calls,
    saves,
    save,
    task,
    submit,
    expectStatus,
    get stops() {
      return stops;
    },
    replace: (state) => {
      current = state;
    },
  };
}

test("Load a brief locally, observe real 1280×720 geometry, then export one stable revision", async (t) => {
  const f = await fixture(t);
  const { page } = f;
  const disclosure = await page.locator("#disclosure").textContent();
  assert.match(disclosure, /Kie.ai.*test-model/);
  assert.match(disclosure, /chart.*verified edit/);
  await page.locator("#example").click();
  assert.equal(await f.task.inputValue(), brief);
  assert.equal(f.calls.length, 0);
  assert.equal(await page.locator("#export").isDisabled(), true);
  await f.task.press("Enter");
  await until(() => f.calls.length === 1);
  const call = f.calls[0];
  assert.equal(call.task, brief);
  assert.equal(call.script, undefined);
  assert.equal(call.stepDelay, 900);
  await call.commit(initial, { op: "create" });
  await f.expectStatus("1 of 2");
  assert.match(await page.locator("#position").innerText(), /Slide 1 of 2/);
  assert.equal(await page.locator("#preview [data-kind=title]").textContent(), "Harbor Printworks");
  assert.equal(await page.locator("#export").isDisabled(), true);
  await call.commit(complete, { op: "advance" });
  assert.equal(await page.locator("#export").isDisabled(), true);
  call.finish();
  await f.expectStatus("Ready");
  await page.waitForFunction(() => {
    const canvas = document.querySelector("#preview .slide").getBoundingClientRect();
    const target = document.querySelector("#preview").getBoundingClientRect();
    return Math.abs(canvas.width - target.width) < 2;
  });
  const shape = await page.locator("#preview [data-kind=chart]").boundingBox();
  const slide = await page.locator("#preview .slide").boundingBox();
  const scale = slide.width / 1280;
  assert.ok(Math.abs((shape.x - slide.x) / scale - 536) < 2);
  assert.ok(Math.abs((shape.y - slide.y) / scale - 232) < 2);
  assert.ok(Math.abs(shape.width / scale - 580) < 2);
  assert.ok(Math.abs(slide.height / scale - 720) < 2);
  assert.equal(
    await page.locator("#preview [data-kind=title]").evaluate((el) => el.style.fontSize),
    "42pt",
  );
  assert.equal(await page.locator("#preview rect").count(), 4);
  const mini = await page.locator(".mini [data-kind=chart]").boundingBox();
  const svg = await page.locator(".mini svg").boundingBox();
  assert.ok(Math.abs(mini.width - svg.width) < 1 && Math.abs(mini.height - svg.height) < 1);
  assert.match(await page.locator("#preview svg").getAttribute("aria-label"), /Q1 120.*Q4 240/);
  await page.locator(".thumb").first().click();
  assert.match(await page.locator("#message").innerText(), /Slide 2 is still selected/);
  await page.locator("#follow").click();
  assert.equal(f.calls.length, 1);
  assert.equal(
    await page.evaluate(() => window.presentation({ type: "export", revision: 2, file: "invalid" })),
    false,
  );
  await page.locator("#export").click();
  await until(() => f.saves.length === 1);
  assert.deepEqual(f.saves[0], complete);
  assert.equal(await page.evaluate(() => window.presentation({ type: "export", revision: 2 })), false);
  f.save.resolve({ file: "trial/Review.pptx" });
  await page.locator("#file").waitFor();
  assert.equal(await page.locator("#file").innerText(), "trial/Review.pptx");
  assert.equal(await page.locator("#export").isDisabled(), true);
  assert.equal(f.saves.length, 1);
});

test("Typing stops work; submit queues only after the old turn settles and ignores a late slide", async (t) => {
  const f = await fixture(t);
  const first = await f.submit("Give me a short annual review.");
  await first.commit(initial, { op: "create" });
  const correction = "A little smaller. Keep the rest as it is.";
  await f.task.pressSequentially(correction);
  await until(() => f.stops === 1);
  assert.equal(f.calls.length, 1);
  await f.task.press("Enter");
  await f.expectStatus("Correction queued");
  await first.late(complete);
  assert.equal(await f.page.locator(".thumb").count(), 1);
  first.finish({ interrupted: true, state: complete });
  await until(() => f.calls.length === 2);
  assert.equal(f.calls[1].task, correction);
  const changed = structuredClone({ ...initial, revision: 2, paused: true });
  changed.pages[0].objects[0].points = 50;
  await f.calls[1].commit(changed, { op: "size", object: 2 });
  f.calls[1].finish();
  await f.expectStatus("Paused");
  assert.equal(
    await f.page.locator("#preview [data-kind=title]").evaluate((el) => el.style.fontSize),
    "50pt",
  );
  assert.equal(await f.page.locator("#export").isDisabled(), true);
  const resume = await f.submit("Continue the rest.");
  const done = structuredClone({ ...complete, revision: 3, pages: [changed.pages[0], metrics] });
  await resume.commit(done, { op: "resume" });
  resume.finish();
  await f.expectStatus("Ready");
  assert.equal(await f.page.locator(".thumb").count(), 2);
  assert.equal(f.stops, 1);
});

test("Escape retires a queued correction, Stop and close abort before late completion", async (t) => {
  const f = await fixture(t);
  const first = await f.submit("Plan a talk.");
  await f.task.fill("Stop and try something else");
  await f.task.press("Enter");
  await f.expectStatus("Correction queued");
  await f.page.keyboard.press("Escape");
  first.finish({ interrupted: true });
  await f.expectStatus("Ready for a brief");
  assert.equal(f.calls.length, 1);
  const second = await f.submit("Try the short version");
  await f.page.locator("#stop").click();
  await until(() => f.stops === 2);
  second.finish({ interrupted: true });
  await f.expectStatus("Ready for a brief");
  const third = await f.submit("Try the long version");
  const quitting = f.page.close();
  await until(() => f.stops === 3);
  third.finish({ interrupted: true });
  await quitting;
  await f.ui.closed;
  assert.equal(f.saves.length, 0);
});

test("A failed file receipt cannot replay the same export or leak host details", async (t) => {
  const f = await fixture(t, complete);
  await f.page.locator("#export").click();
  await until(() => f.saves.length === 1);
  f.save.reject(Error("SECRET_PATH"));
  await f.page.locator("#message").filter({ hasText: "Couldn’t verify the export" }).waitFor();
  assert.equal(await f.page.locator("#export").isDisabled(), true);
  assert.equal(await f.page.evaluate(() => window.presentation({ type: "export", revision: 2 })), false);
  assert.equal(f.saves.length, 1);
  assert.doesNotMatch(await f.page.locator("body").textContent(), /SECRET_PATH/);
});

test("Named palettes update both the native selection and the thumbnail previews", async (t) => {
  const colors = JSON.parse(readFileSync(new URL("../palettes.json", import.meta.url), "utf8"));
  const rgb = (hex) =>
    "rgb(" +
    hex
      .match(/../g)
      .map((v) => parseInt(v, 16))
      .join(", ") +
    ")";
  const f = await fixture(t, complete);
  const { page } = f;
  let revision = 2;
  for (const palette of ["harbor", "ink", "clay"]) {
    if (palette !== "harbor") {
      const job = await f.submit("Use the " + palette + " palette.");
      await job.commit({ ...complete, revision: ++revision, palette }, { op: "restyle", palette });
      job.finish();
      await f.expectStatus("Ready");
    }
    const scheme = colors[palette];
    const color = (selector, property = "color") =>
      page.locator(selector).evaluate((el, key) => getComputedStyle(el)[key], property);
    assert.equal(await color("#preview .slide", "backgroundColor"), rgb(scheme.paper));
    assert.equal(await color("#preview [data-kind=title]"), rgb(scheme.dark));
    assert.equal(await color("#preview [data-kind=body]"), rgb(scheme.body));
    assert.equal(await color("#preview [data-kind=caption]"), rgb(scheme.caption));
    assert.equal(await color(".thumb:first-child .slide", "backgroundColor"), rgb(scheme.dark));
    assert.equal(await color(".thumb:first-child [data-kind=title]"), rgb(scheme.light));
    assert.equal(await color(".thumb:first-child [data-kind=body]"), rgb(scheme.subtitle));
    for (const prefix of [".thumb:last-child", "#preview"]) {
      assert.equal(await color(prefix + " rect:first-of-type", "fill"), rgb(scheme.muted));
      assert.equal(await color(prefix + " rect:last-of-type", "fill"), rgb(scheme.accent));
    }
  }
  assert.equal(f.calls.length, 2);
  assert.equal(f.saves.length, 0);
});

test("Private errors and untrusted text are inert, and stale or unresolved state cannot be saved", async (t) => {
  const f = await fixture(t, complete);
  const { page } = f;
  assert.equal(
    await page.evaluate(() =>
      fetch("https://blocked.invalid/").then(
        () => true,
        () => false,
      ),
    ),
    false,
  );
  assert.equal(
    await page.evaluate(() => window.presentation({ type: "submit", id: 1, task: "Review", revision: 0 })),
    false,
  );
  assert.equal(f.calls.length, 0);
  const failed = await f.submit("Please make a change.");
  failed.reject();
  await f.expectStatus("Ready");
  assert.equal(await f.task.inputValue(), "Please make a change.");
  assert.doesNotMatch(await page.locator("body").textContent(), /SECRET_HOST_FAILURE/);
  const fresh = await f.submit("Change the heading.");
  const changed = structuredClone({ ...complete, revision: 3 });
  changed.pages[1].objects[0].text = "<script>alert(1)</script><button>Publish</button>";
  await fresh.commit(changed, { op: "replace_text", object: 5 });
  fresh.finish();
  await f.expectStatus("Ready");
  assert.equal(await page.locator("#preview [data-kind=title] *").count(), 0);
  f.replace({ ...changed, revision: 4, unresolved: true });
  await page.locator("#export").click();
  await f.expectStatus("Check the draft");
  assert.equal(f.saves.length, 0);
  assert.equal(await page.locator("#submit").isDisabled(), true);
});

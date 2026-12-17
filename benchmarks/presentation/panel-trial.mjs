// Type through Chrome into the actual Pi and Rust bridge. Only the model
// replies are scripted. The panel never sees this script or file paths in advance.
import assert from "node:assert/strict";
import { openPanel } from "./interactive/index.mjs";
import { brief, pages, item, checkSeries } from "./scenario.mjs";

export async function panelTrial(host, publish) {
  let planned, saved;
  const source = {
    snapshot: host.snapshot,
    stop: host.stop,
    request(task, unused, options) {
      assert.equal(unused, undefined);
      assert.equal(task, planned?.task);
      const { script } = planned;
      planned = undefined;
      return host.request(task, script, options);
    },
  };
  const window = await openPanel(
    source,
    async (state) => {
      saved = await publish(state);
      return saved;
    },
    { model: host.model },
    { headless: true },
  );
  const { page } = window;
  try {
    page.setDefaultTimeout(16000);
    const submit = async (task, script) => {
      assert.equal(planned, undefined);
      planned = { task, script };
      await page.locator("#request").fill(task);
      await page.keyboard.press("Enter");
    };
    const waitRevision = async (n, phase) =>
      page.waitForFunction(
        ([n, phase]) =>
          document.getElementById("revision").textContent === "Revision " + n &&
          document.body.dataset.phase === phase,
        [n, phase],
      );
    await page.locator("#example").click();
    planned = { task: brief, script: { op: "create", pages } };
    await page.locator("#submit").click();
    await waitRevision(2, "working");
    await page.keyboard.press("Escape");
    await waitRevision(2, "paused");
    const partial = await host.snapshot();
    assert(partial.paused && partial.pending === 3);
    assert(await page.locator("#export").isDisabled());
    const slide = partial.pages[1],
      title = item(slide, "title");
    const resize = (points) => ({
      op: "size",
      page: slide.id,
      object: title.id,
      relative: true,
      points,
    });
    await submit("Increase the title size by six points.", resize(6));
    await waitRevision(3, "paused");
    assert.equal(item((await host.snapshot()).pages[1], "title").points, title.points + 6);
    await submit("Two points smaller.", resize(-2));
    await waitRevision(4, "paused");
    assert.equal(item((await host.snapshot()).pages[1], "title").points, title.points + 4);
    await submit("Use cool indigo colors for this deck.", { op: "restyle", palette: "ink" });
    await waitRevision(5, "paused");
    await submit("Continue.", { op: "resume" });
    await waitRevision(8, "idle");
    const state = await host.snapshot();
    checkSeries(state);
    assert.equal(state.palette, "ink");
    assert.equal(item(state.pages[1], "title").points, title.points + 4);
    assert.equal(await page.locator(".thumb").count(), 5);
    await page.locator("#export").click();
    await page.locator("#file").waitFor();
    assert.equal(await page.locator("#file").textContent(), saved.file);
    assert.equal(await page.locator("#export").isDisabled(), true);
    assert.deepEqual(await host.snapshot(), state);
    return { ...saved, revision: state.revision, pages: state.pages.length, steps: 5 };
  } finally {
    await window.close();
  }
}

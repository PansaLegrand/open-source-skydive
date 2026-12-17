import { item } from "./scenario.mjs";
import assert from "node:assert/strict";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { lstatSync, copyFileSync, constants, writeFileSync } from "node:fs";

// The compiler and document staging are native and test-only. The helper can
// address only the newly opened synthetic source. Never log real window titles.
export async function nativeTrial(host, state, journal, dir, verify, original) {
  const initial = await host.mirror("open", state.revision);
  let previous = initial.sizes;
  assert.deepEqual(
    previous,
    state.pages.map((p) => item(p, "title").points),
    "Imported title sizes changed.",
  );
  const target = state.pages.findIndex((p) => p.id === state.selected);
  assert(target >= 0);
  assert.equal(initial.selected, target + 1);
  const baseline = previous[target];
  const trace = [baseline];
  for (const [command, points] of [
    ["Make the current title eight points bigger.", 8],
    ["A little smaller. Take three points off the same title.", -3],
  ]) {
    const page = state.pages[target];
    const title = item(page, "title");
    journal({ event: "native_start", index: trace.length });
    const edited = await host.request(command, {
      op: "size",
      page: page.id,
      object: title.id,
      points,
      relative: true,
    });
    const expected = structuredClone(state);
    item(expected.pages[target], "title").points += points;
    expected.revision++;
    assert.deepEqual(edited.state, expected, "Incorrect target or magnitude. Stopped before Keynote.");
    state = edited.state;
    const receipt = await host.mirror("sync", state.revision);
    assert.equal(receipt.selected, target + 1);
    const wanted = [...previous];
    wanted[target] += points;
    assert.deepEqual(receipt.sizes, wanted, "Unexpected title readback.");
    previous = receipt.sizes;
    trace.push(previous[target]);
    journal({ event: "native_title", index: trace.length - 1, points: previous[target] });
  }
  const { folder } = await host.mirror("complete", state.revision);
  assert(/^skydive-keynote-[A-Za-z0-9]+$/.test(folder));
  for (const name of ["Edited.key", "Edited.pptx"]) {
    const f = lstatSync(join(tmpdir(), folder, name));
    assert(f.isFile() && f.size > 100);
  }
  // Preserve only the disposable trial's evidence. Never pass the deck to a model.
  writeFileSync(join(dir, "expected.json"), JSON.stringify(state), { flag: "wx", mode: 0o600 });
  for (const name of ["Edited.key", "Edited.pptx"]) {
    copyFileSync(join(tmpdir(), folder, name), join(dir, name), constants.COPYFILE_EXCL);
  }
  console.log("Keynote title points", trace.join(" > "));
  assert.equal(verify("keynote", join(dir, "Edited.pptx"), state), "verified");
  console.log("Private Keynote result ·", dir);
  const controls = JSON.parse(verify("keynote_controls", join(dir, "Edited.pptx"), state, original));
  assert(controls.ok && controls.count === 10);
  return {
    points: trace,
    selected: target + 1,
    checkedTitles: previous.length,
    controls: controls.count,
  };
}

// Synthetic negative controls for the scorer, independent of the desktop build.
import assert from "node:assert/strict";
import { test } from "node:test";
import { verify } from "../scripts/m1-fixture/verify.mjs";

const original = ["Amber Report", "Green Report", "Blue Report", "Red Report"];
const next = [original[2], original[0], original[3], original[1]];
const sample = (seq, event, changes) => ({
  run: "one",
  seq,
  ms: 300 * seq,
  event,
  width: 580,
  height: 448,
  order: original,
  selected: original[0],
  blue: [-730, 350, 496, 52],
  ...changes,
});
const moved = { order: next, blue: [-730, 246, 496, 52] };
const selected = { ...moved, selected: "Blue Report" };
const task = [
  sample(0, "start"),
  sample(1, "reorder", moved),
  sample(2, "select", selected),
  sample(3, "resize", { ...selected, width: 660 }),
  sample(4, "resize", selected),
  sample(5, "finish", selected),
];
const log = (rows) => rows.map((r) => JSON.stringify(r)).join("\n") + "\n";

test("M1 fixture scorer checks the reordered target, positive width change and restoration", () => {
  assert.deepEqual(verify(log(task)), {
    observedSelection: "Blue Report",
    widenedBy: 80,
    restoredWidth: 580,
  });
  assert.throws(() => verify(log(task.slice(0, -1))));
  assert.throws(() => verify(log([task[0], { ...task.at(-1), seq: 1 }])));
});

test("M1 fixture scorer rejects transient wrong targets and untrusted or incomplete traces", () => {
  for (const [index, change] of [
    [1, { order: original }],
    [1, { blue: task[0].blue }],
    [2, { selected: "Green Report" }],
    [2, { run: "other" }],
    [2, { ms: 0 }],
    [3, { width: 600 }],
    [3, { event: "move" }],
    [4, { width: 660 }],
    [5, { selected: "" }],
    [5, { height: 490 }],
  ]) {
    const replay = structuredClone(task);
    Object.assign(replay[index], change);
    assert.throws(() => verify(log(replay)), JSON.stringify(change));
  }
  assert.throws(() => verify(log(task.filter((r) => r.seq !== 3))));
});

test("M1 movement scorer requires 100 actual geometry changes and reports no latency score", () => {
  const motion = Array.from({ length: 100 }, (_, i) =>
    sample(i + 1, "move", { blue: [-730 + 40 * ((i + 1) % 2), 350, 496, 52] }),
  );
  const replay = [task[0], ...motion, sample(101, "finish")];
  assert.deepEqual(verify(log(replay), "movement"), {
    observedMovements: 100,
    overlayLatencyMeasured: false,
  });
  replay[47].blue = replay[46].blue;
  assert.throws(() => verify(log(replay), "movement"));
});

test("native resize animation is monotone and any extra resize fails", () => {
  const record = (widths) =>
    log(
      [
        ...task.slice(0, 3),
        ...widths.map((width) => sample(0, "resize", { ...selected, width })),
        task.at(-1),
      ].map((r, seq) => ({ ...r, seq, ms: seq * 20 })),
    );
  assert.equal(
    verify(record([602, 628, 660, 622, 585, 580])).restoredWidth,
    580,
  );
  for (const bad of [
    [640, 638, 660, 580],
    [660, 670, 580],
    [660, 580, 660, 580],
    [660, 581],
  ]) {
    assert.throws(() => verify(record(bad)));
  }
});
test("display control receipts require Toggle, Undo and both densities without other effects", () => {
  const trial = ["start", "details", "details", "density", "density", "finish"]
    .map((event, i) => sample(i, event, {
      details: i === 1, compact: i === 3, decoy: false,
      blue: [-730, 350, 496, i === 3 ? 33 : 52],
    }));
  assert.deepEqual(verify(log(trial), "controls"), {
    verifiedDisplayChanges: 4, restored: true, decoyChanges: 0,
  });
  for (const edit of [{ decoy: true }, { details: false }, { width: 660 }, { selected: "Blue Report" }]) {
    const changed = structuredClone(trial);
    Object.assign(changed[1], edit);
    assert.throws(() => verify(log(changed), "controls"));
  }
  assert.throws(() => verify(log(trial.slice(1)), "controls"));
});

test("stop verifier requires no changes, even if later undone", () => {
  const end = sample(1, "finish");
  assert.deepEqual(verify(log([task[0], end]), "stop"), {
    observedChanges: 0,
    stopLatencyMeasured: false,
  });
  assert.throws(() => verify(log(task), "stop"));
});

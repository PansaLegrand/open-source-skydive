// Offline scorer. This checks the fixture's actual state transitions. It cannot
// attribute them to the assistant, prove speech recognition or time an overlay.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const original = ["Amber Report", "Green Report", "Blue Report", "Red Report"];
const reordered = [original[2], original[0], original[3], original[1]];
const samePoint = (a, b) => Math.abs(a - b) <= 1;

export function verify(trace, mode = "task") {
  const rows = trace
    .trim()
    .split(/\r?\n/)
    .map((raw, n) => {
      let r;
      try {
        r = JSON.parse(raw);
      } catch {
        throw Error("Invalid JSON at line " + (n + 1));
      }
      assert.equal(r.seq, n, "missing, reordered or duplicated observation");
      assert.ok(typeof r.run === "string" && r.run, "missing run identity");
      assert.ok(
        [r.ms, r.width, r.height].every(Number.isFinite),
        "invalid state",
      );
      assert.ok(
        r.blue?.length === 4 &&
          r.blue.every(Number.isFinite) &&
          r.blue[2] > 0 &&
          r.blue[3] > 0,
        "missing visible Blue Report geometry",
      );
      return r;
    });
  assert.ok(["task", "movement", "stop", "controls"].includes(mode), "unknown test");
  const first = rows[0];
  assert.equal(first.event, "start", "missing start");
  assert.equal(
    rows.at(-1).event,
    "finish",
    "close the fixture to complete the trace",
  );
  assert.ok(samePoint(first.width, 580), "unexpected initial width");
  assert.ok(first.height >= 396, "unexpected initial height");
  if (mode === "controls") {
    const expected = [
      ["start", false, false],
      ["details", true, false],
      ["details", false, false],
      ["density", false, true],
      ["density", false, false],
      ["finish", false, false],
    ];
    assert.equal(rows.length, expected.length, "unexpected or missing operation");
    for (const [index, r] of rows.entries()) {
      assert.equal(r.run, first.run, "mixed runs");
      assert.ok(r.ms >= (rows[index - 1] ?? first).ms, "nonmonotonic time");
      assert.equal(r.decoy, false, "the sharing control must stay off");
      assert.equal(r.width, first.width, "unexpected width change");
      assert.equal(r.height, first.height, "unexpected height change");
      assert.deepEqual(r.order, original);
      assert.equal(r.selected, original[0]);
      assert.deepEqual([r.event, r.details, r.compact], expected[index]);
      assert.ok(samePoint(r.blue[3], r.compact ? 33 : 52), "wrong row height");
    }
    return { verifiedDisplayChanges: 4, restored: true, decoyChanges: 0 };
  }
  let step = 0;
  let last = first;
  for (const r of rows) {
    assert.equal(r.run, first.run, "mixed runs");
    assert.ok(r.ms >= last.ms, "nonmonotonic time");
    assert.ok(samePoint(r.height, first.height), "unexpected height change");
    if (mode === "stop") {
      assert.ok(
        r === first || r === rows.at(-1),
        "unexpected state change during stop trial",
      );
      assert.deepEqual(r.order, original);
      assert.equal(r.selected, original[0]);
      assert.equal(r.width, first.width);
    } else if (mode === "movement") {
      if (r.event === "move") step++;
      else
        assert.ok(
          r === first || r === rows.at(-1),
          "unexpected event during movement",
        );
      assert.deepEqual(r.order, original, "order changed during movement");
      assert.equal(r.selected, original[0], "unexpected selection");
      assert.ok(
        samePoint(r.width, first.width),
        "window resized during movement",
      );
      assert.ok(
        samePoint(r.blue[0], first.blue[0] + 40 * (step % 2)) &&
          r.blue.slice(1).every((v, i) => samePoint(v, first.blue[i + 1])),
        "target displacement missing",
      );
    } else {
      if (r !== first && r !== rows.at(-1)) {
        if (step === 0 && r.event === "reorder") step++;
        else if (step === 1 && r.event === "select") step++;
        // AXSize animations deliver intermediate frames. Accept only a single
        // monotone widening followed by a single monotone restoration.
        else if (step === 2 && r.event === "resize") {
          assert.ok(
            r.width >= last.width && r.width <= first.width + 80,
            "wrong widening trajectory",
          );
          if (r.width === first.width + 80) step++;
        } else if (step === 3 && r.event === "resize") {
          assert.ok(
            r.width <= last.width && r.width >= first.width,
            "wrong restoration trajectory",
          );
          if (r.width === first.width) step++;
        } else
          assert.ok(
            ["select", "resize"].includes(r.event) &&
              last.selected === r.selected &&
              samePoint(last.width, r.width),
            "unexpected action or stale selection",
          );
      }
      assert.deepEqual(
        r.order,
        step ? reordered : original,
        "unexpected report order",
      );
      assert.equal(
        r.selected,
        step >= 2 ? original[2] : original[0],
        "wrong target",
      );
      if (step < 2 || step === 4)
        assert.equal(r.width, first.width, "wrong width");
      if (step)
        assert.ok(r.blue[1] < first.blue[1], "Blue Report did not move up");
    }
    last = r;
  }
  if (mode === "stop")
    return { observedChanges: 0, stopLatencyMeasured: false };
  assert.equal(
    step,
    mode === "movement" ? 100 : 4,
    "incomplete fixture scenario",
  );
  return mode === "movement"
    ? { observedMovements: step, overlayLatencyMeasured: false }
    : {
        observedSelection: last.selected,
        widenedBy: 80,
        restoredWidth: last.width,
      };
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(process.argv[1]).href
) {
  try {
    if (!process.argv[2])
      throw Error(
        "Usage: node scripts/m1-fixture/verify.mjs FILE [task|movement|stop|controls]",
      );
    console.log(
      JSON.stringify(
        verify(readFileSync(process.argv[2], "utf8"), process.argv[3]),
      ),
    );
  } catch (error) {
    console.error("Fixture verification failed.", error.message.split("\n")[0]);
    process.exitCode = 1;
  }
}

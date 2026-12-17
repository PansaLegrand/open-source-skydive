import assert from "node:assert/strict";
import test from "node:test";
import { assessPresentation, sequence } from "./score.mjs";
test("Presentation checks require every receipt, independent controls and the right offline lane", () => {
  for (const panel of [true, false]) {
    const head = "3".repeat(40),
      steps = panel ? 5 : 12;
    const report = {
      head,
      complete: true,
      live: false,
      synthetic: true,
      keynote: false,
      interactive: false,
      panel,
      model: "loopback",
      metered: 0,
      tokens: null,
      controls: 17,
      pages: 5,
      steps,
      calls: steps,
      revision: panel ? 8 : 13,
      file: "local-results/presentation/deck-A3dF65/Review.pptx",
    };
    const score = (patch = {}, list = sequence) => {
      const r = { ...report, ...patch };
      const lines = [
        "Presentation trial · test",
        ...(panel ? [] : [...list, "Verified editable presentation · " + r.file]),
        JSON.stringify(r),
      ];
      return assessPresentation(lines.join("\r\n"), head, panel);
    };
    assert.equal(score().passed, steps);
    assert(score({ file: report.file.replaceAll("/", "\\") }).ok);
    for (const x of [
      { head: "x" },
      { native: {} },
      { complete: false },
      { keynote: true },
      { panel: !panel },
      { live: true },
      { calls: 0 },
      { controls: 16 },
      { pages: 4 },
      { tokens: 23 },
      { revision: 0 },
      { file: "../other.pptx" },
      { interactive: true },
    ])
      assert(!score(x).ok);
    if (!panel) {
      assert(!score({}, sequence.slice(1)).ok);
      assert(!score({}, [...sequence, sequence[0]]).ok);
      assert(!score({}, sequence.toReversed()).ok);
    }
  }
});

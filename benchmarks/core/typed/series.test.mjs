import assert from "node:assert/strict";
import test from "node:test";
import { cases, corrections, matches } from "./cases.mjs";
import { schedule } from "./series.mjs";

test("uncapped series repeat complete passes without dropping or duplicating sample IDs", () => {
  for (const count of [1, 2, 50, 51, 66, 250, 503]) {
    const run = schedule({ live: String(count) }, cases, false);
    const samples = Array.from({ length: run.concurrency }, (_, i) => [...run.worker(i)])
      .flat()
      .sort((a, b) => a.sample - b.sample);
    assert.equal(samples.length, count);
    samples.forEach(({ sample, fixture }, i) => {
      assert.equal(sample, i + 1);
      assert.equal(fixture, cases[i % cases.length]);
    });
  }
  const all = schedule({ live: "all" }, [...cases, ...corrections], false);
  assert.equal(all.count, 66);
  assert.equal(all.concurrency, 3);
  const long = schedule({ live: "10000000" }, cases, false);
  assert.equal(long.worker(0).next().value.sample, 1);
});

test("hosted probes remain explicit and offline CI never uses a real planner", () => {
  for (const live of ["", "0", "-1", "50.5", "1e3", "Infinity", "NaN", "9007199254740992", " 3", "04"])
    assert.throws(() => schedule({ live }, cases, false));
  assert.throws(() => schedule({ live: "all" }, cases, true));
  assert.throws(() => schedule({ live: "80", model: "https://other.invalid" }, cases, false));
  assert.throws(() => schedule({ model: "other" }, cases, false));
  assert.throws(() => schedule({ effort: "low" }, cases, false));
  assert.throws(() => schedule({}, [], false));
  assert.equal(schedule({}, cases, true).live, false);
});

test("correction probes bind the moved row and exact requested text including line breaks", () => {
  for (const os of ["macos", "windows"]) {
    const fixtures = corrections.filter((f) => f.os === os);
    const guide = fixtures.find((f) => f.task === "redirect");
    const select = fixtures.find((f) => f.task === "selection");
    assert.equal(guide.expected.element_id, select.expected.tool.element_id);
    assert(!matches(guide.expected, select.expected));
    assert(
      !matches(select.expected, {
        ...select.expected,
        tool: { ...select.expected.tool, element_id: "view-b-4" },
      }),
    );
    for (const fixture of fixtures) assert(matches(fixture.expected, fixture.expected));
    const edit = cases.find((f) => f.os === os && f.task === "UC2-5").expected;
    assert(!matches(edit, { ...edit, text: edit.text.trimEnd() }));
  }
});

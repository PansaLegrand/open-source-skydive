import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { testBinary } from "../release/planner.mjs";

test("the portable recording matches the tested request and all three branches", () => {
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const source = readFileSync(new URL("../../apps/desktop/src-tauri/src/agent/tests.rs", import.meta.url), "utf8");
  const data = JSON.parse(html.split('id="recording">')[1].split("</script>")[0]);
  assert.ok(source.includes(JSON.stringify(data.request)));
  assert.deepEqual(data.runs.map(r => [r.comfortable, r.details, r.checks.length]), [
    [true, false, 2], [true, true, 2], [false, false, 1],
  ]);
  assert.deepEqual(data.runs[0].decision.tool, {element_id:"ax:0.1", operation:"toggle"});
  for (const run of data.runs.slice(1)) assert.equal(run.decision.kind, "answer");
  for (const run of data.runs) {
    assert.ok(run.checks.every((check, i) => check.ms > (run.checks[i-1]?.ms ?? 0) && check.ms < run.ms));
    assert.equal(run.checks[0].fact, run.comfortable ? "Comfortable · selected" : "Comfortable · not selected");
    if (run.comfortable) assert.equal(run.checks[1].fact, run.details ? "Show details · on" : "Show details · off");
  }
  assert.ok(html.includes("default-src 'none'"));
});

test("a failed build or a non-test binary cannot receive planner credentials", () => {
  const artifact = {reason:"compiler-artifact",profile:{test:true},target:{name:"open-source-skydive"},executable:"fixture"};
  assert.equal(testBinary({code:1,output:JSON.stringify(artifact)}), undefined);
  assert.equal(testBinary({code:0,output:JSON.stringify(artifact)}), "fixture");
  artifact.profile.test = false;
  assert.equal(testBinary({code:0,output:JSON.stringify(artifact)}), undefined);
});

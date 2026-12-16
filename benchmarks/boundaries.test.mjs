import assert from "node:assert/strict";
import test from "node:test";
import { checkBoundaries } from "../scripts/boundaries.mjs";

function fixture() {
  return ["controller", "computer-use", "realtime-session", "local-asr", "office-copies"]
    .map(name => ({name: "skydive-" + name, dependencies:[]}));
}

test("the kernel rejects all dependency kinds and renamed or inactive edges", () => {
  for (const kind of [null, "dev", "build"]) {
    const packages = fixture();
    packages[0].dependencies.push({name:"serde", kind, optional:true, target:"cfg(windows)"});
    assert.throws(() => checkBoundaries(packages), /skydive-controller.*serde/);
  }
  for (const [index, name] of [[1,"reqwest"],[1,"tauri"],[2,"skydive-controller"],[3,"cpal"],[4,"tokio"]]) {
    const packages = fixture();
    packages[index].dependencies.push({name, rename:"helper", kind:null, target:"cfg(windows)"});
    assert.throws(() => checkBoundaries(packages), /unreviewed normal dependency/);
  }
});

test("media replays may use the fake driver only as a test dependency", () => {
  const packages = fixture();
  packages[2].dependencies.push({name:"skydive-computer-use", kind:"dev"});
  checkBoundaries(packages);
  assert.throws(() => checkBoundaries(packages.slice(1)), /skydive-controller/);
  assert.throws(() => checkBoundaries([...packages, packages[0]]), /skydive-controller/);
});

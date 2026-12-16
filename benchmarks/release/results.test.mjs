import test from "node:test";
import assert from "node:assert/strict";
import { compare, javascript, rust, voice, markdown } from "./results.mjs";

test("release evidence rejects empty filters, ignored cases and a missing guard", () => {
  for (const proof of ["running 0 tests", "test abc ... ignored", "test abc ... FAILED"])
    assert.equal(rust(proof, ["abc"]).ok, false);
  assert.equal(rust("test abc ... ok\r\n",["abc"]).ok,true);
  assert.equal(javascript("# tests 1\n# pass 1\n").ok,false);
  assert.equal(voice("document verified=true, Stop latched=true.").ok,false);
});

test("matched versions flag missing coverage and distinguish timing from success", () => {
  const run = { schema:1, platform:"darwin",arch:"arm64",version:"0.7",profile:"offline",
    commit:"abc",complete:true,ok:true,manual:["M1"],suites:[{id:"core",status:"pass",cases:["a","b"],ms:30}] };
  const next = structuredClone(run);
  next.suites[0].ms = 50;
  assert.equal(compare(next,run)[0].deltaMs,20);
  assert.equal(compare(next,run)[0].regressed,false);
  next.suites[0].cases.pop();
  assert.equal(compare(next,run)[0].regressed,true);
  next.suites=[];
  assert.equal(compare(next,run)[0].regressed,true);
  assert.throws(() => compare({...next,arch:"x64"},run));
  assert.throws(() => compare(next,{...run,complete:false}));
  assert.match(markdown(run),/No release gate/);
});

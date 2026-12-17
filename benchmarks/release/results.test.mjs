import test from "node:test";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import { journeys } from "../interaction/cases.mjs";
import { compare, editor, interactions, javascript, rust, voice, markdown, webview, piTransport } from "./results.mjs";

test("a Pi comparison needs one complete receipt and a successful desktop smoke", () => {
  const smoke = "Verified window isolation, dry-run launch routing";
  const line = "pi_comparison=7/7 rust_us=500 worker_us=61000";
  const ok = [line, "pi_resume=verified", smoke].join("\r\n");
  assert.deepEqual(webview(ok), {ok:true, piMatched:7, piResumed:true, referenceUs:500, workerUs:61000});
  for (const bad of [line, smoke, ok.replace("pi_resume=verified",""), ok.replace("7/7","6/7"), ok + "\n" + line])
    assert.equal(webview(bad).ok,false);
});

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

test("every launcher case has a unique release receipt", () => {
  const source = readFileSync(new URL("../interaction/launcher.test.mjs", import.meta.url), "utf8");
  const registered = [...source.matchAll(/^test\(journeys\.(\w+)\s*,/gm)].map(m => m[1]);
  const definitions = [...source.matchAll(/^test\(/gm)];
  assert.equal(registered.length, definitions.length, "Register each launcher test in cases.mjs");
  assert.deepEqual(registered.sort(), Object.keys(journeys).sort());
  assert.equal(new Set(Object.values(journeys)).size, registered.length);
});

test("user journey evidence rejects missing, duplicate, skipped and incomplete runs", () => {
  const receipts = Object.values(journeys).map((name, i) => `ok ${i+1} - ${name}`);
  const totals = [`# pass ${receipts.length}`, "# fail 0", "# cancelled 0", "# skipped 0", "# todo 0"];
  const proof = rows => [...rows, ...totals].join("\r\n");
  assert.equal(interactions(proof(receipts)).ok, true);
  assert.equal(interactions(proof(receipts.slice(1))).ok, false);
  assert.equal(interactions(proof([...receipts, "ok 999 - unregistered"])).ok, false);
  assert.equal(interactions(proof([...receipts.slice(1), receipts[1]])).ok, false);
  assert.equal(interactions(proof(receipts).replace("# skipped 0", "# skipped 1")).ok, false);
  assert.equal(interactions(receipts.join("\n")).ok, false);
});

test("editor evidence preserves unknown enablement and rejects false positives", () => {
  const rows = [
    "b10_observe=blank result=EmptySettableUnknownEnablement",
    "b10_observe=unchanged result=NoNewWindow",
    "b10_observe=populated result=Nonempty",
    "b10_observe=duplicate result=MultipleNewWindows",
    "b10_observe=replace result=PriorSurfaceChanged",
    "b10_observe=readonly result=NotWritable",
  ];
  const proof = rows.join("\r\n");
  assert.equal(editor(proof).ok, true);
  assert.equal(editor(proof).blankEvidence, "EmptySettableUnknownEnablement");
  assert.equal(editor(proof.replace("UnknownEnablement", "Candidate")).ok, true);
  for (const bad of [proof + "\n" + rows[0], rows.slice(1).join("\n"), proof + "\nunknown",
    proof.replace("UnknownEnablement", "Unknown"), proof.replace("NotWritable", "EmptySettableCandidate"),
    proof.replace("populated", "blank"), proof.replace("PriorSurfaceChanged", "NoNewWindow")]) {
    assert.equal(editor(bad).ok, false);
  }
});

test("Pi transport rejects incomplete, duplicate, mismatched or billable receipts",()=>{
  const report={ok:true,live:false,model:"loopback",attempts:8,
    cases:["pages","find","correct","select","controls","vision"].map(name=>({name,ok:true,calls:name==="controls"?3:1})),
    firstUs:80,repeatUs:60,hostPeakBytes:null,workerBytes:1000,binaryBytes:2000};
  const lines=r=>JSON.stringify(r)+"\npi_transport=6/6 requests=8\n";
  assert.equal(piTransport(lines(report)).ok,true);
  for (const changed of [{live:true},{attempts:7},{cases:report.cases.slice(1)},
    {firstUs:0},{cases:report.cases.toReversed()},{ok:false}])
    assert.equal(piTransport(lines({...report,...changed})).ok,false);
  assert.equal(piTransport(lines(report).repeat(2)).ok,false);
  assert.equal(piTransport(JSON.stringify(report)).ok,false);
});

test("typed checks require all controls on this revision and never grant live credit", async()=>{
  const {typedDiagnostic}=await import("./results.mjs");
  const head="3".repeat(40);
  const checks=Object.fromEntries(["expected","wrong-id","unknown-tool","truncated","stop"].map(mode=>[mode,66]));
  const receipt={formatVersion:2,head,checks,complete:true,requested:330,started:330,pending:0,
    attempts:330,matched:330,metered:0,reportedTokens:null,input:"typed",surface:"synthetic",
    live:false,model:"test",suite:"combined"};
  const line=(data)=>JSON.stringify(data)+" local-results/typed/test/report.json\r\n";
  assert.equal(typedDiagnostic(line(receipt),head).passed,330);
  for(const change of [{head:"4".repeat(40)},{live:true},{pending:1},{complete:false},{matched:329},
    {metered:1},{model:"alternate"},{checks:{...checks,stop:65}},{checks:undefined}])
    assert.equal(typedDiagnostic(line({...receipt,...change}),head).ok,false);
  assert.equal(typedDiagnostic(line(receipt)+line(receipt),head).ok,false);
});

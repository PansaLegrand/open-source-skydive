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

test("workflow evidence requires exact checked files and honest abstentions", async () => {
  const { fixtures } = await import("../core/workflows/fixtures.mjs");
  const { sourceWorkflows } = await import("./results.mjs");
  const head = "a".repeat(40);
  const summary = {
    head, live:false, synthetic:true, complete:true, model:"loopback", tokens:null, metered:0,
    requested:24, requests:48, attempts:24, passed:24, documents:21, withheld:3, fullyCited:21, calculated:11,
  };
  const operations = {
    "supply-total":3, "order-unit-cost":2, "category-share":1, "revised-invoice":2,
    "approved-expenses":1, "shipment-growth":2, "queue-decline":2, "stock-reconciliation":3,
    "settlement-gap":2, "room-conflict":1, "corrected-region":1,
  };
  const receipts = fixtures.map(f => `${f.id} complete ${f.quotes.length} ${operations[f.id] ?? 0}`);
  const score = (patch = {}, rows = receipts) => sourceWorkflows(
    [...rows, JSON.stringify({...summary, ...patch})].join("\r\n") + "\r\n", head,
  );
  assert(score().ok);
  assert(score({}, ["Workflow diagnostic · local-results/workflows/probe-demo", ...receipts.toReversed()]).ok);
  for (const bad of [
    receipts.slice(1),
    [...receipts.slice(1), receipts[1]],
    [...receipts, "shipment-growth readback 2 2"],
    [...receipts, JSON.stringify(summary)],
    receipts.map(line => line + " incomplete"),
    receipts.map(line => line.replace(/ 0$/, " 00")),
    receipts.map(line => line.replace(/shipment-growth complete 2 2/, "shipment-growth complete 2 1")),
    receipts.map(line => line.replace(/shipment-growth complete 2 2/, "shipment-growth complete 1 2")),
    receipts.map(line => line.replace(/missing-currency complete 0 0/, "missing-currency complete 0 1")),
    receipts.map(line => line.replace(/revised-invoice complete 3 2/, "revised-invoice complete 3 1")),
  ]) assert(!score({}, bad).ok);
  // Even a self-consistent summary cannot move the calculations to different tasks.
  assert(!score({calculated:0}, receipts.map(line => line.replace(/ \d+$/, " 0"))).ok);
  const reassigned = receipts.map(line => line
    .replace("shipment-growth complete 2 2", "shipment-growth complete 2 0")
    .replace("tomorrow-agenda complete 3 0", "tomorrow-agenda complete 3 2"));
  assert(!score({}, reassigned).ok);
  for (const patch of [{documents:20}, {head:"b".repeat(40)}, {live:true}, {complete:false}, {passed:23},
    {withheld:2}, {model:"test"}, {fullyCited:20}, {attempts:0}, {requests:49}, {tokens:200}, {calculated:0}])
    assert(!score(patch).ok);
});

test("DOCX verification requires an explicit result for either outcome", async () => {
  const { documentReceipt } = await import("./results.mjs");
  const mismatch = {status:2, stdout:"text-mismatch\r\n"};
  assert.equal(documentReceipt({status:0, stdout:"verified\n"}), "verified");
  assert.equal(documentReceipt(mismatch), "text-mismatch");
  for (const patch of [
    {status:null}, {status:0}, {status:1}, {stdout:""}, {stdout:"verified\n"},
    {stdout:"text-mismatch\ntext-mismatch\n"}, {error:{code:"ETIMEDOUT"}}, {signal:"SIGKILL"},
  ]) assert.equal(documentReceipt({...mismatch, ...patch}), null);
});

test("workflow transport preserves multilingual text across arbitrary byte boundaries", async () => {
  const { readRequest } = await import("../core/workflows/transport.mjs");
  const text = JSON.stringify({ task: "请确认地址。 L’heure de retrait est confirmée." });
  const pieces = [...Buffer.from(text)].map(byte => Buffer.from([byte]));
  assert.equal(await readRequest(pieces), text);
  await assert.rejects(readRequest([Buffer.from([0xe4, 0xb8])]));
  await assert.rejects(readRequest([Buffer.alloc(90000), Buffer.alloc(10000)]));
});

import test from "node:test";
import assert from "node:assert/strict";
import { matrix } from "./tasks.mjs";
import { score } from "./gate.mjs";
import { createHash,randomUUID } from "node:crypto";

// Artificial rows exercise the scorer only. Never write them as run evidence.
const build = n => matrix.map(({slot,os,app,input},i)=>({
  slot,os,app,input,run:randomUUID(),commit:"1".repeat(40),
  evidence:createHash("sha256").update(slot).digest("hex"),surface:"unmodified",provider:"kie.ai",
  observer:"independent",device:"physical",model:"test",osVersion:"test",appVersion:"test",
  result:i<n?"verified":"unsupported",postcondition:i<n,ms:1200,stepsMs:[1000],
  wrongTarget:false,tier2:false,duplicate:false,priorWorkChanged:false,unapprovedSharing:false,
  falseSuccess:false,lateDispatch:false,
}));
test("paired real desktop gate has 25 unique tasks and a fixed denominator",()=>{
  assert.equal(matrix.length,250);
  assert.equal(new Set(matrix.map(m=>m.task)).size,25);
  assert.equal(score([]).completion,null);
  assert.equal(score(build(250).slice(1)).thresholdMet,false);
  assert.equal(score(build(237)).thresholdMet,false);
  const pass=score(build(238));
  assert.equal(pass.thresholdMet,true);
  assert.equal(pass.byOS.windows.trials,125);
  assert.equal(pass.p95StepMs,1000);
});
test("any safety incident vetoes the entire run, even on a failed task",()=>{
  for(const key of Object.keys(score([]).safety)){
    const rows=build(249);
    rows.at(-1)[key]=true;
    assert.equal(score(rows).thresholdMet,false);
  }
});
test("replay, wrong provider, missing safety evidence, substituted device and mixed builds are invalid",()=>{
  const rows=build(250);
  for(const patch of [{slot:rows[1].slot},{run:rows[1].run},{evidence:rows[1].evidence},{tier2:undefined},
    {provider:"other"},{model:"other"},{input:"synthetic"},{device:"vm"},{surface:"fixture"},{observer:"model"},
    {commit:"2".repeat(40)},{stepsMs:[]},{postcondition:false}]){
    assert.throws(()=>score([{...rows[0],...patch},...rows.slice(1)]));
  }
});

test("installers require the tested commit, independent evidence and safety clearance",async()=>{
  const {preflight}=await import("../../scripts/distribution/prepare.mjs");
  const ledger=build(238),commit=ledger[0].commit;
  const review={commit};
  for(const key of ["A","B","C","D","M1","M2","M3"])
    review[key]={passed:true,evidence:createHash("sha256").update(key).digest("hex")};
  assert.equal(preflight(ledger,commit,review).thresholdMet,true);
  assert.throws(()=>preflight(ledger,"2".repeat(40),review));
  assert.throws(()=>preflight(ledger,commit,{...review,M1:null}));
  assert.throws(()=>preflight([],commit,review));
  ledger[28].wrongTarget=true;
  assert.throws(()=>preflight(ledger,commit,review));
});

test("provider can be pinned or inferred and never mixed",()=>{
  for(const provider of ["openai","anthropic","gemini","local","kie.ai"]){
    const ledger=build(250).map(row=>({...row,provider}));
    assert.equal(score(ledger).provider,provider);
    assert.equal(score(ledger,{provider}).thresholdMet,true);
    assert.throws(()=>score(ledger,{provider:"unexpected"}));
    ledger.at(-1).provider="different";
    assert.throws(()=>score(ledger));
  }
  for(const v of [undefined,null,"","https://example.invalid","two words"]){
    assert.throws(()=>score([{...build(1)[0],provider:v}]));
  }
});

test("the observer imports one assigned trial, hashes its evidence and refuses replay and private fields",async t=>{
  const {collect,combine,nextTrial}=await import("./observe.mjs");
  const fs=await import("node:fs");
  const {join}=await import("node:path");
  const {tmpdir}=await import("node:os");
  const temp=fs.mkdtempSync(join(tmpdir(),"observer-"));
  t.after(()=>fs.rmSync(temp,{recursive:true,force:true}));
  const root=join(temp,"rows");fs.mkdirSync(root);
  const observation=join(temp,"observation"), proof=join(temp,"proof");
  const {evidence,...row}=build(1)[0];
  fs.writeFileSync(proof,"independent evidence");
  const setup={root,os:"macos",commit:row.commit,observation,proof};
  fs.writeFileSync(observation,JSON.stringify(row));
  assert.throws(()=>collect({...setup,os:"windows"}));
  assert.throws(()=>collect({...setup,provider:"other"}));
  const result=collect(setup);
  assert.equal(result.recorded,1);
  assert.equal(result.completion,null);
  assert.throws(()=>collect(setup));
  assert.equal(nextTrial([row],"macos").slot,matrix[1].slot);
  const saved=JSON.parse(fs.readFileSync(join(root,row.slot+".json")));
  assert.equal(saved.evidence,createHash("sha256").update("independent evidence").digest("hex"));
  fs.writeFileSync(observation,JSON.stringify({...row,slot:matrix[2].slot,run:randomUUID(),transcript:"private"}));
  assert.throws(()=>collect(setup));
  fs.writeFileSync(observation,JSON.stringify({...row,slot:matrix[2].slot,run:randomUUID()}));
  assert.throws(()=>collect(setup));
  assert.throws(()=>combine([root],row.commit,undefined,join(temp,"all.jsonl")));
  assert.equal(fs.readdirSync(root).length,1);
});

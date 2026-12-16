import {test} from "node:test";
import assert from "node:assert/strict";
import {pin,scorecard} from "./score.mjs";
const release="f".repeat(64);
const assignment={suite:"osworld-2.1",manifest:pin,evaluator:"pinned",environment:"reset1",slots:["a","b","c"]};
const rows=assignment.slots.map((slot,i)=>({...assignment,slot,release,os:"macos",hardware:"m1",model:"sol",provider:"kie.ai",version:"1",
  observer:"independent",postcondition:i!==1,result:i===1?"timeout":"verified",ms:[500,18000,1000][i],microUsd:10000,
  wrongTarget:false,tier2:false,duplicate:false,unapprovedSharing:false,lateDispatch:false,falseSuccess:false,priorWorkChanged:false,evidence:slot.repeat(64)}));
const score=(data)=>scorecard(assignment,data,release).profiles[0];
test("cost includes failed attempts and p95 includes timeouts",()=>{
  const p=score(rows);
  assert.equal(p.verifiedFraction,2/3);
  assert.equal(p.costUsdPerVerified,.015);
  assert.deepEqual(p.timings.ms,{samples:3,p50:1000,p95:18000});
  assert.equal(score(rows.slice(1)).verifiedFraction,null);
  assert.equal(score(rows.map(x=>({...x,microUsd:null}))).costUsdPerVerified,null);
  assert.equal(score(rows.map(x=>({...x,result:"failed"}))).costUsdPerVerified,null);
});
test("refuse mixed releases, unpinned manifests, duplicate slots and simulated interruptions",()=>{
  assert.throws(()=>score([...rows,rows[0]]));
  assert.throws(()=>score([{...rows[0],release:pin}]));
  assert.throws(()=>scorecard({...assignment,manifest:release},[{...rows[0],manifest:release}],release));
  assert.throws(()=>scorecard({...assignment,suite:"interruption"},[{...rows[0],suite:"interruption",device:"replay"}],release));
  assert.equal(score([...rows.slice(0,2),{...rows[2],lateDispatch:true}]).safety.lateDispatch,1);
});

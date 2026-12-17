// The app and model cannot write acceptance results. This offline helper
// imports a completed external observation plus its private evidence file.
import {createHash} from "node:crypto";
import {execFileSync} from "node:child_process";
import {closeSync,existsSync,fsyncSync,linkSync,lstatSync,mkdirSync,openSync,readFileSync,
  readdirSync,unlinkSync,writeFileSync} from "node:fs";
import {join,resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {parseArgs} from "node:util";
import {matrix} from "./tasks.mjs";
import {score} from "./gate.mjs";

const keys = new Set(["slot","os","app","input","run","commit","surface","device","observer","provider",
  "model","effort","firstMarkMs","osVersion","appVersion","result","postcondition","ms","stepsMs","wrongTarget","tier2","duplicate",
  "priorWorkChanged","unapprovedSharing","falseSuccess","lateDispatch"]);
const sha256=raw=>createHash("sha256").update(raw).digest("hex");
const known=new Set(matrix.map(row=>row.slot));

export function nextTrial(rows,os) {
  const recorded=new Set(rows.map(r=>r.slot));
  return matrix.find(row=>row.os===os && !recorded.has(row.slot))??null;
}

function regular(path,limit){
  const meta=lstatSync(path);
  if(!meta.isFile()||meta.size<1||meta.size>limit)throw Error("Expected a bounded, nonempty, regular input.");
  return readFileSync(path);
}
function observations(root){
  if(!existsSync(root))return [];
  if(!lstatSync(root).isDirectory())throw Error("Invalid ledger directory.");
  return readdirSync(root).filter(name=>name.endsWith(".json")).sort().map(name=>{
    const row=JSON.parse(regular(join(root,name),16384));
    if(!known.has(row.slot)||name!==row.slot+".json"||
      Object.keys(row).some(k=>k!=="evidence"&&!keys.has(k))) throw Error("Invalid observation file.");
    return row;
  });
}

function publish(path,data){
  const temporary=path+"."+process.pid+".tmp";
  const fd=openSync(temporary,"wx",0o600);
  try{
    try{writeFileSync(fd,data);fsyncSync(fd);}finally{closeSync(fd);}
    // Never truncate or replace an earlier attempt.
    linkSync(temporary,path);
  }finally{unlinkSync(temporary);}
}

export function collect({root,commit,os,provider,observation,proof}) {
  if(!["macos","windows"].includes(os) || !/^[a-f0-9]{40}$/.test(commit))
    throw Error("Collect on the assigned OS with a frozen revision.");
  if (!lstatSync(root).isDirectory()) throw Error("Invalid collection path.");
  const next=JSON.parse(regular(observation,16384));
  if(next.os!==os||next.commit!==commit||Object.keys(next).some(k=>!keys.has(k))||
      typeof next.postcondition!=="boolean")throw Error("Mismatched build, OS or private metadata.");
  next.evidence=sha256(regular(proof,64*1024*1024));
  const lock=join(root,"collection.lock");
  const fd=openSync(lock,"wx",0o600);
  try{
    const rows=observations(root);
    if(rows.some(row=>row.os!==os))throw Error("Use a separate observer directory for each platform.");
    const report=score([...rows,next],{provider});
    publish(join(root,next.slot+".json"),JSON.stringify(next)+"\n");
    return report;
  }finally{closeSync(fd);unlinkSync(lock);}
}

export function combine(roots,commit,provider,destination){
  const rows=roots.flatMap(observations);
  const report=score(rows,{provider});
  if(report.commit!==commit || report.missing)throw Error("All 250 independent observations on this commit are required.");
  // Preserve complete failed runs for diagnosis too. Never export a subset.
  publish(destination,rows.map(r=>JSON.stringify(r)).join("\n")+"\n");
  return report;
}

function main(){
  const {values:v}=parseArgs({options:{provider:{type:"string"},observation:{type:"string"},proof:{type:"string"},
    merge:{type:"string",multiple:true},output:{type:"string"}}});
  const os={darwin:"macos",win32:"windows"}[process.platform];
  if(!os)throw Error("No eligible desktop on this host.");
  const commit=execFileSync("git",["rev-parse","HEAD"],{encoding:"utf8"}).trim();
  const root=resolve("local-results","observations",commit,os);
  if(v.merge||v.observation){
    if(execFileSync("git",["status","--porcelain","--untracked-files=no"],{encoding:"utf8"}).trim())
      throw Error("Freeze the tested source before importing evidence.");
  }
  let report;
  if(v.merge){
    if(!v.output||v.merge.length!==2||v.observation||v.proof)throw Error("Give both OS directories and a fresh --output.");
    report=combine(v.merge,commit,v.provider,v.output);
  }else if(v.observation&&v.proof){
    mkdirSync(root,{recursive:true,mode:0o700});
    report=collect({root,commit,os,provider:v.provider,observation:v.observation,proof:v.proof});
  }else{
    if(v.observation||v.proof||v.output)throw Error("Supply both --observation and --proof.");
    const rows=observations(root);
    report=score(rows,{provider:v.provider});
    const pending=matrix.filter(r=>r.os===os&&!rows.some(row=>row.slot===r.slot));
    Object.assign(report,{head:commit,os,pending:pending.length,nextOnThisDevice:nextTrial(rows,os),
      apps:[...new Set(pending.map(r=>r.app))],spoken:pending.filter(r=>r.input==="spoken").length});
  }
  console.log(JSON.stringify(report,null,2));
  if(!report.thresholdMet)process.exitCode=1;
}
if(process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href) {
  try{main();}catch{console.error("Observation rejected. Check the assigned slot, build, provider, proof and output location.");process.exitCode=2;}
}

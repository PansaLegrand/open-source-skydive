// The app and model cannot write acceptance results. This offline helper
// imports a completed external observation plus its private evidence file.
import {createHash} from "node:crypto";
import {execFileSync} from "node:child_process";
import {closeSync,existsSync,fsyncSync,linkSync,lstatSync,mkdirSync,openSync,
  readdirSync,unlinkSync,writeFileSync} from "node:fs";
import {join,resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {parseArgs} from "node:util";
import {matrix} from "./tasks.mjs";
import {score} from "./gate.mjs";
import {parseRecord, regular} from "./gate-records.mjs";

const sha256=raw=>createHash("sha256").update(raw).digest("hex");
const known=new Set(matrix.map(row=>row.slot));

export function nextTrial(rows,os) {
  const recorded=new Set(rows.map(r=>r.slot));
  return matrix.find(row=>row.os===os && !recorded.has(row.slot))??null;
}

function observations(root, collecting = false) {
  if (!existsSync(root)) return [];
  if (!lstatSync(root).isDirectory()) throw Error("Invalid ledger directory.");
  const files = readdirSync(root);
  if ((!collecting && files.includes("collection.lock")) || files.some(name => name.endsWith(".tmp")))
    throw Error("Collection unfinished. Inspect the original attempt before proceeding.");
  return files.filter(name => name.endsWith(".json")).sort().map(name => {
    const row = parseRecord(regular(join(root, name)));
    if (!known.has(row.slot) || name !== row.slot + ".json")
      throw Error("Invalid observation file.");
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
  if(!["macos","windows"].includes(os) || typeof commit !== "string" || !/^[a-f0-9]{40}$/.test(commit))
    throw Error("Collect on the assigned OS with a frozen revision.");
  if (!lstatSync(root).isDirectory()) throw Error("Invalid collection path.");
  const raw = regular(observation);
  const next = parseRecord(raw);
  if (next.os !== os || next.commit !== commit || Object.hasOwn(next, "evidence"))
    throw Error("Mismatched build, OS or self-supplied evidence.");
  next.evidence = sha256(regular(proof,64*1024*1024));
  if (next.evidence === sha256(raw)) throw Error("The observation cannot be its own proof.");
  const lock=join(root,"collection.lock");
  const fd=openSync(lock,"wx",0o600);
  try{
    const rows=observations(root, true);
    if(rows.some(row=>row.os!==os))throw Error("Use a separate observer directory for each platform.");
    const report=score([...rows,next],{provider});
    publish(join(root,next.slot+".json"),JSON.stringify(next)+"\n");
    return report;
  }finally{closeSync(fd);unlinkSync(lock);}
}

export function combine(roots,commit,provider,destination){
  if (!Array.isArray(roots) || roots.length !== 2)
    throw Error("Use one observer directory per OS.");
  const rows = roots.flatMap(root => {
    const records = observations(root);
    if (new Set(records.map(row => row.os)).size !== 1)
      throw Error("Use one observer directory per OS.");
    return records;
  });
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
    if (v.output) throw Error("Only merging uses an output file.");
    mkdirSync(root,{recursive:true,mode:0o700});
    report=collect({root,commit,os,provider:v.provider,observation:v.observation,proof:v.proof});
  }else{
    if(v.observation||v.proof||v.output)throw Error("Supply both --observation and --proof.");
    const rows=observations(root);
    if (rows.some(row => row.commit !== commit || row.os !== os))
      throw Error("Mismatched collection directory.");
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

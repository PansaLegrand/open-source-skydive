// Default playback needs no API key. A fresh run uses only synthetic controls.
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { plannerProfile, testBinary } from "../release/planner.mjs";

const { values } = parseArgs({options: {live:{type:"boolean"}, "no-open":{type:"boolean"}}});
process.chdir(fileURLToPath(new URL("../../",import.meta.url)));
const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^SKY_/i.test(key)));
const execute = (cmd,args,extra={},timeout=900000) => spawnSync(cmd,args,{
  encoding:"utf8",maxBuffer:32*1024*1024,timeout,env:{...env,...extra},windowsHide:true,
});
let path=resolve("benchmarks/brain/index.html");
if (values.live) {
  const profile=plannerProfile();
  console.log("Running three conditional tasks with the configured model. Only sample control labels and states are used.");
  const compiled=execute("cargo",["test","--locked","--manifest-path","apps/desktop/src-tauri/Cargo.toml","--no-run","--message-format=json"]);
  const binary=testBinary({code:compiled.status,output:compiled.stdout});
  if(!binary) throw Error("The desktop test build failed. Check the desktop build prerequisites.");
  const id="agent::tests::live_conditional_controls";
  const result=execute(binary,["--ignored","--exact",id,"--nocapture"],profile,560000);
  if(result.status!==0 || !result.stdout.includes("test result: ok. 1 passed"))
    throw Error("The conditional probe did not pass. The previous recording is unchanged.");
  const runs=result.stdout.split(/\r?\n/).filter(line=>line.startsWith("DEMO ")).map(line=>JSON.parse(line.slice(5)));
  if(runs.length!==3) throw Error("Incomplete demo recording.");
  const template=readFileSync(path,"utf8");
  const marker='<script type="application/json" id="recording">';
  const start=template.indexOf(marker)+marker.length;
  const end=template.indexOf("</script>",start);
  const {request}=JSON.parse(template.slice(start,end));
  const recording=JSON.stringify({request,model:profile.SKY_LLM_MODEL,date:new Date().toISOString().slice(0,10),runs});
  for(const field of ["SKY_LLM_BASE","SKY_LLM_KEY"]) {
    if(recording.includes(profile[field])) throw Error("Refusing to write private profile data.");
  }
  mkdirSync("local-results/brain",{recursive:true});
  path=resolve(mkdtempSync("local-results/brain/run-"),"index.html");
  writeFileSync(path,template.slice(0,start)+recording.replaceAll("<","\\u003c")+template.slice(end),{flag:"wx"});
}
console.log(path);
if(!values["no-open"]){
  const [cmd,...args]=process.platform==="darwin"?["open",path]:
    process.platform==="win32"?["rundll32.exe","url.dll,FileProtocolHandler",path]:["xdg-open",path];
  if(execute(cmd,args,{},15000).status!==0) throw Error("Open the printed file in a browser.");
}

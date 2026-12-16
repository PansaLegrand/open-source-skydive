// Disposable Chrome, synthetic facts and a second window. No LLM, file uploads or input posting.
import {chromium} from "playwright-core";
import {execFileSync,spawn} from "node:child_process";
import {once} from "node:events";
import {resolve} from "node:path";
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!/^SKY_/i.test(k)));
execFileSync("cargo",["build","--locked","-p","skydive-computer-use","--example","read-surface"],{env,stdio:"inherit"});
const browser=await chromium.launch({channel:"chrome",headless:false,env,args:["--no-first-run","--force-renderer-accessibility","--disable-background-networking"]});
try {
  const session=await browser.newBrowserCDPSession();
  const {processInfo}=await session.send("SystemInfo.getProcessInfo");
  const pid=processInfo.find(p=>p.type==="browser").id;
  const other=await browser.newPage();
  await other.setContent("<title>Bystander</title><style>body{background:#fc1010}</style><p>DECOY</p>");
  const page=await browser.newPage();
  await page.setContent('<title>Skydive isolated excerpt</title><style>body{background:#20ce58}</style><h1>Test units 314</h1><p>Refunds 17</p><input value="PRIVATE"><input type="password" value="PRIVATE">');
  await page.bringToFront();
  await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
  const child=spawn(resolve("target/debug/examples/read-surface"+(process.platform==="win32"?".exe":"")),[String(pid),...process.argv.slice(2)],{env,stdio:["ignore","pipe","inherit"]});
  let output="",changed=false;
  child.stdout.setEncoding("utf8").on("data",chunk=>{
    output+=chunk;
    if (output.includes("stream_ready")&&!changed) {
      changed=true;
      page.evaluate(()=>{document.querySelector("h1").style.background="navy";}).catch(()=>{});
    }
    process.stdout.write(chunk);
  });
  const [code]=await once(child,"close");
  if(code!==0 || (process.argv.includes("--track") && !output.includes("stream_changed"))) throw Error("Excerpt check did not pass.");
} finally {await browser.close();}

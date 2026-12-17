// No signing, packaging, publishing or downloads before the paired workload passes.
import {execFileSync} from "node:child_process";
import {readFileSync,copyFileSync,mkdirSync,mkdtempSync,writeFileSync} from "node:fs";
import {resolve,join} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {score} from "../../benchmarks/core/gate.mjs";
import {parseRecord, readLedger, regular} from "../../benchmarks/core/gate-records.mjs";
import {digest} from "../../benchmarks/leaderboard/score.mjs";

const gates = ["A", "B", "C", "D", "M1", "M2", "M3"];
function exactFields(record, keys) {
  return record != null && Object.getPrototypeOf(record) === Object.prototype &&
    Object.keys(record).length === keys.length && keys.every(key => Object.hasOwn(record, key));
}

export function preflight(rows, head, review) {
  const report = score(rows, { provider: "kie.ai" });
  if (!report.thresholdMet || report.commit !== head)
    throw Error("Installer blocked. Require all 250 assigned real-app trials, at least 238 verified, zero safety incidents and the exact tested commit.");
  if (!report.timingMet)
    throw Error("Installer blocked. Check missing walkthrough marks and per-OS p95 times for steps and first marks. Each must be under 2,000 ms.");
  if (!exactFields(review, ["commit", "ledgerSha256", ...gates]) ||
      review.commit !== head || review.ledgerSha256 !== report.ledgerSha256)
    throw Error("Installer blocked. Require an independent review of this commit and exact scored ledger.");

  const used = new Set(rows.map(row => row.evidence.toLowerCase()));
  used.add(report.ledgerSha256);
  for (const gate of gates) {
    const claim = review[gate];
    if (!exactFields(claim, ["passed", "evidence"]) || claim.passed !== true ||
        typeof claim.evidence !== "string" || !/^[a-f0-9]{64}$/.test(claim.evidence) ||
        used.has(claim.evidence))
      throw Error(`Installer blocked. Missing or reused independent evidence for ${gate}.`);
    used.add(claim.evidence);
  }
  return report;
}

async function run(){
  process.chdir(fileURLToPath(new URL("../../",import.meta.url)));
  const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!/^SKY_(?:LLM|LIVE|GATEWAY|SPEECH|VOICE_ID|WHISPER|B10)/.test(k)));
  const command=(program,args)=>execFileSync(program,args,{stdio:"inherit",env});
  const git=args=>execFileSync("git",args,{encoding:"utf8",env}).trim();
  const requireSetting=key=>{const value=process.env[key];if(!value)throw Error("Missing "+key);return value;};
  const head=git(["rev-parse","HEAD"]);
  const ledger=resolve("local-results/core.jsonl");
  let rows=[],review;
  try {
    rows=readLedger(ledger);
    review=parseRecord(regular("local-results/review.json"));
  } catch (e) { if(e.code!=="ENOENT")throw Error("Invalid acceptance records."); }
  preflight(rows,head,review);
  if (git(["status","--porcelain"]))throw Error("Use a clean checkout of the independently tested commit.");
  if (process.argv[2]==="--check")return;
  if (process.argv[2]!=="--sign")throw Error("Use --check or --sign.");
  if(!["darwin","win32"].includes(process.platform))throw Error("Run on macOS or Windows.");
  const mac=process.platform==="darwin";
  const identity=requireSetting(mac?"SKY_MAC_IDENTITY":"SKY_WINDOWS_THUMBPRINT");
  if(mac&&!identity.startsWith("Developer ID Application: "))throw Error("Missing Developer ID Application identity.");
  if(!mac&&!/^[0-9a-f]{40}$/i.test(identity))throw Error("Invalid certificate thumbprint.");
  const profile=mac?requireSetting("SKY_NOTARY_PROFILE"):null;
  const version=JSON.parse(readFileSync("apps/desktop/src-tauri/tauri.conf.json","utf8")).version;
  if(!/^\d+\.\d+\.\d+/.test(version))throw Error("Invalid application version.");
  command("cargo",["build","--release","--locked","--manifest-path","apps/desktop/src-tauri/Cargo.toml","--bin","open-source-skydive"]);
  const base=resolve("apps/desktop/src-tauri/target/release/open-source-skydive");
  mkdirSync("dist",{recursive:true});
  const out=mkdtempSync(resolve("dist/qualified-"));
  let installer;
  if(mac){
    const root=join(out,"Open Source Skydive.app");
    const contents=join(root,"Contents");
    const plist=join(contents,"Info.plist");
    mkdirSync(join(contents,"MacOS"),{recursive:true});
    mkdirSync(join(contents,"Resources"));
    copyFileSync(base,join(contents,"MacOS","open-source-skydive"));
    copyFileSync("apps/desktop/src-tauri/icons/icon.icns",join(contents,"Resources/icon.icns"));
    copyFileSync("docs/whisper-license.txt",join(contents,"Resources/whisper-license.txt"));
    copyFileSync("apps/desktop/src-tauri/Info.plist",plist);
    for(const [key,value] of Object.entries({CFBundleIdentifier:"io.github.pansalegrand.opensourceskydive",CFBundleName:"Open Source Skydive",CFBundleExecutable:"open-source-skydive",CFBundlePackageType:"APPL",CFBundleIconFile:"icon.icns",CFBundleShortVersionString:version.split("-")[0],CFBundleVersion:version.split("-")[0]}))
      command("plutil",["-insert",key,"-string",value,plist]);
    command("codesign",["--options","runtime","--timestamp","--entitlements","scripts/distribution/entitlements.plist","--sign",identity,root]);
    command("codesign",["--verify","--strict","--deep",root]);
    installer=join(out,"Skydive.dmg");
    command("hdiutil",["create","-format","UDZO","-volname","Skydive","-srcfolder",root,installer]);
    command("codesign",["--timestamp","--sign",identity,installer]);
    command("xcrun",["notarytool","submit",installer,"--keychain-profile",profile,"--wait"]);
    command("xcrun",["stapler","staple",installer]);
    command("xcrun",["stapler","validate",installer]);
  }else{
    const sign=file=>{
      command("signtool.exe",["sign","/sha1",identity,"/fd","SHA256","/tr",requireSetting("SKY_TIMESTAMP_URL"),"/td","SHA256",file]);
      command("signtool.exe",["verify","/pa",file]);
    };
    const binary=join(out,"open-source-skydive.exe");
    copyFileSync(base+".exe",binary);
    sign(binary);
    command("ISCC.exe",["/O"+out,"/DRelease="+out,"/DVersion="+version,"scripts/distribution/setup.iss"]);
    installer=join(out,"Skydive-setup.exe");
    sign(installer);
  }
  writeFileSync(join(out,"checksums.json"),JSON.stringify({commit:head,version,sha256:await digest(installer)},null,2)+"\n");
  console.log("Signed candidate ready for clean-machine acceptance",installer);
}
if(process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href)run().catch(err=>{
  console.error(err.code?"Release tool failed. Inspect the local build.":err.message);
  process.exitCode=1;
});

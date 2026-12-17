// Run from npm. All child commands are fixed and run without a shell.
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, mkdtempSync } from "node:fs";
import { join } from "node:path";
import { release } from "node:os";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { assessPresentation } from "../presentation/score.mjs";
import { plannerProfile, testBinary } from "./planner.mjs";
import { compare, editor, interactions, javascript, markdown, required, rust, schema, voice, webview, piTransport, typedDiagnostic, sourceWorkflows } from "./results.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
process.chdir(root);
const { values } = parseArgs({ options: {
  tracking: { type: "boolean" }, editor: { type: "boolean" }, browser: { type: "boolean" }, live: { type: "boolean" }, voice: { type: "boolean" }, baseline: { type: "string" },
}});
if ((values.editor || values.tracking) && (process.platform !== "darwin" || process.env.CI))
  throw Error("Foreground testing requires an interactive Mac desktop outside CI.");
const { version } = JSON.parse(readFileSync("package.json"));
const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)));
function execute(cmd, args, extra = {}, timeout = 900_000) {
  const result = spawnSync(cmd, args, {
    cwd: root, env: { ...env, ...extra }, timeout, encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024, windowsHide: true,
  });
  return { code: result.status, output: result.stdout ?? "",
    reason: result.error?.code ?? (result.status === 0 ? null : result.signal ?? "nonzero exit") };
}
function git(...args) {
  const r = execute("git", args);
  if (r.code !== 0) throw Error("Cannot determine Git revision.");
  return r.output.trim();
}
const live = values.live ? plannerProfile() : {};
const profile = ["offline", values.browser && "browser", values.voice && "voice", values.editor && "editor", values.tracking && "tracking", values.live && "live"].filter(Boolean).join("+");
const report = {
  schema, version, commit: git("rev-parse", "HEAD"),
  dirty: Boolean(git("status","--porcelain","--untracked-files=no")),
  platform: process.platform, arch: process.arch, os: release(), node: process.version,
  started: new Date().toISOString(), profile, model: live.SKY_LLM_MODEL ?? null,
  protocol: live.SKY_LLM_PROTOCOL ?? null, complete: false, ok: false, suites: [],
  manual: [
    "Typed and spoken B10 on a disposable Mac profile, including lost receipts",
    "Finder correction, TextEdit resize and Undo, physical takeover and timing",
    "Windows microphone, foreground handoff, native controls and picker",
    "End-to-end browser search, fresh report, Word readback and cancellation",
    "Official OSWorld evaluator in a pinned resettable environment",
  ],
};
const baseline = values.baseline ? JSON.parse(readFileSync(values.baseline)) : null;
if (baseline) {
  compare(report, baseline);
  report.baseline = { version: baseline.version, commit: baseline.commit };
}
const dir = "local-results/releases";
mkdirSync(dir, { recursive: true });
const out = mkdtempSync(join(dir, version + "-" + report.commit.slice(0, 10) + "-" + profile + "-"));
function save() {
  writeFileSync(join(out, "report.json"), JSON.stringify(report, null, 2) + "\n");
  writeFileSync(join(out, "report.md"), markdown(report));
}
console.log("Release report · " + join(out, "report.md"));
save();
function run(id, kind, cmd, args, assess, extra, timeout) {
  const start = performance.now();
  const r = execute(cmd, args, extra, timeout);
  const { ok, ...details } = assess(r.output);
  const status = r.code === 0 && ok ? "pass" : "fail";
  const ms = Math.round(performance.now() - start);
  report.suites.push({id, kind, status, ms, ...details,
    ...(status === "fail" && { reason: r.reason ?? "missing or invalid evidence" })});
  console.log(`${id} · ${status} · ${ms} ms`);
  if (status === "fail") console.error(id, r.reason ?? "missing or invalid evidence", details.missing ?? [], details.failures ?? []);
  save();
  return r;
}

const manifest = ["--manifest-path", "apps/desktop/src-tauri/Cargo.toml"];
run("javascript", "offline", process.execPath, [process.env.npm_execpath,"test"], javascript);
run("core", "offline", "cargo", ["test","--locked"], output => rust(output, required.core));
run("desktop", "offline", "cargo", ["test","--locked", ...manifest], output => rust(output, required.desktop));
run("typed","offline planner with synthetic inputs",process.execPath,
  ["benchmarks/core/typed/run.mjs","--suite","combined"], output=>typedDiagnostic(output, report.commit));
run("webview", "effects disabled", process.execPath, [process.env.npm_execpath,"run","test:desktop"],
  webview);
run("pi", "WebView, loopback Responses", process.execPath, ["benchmarks/pi/run.mjs"], piTransport);
function skip(id, kind, reason) {
  report.suites.push({ id, kind, status: "not run", reason });
}
if (values.browser) {
  // The 68 independent Chrome journeys can take more than two minutes on
  // hosted Intel Macs. Individual interaction timeouts remain unchanged.
  run("interaction", "launcher UI, simulated host", process.execPath,
    ["--test","--test-reporter=tap","benchmarks/interaction/launcher.test.mjs"], interactions, {}, 300_000);
} else skip("interaction", "launcher UI", "requires --browser");
if (values.browser) {
  run("workflows","typed composer, local planner, native Word writer",process.execPath,
    ["benchmarks/core/workflows/run.mjs"],output=>sourceWorkflows(output,report.commit),{},180_000);
} else skip("workflows","typed source and verified files","requires --browser");
for(const panel of [false,true]){
  const id=panel?"presentation_panel":"presentation";
  const description=panel?"Chrome input and interruption, loopback planner":"Pi draft, corrections, verified PPTX";
  if(panel&&!values.browser)skip(id,description,"requires --browser");
  else run(id,description,process.execPath,
    ["benchmarks/presentation/run.mjs",...(panel?["--panel"]:[])],
    output=>assessPresentation(output,report.commit,panel),{},180_000);
}
if (values.voice) {
  run("speech", "synthetic audio", process.execPath, ["scripts/bench-offline-voice.mjs"], voice);
} else skip("speech", "synthetic audio", "opt in on Mac");
if (values.editor) {
  run("editor", "native AppKit, synthetic windows", process.execPath, ["scripts/b10/observe.mjs"], editor, {}, 240_000);
} else skip("editor", "synthetic windows", "requires --editor on Mac");
if (values.tracking) {
  run("tracking", "native report geometry, synthetic rows", process.execPath,
    ["scripts/m1-fixture/track.mjs"], output => ({
      ok: output.trim() === "m1_tracking=matched frames=2 selection_changes=0"
    }));
} else skip("tracking", "synthetic rows", "requires --tracking on Mac");
const probes = ["intent", "correction", "row_tools", "inspect_tool", "conditional_controls", "critical_boundaries", "window_sequence", "vision", "sales_launch", "sales_summary"];
let binary;
if ((values.live || values.browser) && report.suites.every(s => s.status !== "fail")) {
  // Build before introducing any planner credentials. Only the selected test binary gets the profile.
  const built = execute("cargo", ["test","--locked",...manifest,"--no-run","--message-format=json"]);
  binary = testBinary(built);
}
const chrome = "session::copies::tests::browser::";
if (values.browser && binary) {
  const name = chrome + "isolated_chrome_replay";
  run("browser", "isolated Chrome, scripted planner", binary, ["--ignored","--exact",name],
    output => rust(output,[name]), {}, 60_000);
} else skip("browser", "isolated Chrome", values.browser ? "offline or build failure" : "requires --browser");
if (values.browser && binary) {
  const name="session::isolated::tests::isolated_list_tools";
  run("browser_tools","isolated Chrome, real input and readback",binary,["--ignored","--exact",name],
    output=>rust(output,[name]),{},60_000);
} else skip("browser_tools","isolated Chrome","requires --browser and successful build");
if (values.browser && binary) {
  run("pi_report", "Pi + Chrome + Word, local provider",process.execPath, ["benchmarks/browser/demo.mjs"],
    output=>({ok:output.split(/\r?\n/).filter(line=>line==="pi_report=verified requests=4 actions=3 readback=1").length===1}),{},120_000);
} else skip("pi_report","Chrome to Word","requires --browser and successful build");
if (values.browser && values.live) probes.unshift("chrome_recovery");
else skip("chrome_recovery","isolated Chrome, live model","requires --browser --live");
for (const id of probes) {
  const kind = "live model, synthetic input";
  if (!values.live || !binary) {
    skip(id, kind, values.live ? "offline or build failure" : "paid opt-in");
    continue;
  }
  if (id === "chrome_recovery" && report.suites.some(s => s.id === "browser" && s.status !== "pass")) {
    skip(id, kind, "browser unavailable");
    continue;
  }
  const name = id === "chrome_recovery" ? chrome + "live_chrome_recovery" : (id === "sales_summary" ? "session::copies" : "agent") + "::tests::live_" + id;
  const extra = { ...live };
  if (id === "vision") extra.SKY_TEST_JPEG = "data:image/jpeg;base64," +
    readFileSync("benchmarks/fixtures/export.jpg").toString("base64");
  run(id, id === "chrome_recovery" ? "isolated Chrome, live model" : kind, binary, ["--ignored","--exact",name], output => rust(output,[name]), extra, id === "conditional_controls" ? 560_000 : 200_000);
}
if (baseline) report.changes = compare(report, baseline);
const tag = process.env.GITHUB_REF_TYPE === "tag" ? process.env.GITHUB_REF_NAME : undefined;
if (tag && tag !== "v" + version && tag !== version)
  report.suites.push({id:"version",kind:"metadata",status:"fail",reason:"package and tag disagree"});
report.complete = true;
report.ok = report.suites.every(s => s.status !== "fail") &&
  (!(values.live || values.browser) || Boolean(binary)) && !report.changes?.some(c => c.regressed);
save();
if (process.env.GITHUB_STEP_SUMMARY)
  writeFileSync(process.env.GITHUB_STEP_SUMMARY, markdown(report), { flag: "a" });
if (!report.ok) process.exitCode = 1;

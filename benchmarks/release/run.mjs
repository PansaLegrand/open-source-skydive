// Run from npm. All child commands are fixed and run without a shell.
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, mkdtempSync } from "node:fs";
import { join } from "node:path";
import { release } from "node:os";
import { fileURLToPath } from "node:url";
import { parseArgs, parseEnv } from "node:util";
import { compare, javascript, markdown, required, rust, schema, voice } from "./results.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
process.chdir(root);
const { values } = parseArgs({ options: {
  browser: { type: "boolean" }, live: { type: "boolean" }, voice: { type: "boolean" }, baseline: { type: "string" },
}});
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
const live = {};
if (values.live) {
  if (process.env.CI) throw Error("Run paid probes locally.");
  const keys = ["SKY_LLM_PROTOCOL", "SKY_LLM_MODEL", "SKY_LLM_BASE", "SKY_LLM_KEY"];
  const source = keys.some(k => k in process.env) ? process.env : parseEnv(readFileSync(".env.local", "utf8"));
  for (const key of keys) live[key] = source[key];
  if (keys.some(k => !live[k]?.trim()) || !["responses","chat"].includes(live.SKY_LLM_PROTOCOL) ||
      !/^[\w./-]{1,96}$/.test(live.SKY_LLM_MODEL)) throw Error("Supply one complete planner profile.");
}
const profile = ["offline", values.browser && "browser", values.voice && "voice", values.live && "live"].filter(Boolean).join("+");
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
run("webview", "effects disabled", process.execPath, [process.env.npm_execpath,"run","test:desktop"],
  output => ({ok: output.includes("Verified window isolation, dry-run launch routing")}));
function skip(id, kind, reason) {
  report.suites.push({ id, kind, status: "not run", reason });
}
if (values.voice) {
  run("speech", "synthetic audio", process.execPath, ["scripts/bench-offline-voice.mjs"], voice);
} else skip("speech", "synthetic audio", "opt in on Mac");
const probes = ["intent", "correction", "row_tools", "inspect_tool", "conditional_controls", "vision", "sales_launch", "sales_summary"];
let binary;
if ((values.live || values.browser) && report.suites.every(s => s.status !== "fail")) {
  // Build before introducing any planner credentials. Only the selected test binary gets the profile.
  const built = execute("cargo", ["test","--locked",...manifest,"--no-run","--message-format=json"]);
  if (built.code === 0) {
    for (const line of built.output.trim().split("\n")) {
      const event = JSON.parse(line);
      if (event.reason === "compiler-artifact" && event.profile.test &&
          event.target.name === "open-source-skydive" && event.executable) binary = event.executable;
    }
  }
}
const chrome = "session::copies::tests::browser::";
if (values.browser && binary) {
  const name = chrome + "isolated_chrome_replay";
  run("browser", "isolated Chrome, scripted planner", binary, ["--ignored","--exact",name],
    output => rust(output,[name]), {}, 60_000);
} else skip("browser", "isolated Chrome", values.browser ? "offline or build failure" : "requires --browser");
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

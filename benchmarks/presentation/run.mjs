import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { writeFileSync, mkdirSync, mkdtempSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { fileURLToPath } from "node:url";
import { connect } from "./bridge.mjs";
import { exercise } from "./scenario.mjs";
import { pythonCommand } from "../python.mjs";
process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
const {
  values: { live = false, interactive = false, keynote = false, panel = false },
} = parseArgs({
  options: {
    live: { type: "boolean" },
    interactive: { type: "boolean" },
    keynote: { type: "boolean" },
    panel: { type: "boolean" },
  },
});
if (panel && (interactive || live || keynote))
  throw Error("The automated panel replay is offline only.");
if (keynote && (interactive || process.platform !== "darwin" || process.env.CI))
  throw Error("Use --keynote separately on an interactive Mac.");
if (interactive && !live)
  throw Error("Interactive text requires explicit --live access to a Kie planner.");
if (live && process.env.CI) throw Error("Use loopback in CI.");
const clean = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^SKY_/i.test(key)));
const root = "local-results/presentation";
mkdirSync(root, { recursive: true, mode: 0o700 });
const dir = mkdtempSync(join(root, "trial-"));
const ledger = join(dir, "attempts.jsonl");
const journal = (data) =>
  writeFileSync(ledger, JSON.stringify(data) + "\n", { mode: 0o600, flag: "a", flush: true });
const git = (...args) => execFileSync("git", args, { encoding: "utf8", env: clean }).trim();
const report = {
  head: git("rev-parse", "HEAD"),
  modified: !!git("status", "--porcelain", "--untracked-files=no"),
  live,
  interactive,
  keynote,
  panel,
  synthetic: !interactive,
  platform: process.platform,
  complete: false,
};
journal({ event: "run", ...report });
console.log("Presentation trial ·", dir);

const py = pythonCommand(clean);
function verify(name, file, state, ...extra) {
  const result = spawnSync(
    py.bin,
    [...py.prefix, "-IB", "benchmarks/presentation/verify/" + name + ".py", file, ...extra],
    { env: clean, encoding: "utf8", input: JSON.stringify(state), timeout: 30000 },
  );
  assert.equal(result.status, 0, "Independent file check failed");
  return result.stdout.trim();
}
async function save(host, state) {
  const saved = await host.publish(state.revision);
  assert(saved && /^deck-[a-zA-Z0-9]+$/.test(saved.folder) && saved.revision === state.revision);
  if (!interactive) assert(!(await host.publish(state.revision)), "Replayed export succeeded.");
  const file = join(root, saved.folder, "Review.pptx").replaceAll("\\", "/");
  assert.equal(verify("check", file, state), "verified");
  if (interactive) return { file };
  const controls = JSON.parse(verify("controls", file, state));
  assert(controls.ok && controls.count === 17);
  return { file, controls: controls.count };
}
const host = await connect({ live, journal, interactive, keynote });
try {
  if (panel) {
    const { panelTrial } = await import("./panel-trial.mjs");
    Object.assign(report, await panelTrial(host, (state) => save(host, state)), { complete: true });
  } else if (interactive) {
    const { runInteractive } = await import("./interactive/index.mjs");
    await runInteractive(host, (state) => save(host, state), { model: host.model });
    report.complete = true;
  } else {
    const { state, steps } = await exercise(host, journal);
    const { file, controls } = await save(host, state);
    Object.assign(report, {
      steps,
      pages: state.pages.length,
      revision: state.revision,
      file,
      controls,
    });
    console.log("Verified editable presentation ·", file);
    if (keynote) {
      const { nativeTrial } = await import("./native.mjs");
      report.native = await nativeTrial(host, state, journal, dir, verify, file);
    }
    report.complete = true;
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
} finally {
  await host.close();
  const measured = host.calls.filter((c) => Number.isSafeInteger(c.tokens));
  Object.assign(report, {
    model: host.model,
    calls: host.calls.length,
    metered: measured.length,
    tokens: measured.length ? measured.reduce((n, c) => n + c.tokens, 0) : null,
  });
  writeFileSync(join(dir, "report.json"), JSON.stringify(report, null, 2) + "\n", {
    flag: "wx",
    mode: 0o600,
  });
  console.log(JSON.stringify(report));
}

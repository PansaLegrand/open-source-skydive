// Diagnostic only. No real window, document, audio, controller or actuator.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { runDesktopTurn } from "../../../apps/desktop/pi/loop.mjs";
import { plannerProfile, testBinary } from "../../release/planner.mjs";
import { cases, matches } from "./cases.mjs";
import { loopback } from "./loopback.mjs";

process.chdir(fileURLToPath(new URL("../../../", import.meta.url)));
const { values } = parseArgs({ options: { live: { type: "string" } } });
const live = values.live !== undefined;
if (live && (process.env.CI || !/^(?:[1-9]|[1-4]\d|50)$/.test(values.live)))
  throw Error("Supply an explicit local Kie request count from 1 to 50.");
const modes = live ? ["live"] : ["expected", "wrong-id", "unknown-tool", "truncated", "stop"];
const limit = live ? Number(values.live) : cases.length * modes.length;
assert.equal(cases.length, 50);
const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)));
function run(command, args) {
  const r = spawnSync(command, args, {
    env,
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
    stdio: ["ignore", "pipe", "inherit"],
  });
  assert.equal(r.status, 0, "Build or metadata unavailable");
  return r.stdout.trim();
}
const binary = testBinary({
  code: 0,
  output: run("cargo", [
    "test",
    "--locked",
    "--manifest-path",
    "apps/desktop/src-tauri/Cargo.toml",
    "-p",
    "open-source-skydive",
    "--no-run",
    "--message-format=json",
  ]),
});
assert(binary);
const head = run("git", ["rev-parse", "HEAD"]);
const modified = !!run("git", ["status", "--porcelain", "--untracked-files=no"]);
const mock = live ? null : await loopback();
const settings = live ? plannerProfile() : mock.settings;
if (live) {
  const origin = new URL(settings.SKY_LLM_BASE);
  assert(
    settings.SKY_LLM_PROTOCOL === "responses" &&
      origin.protocol === "https:" &&
      /(^|\.)kie\.ai$/.test(origin.hostname),
    "Only approved Kie Responses profiles are eligible.",
  );
}
async function probe(batch) {
  const worker = spawn(
    binary,
    ["--ignored", "--exact", "agent::typed::first_decisions", "--nocapture"],
    {
      stdio: ["pipe", "pipe", "ignore"],
      env: {
        ...env,
        ...settings,
        SKY_TYPED_MODE: live ? "live" : "offline",
        SKY_TYPED_LIMIT: String(batch.length * modes.length),
      },
      timeout: live ? batch.length * 50000 + 10000 : 90000,
    },
  );
  const ended = once(worker, "close");
  const read = createInterface({ input: worker.stdout, crlfDelay: Infinity })[Symbol.asyncIterator]();
  worker.stdin.on("error", () => {}); // a dropped child is reported as missing output
  async function infer(f, menu) {
    const input = { os: f.os, task: f.text, elements: f.elements, window: f.window, menu };
    worker.stdin.write(JSON.stringify(input) + "\n");
    for (;;) {
      const line = await read.next();
      assert(!line.done, "Planner probe exited before a receipt");
      if (line.value.startsWith("TYPED ")) return JSON.parse(line.value.slice(6));
    }
  }
  async function turn(f, mode) {
    const controller = new AbortController();
    mock?.begin(f, mode, controller);
    let plan,
      finished = false,
      calls = 0;
    const start = performance.now();
    try {
      await runDesktopTurn(
        { task: f.text, canStep: false, canInspect: false },
        async (request) => {
          if (request.op === "infer") {
            assert.equal(++calls, 1);
            plan = await infer(f, request.menu);
            if (!plan) throw Error("Refused proposal");
            return { kind: "proposed", decision: plan.kind };
          }
          if (request.op !== "finish" || !plan || request.decision !== plan.kind)
            throw Error("Unexpected follow-up");
          finished = true;
        },
        controller.signal,
      );
    } catch (error) {
      // A failed tool or an interrupted Pi turn must not finish. Worker
      // crashes and test protocol errors must still fail the entire diagnostic.
      if (plan === undefined || error instanceof assert.AssertionError || finished) throw error;
    }
    mock?.check();
    const ok =
      mode === "stop"
        ? controller.signal.aborted && !finished && matches(f.expected, plan)
        : mode === "expected" || mode === "live"
          ? finished && matches(f.expected, plan)
          : !finished && plan === null;
    const failure = ok
      ? undefined
      : !plan
        ? "no_decision"
        : !finished
          ? "incomplete_turn"
          : plan.kind !== f.expected.kind
            ? "decision_kind"
            : plan.kind === "window_action" && (plan.tool.app ?? null) !== (f.expected.tool.app ?? null)
              ? "target_app"
              : plan.kind === "create_document" && plan.app !== f.expected.app
                ? "target_app"
                : "arguments";
    return {
      task: f.task,
      platform: f.os,
      mode,
      ok,
      failure,
      decision: plan?.kind ?? "none",
      expected: f.expected.kind,
      finished,
      ms: Math.round(performance.now() - start),
    };
  }
  const rows = [];
  try {
    for (const f of batch) {
      for (const mode of modes) {
        const row = await turn(f, mode);
        rows.push(row);
        if (live || !row.ok) console.log(JSON.stringify(row));
      }
    }
    worker.stdin.end();
    assert.equal((await ended)[0], 0, "Probe failed");
  } finally {
    if (worker.exitCode == null) worker.kill();
  }
  return rows;
}
// Disjoint partitions share one total budget. A failed request is never retried.
const ordered = [...cases.slice(10, 30), ...cases.slice(0, 10), ...cases.slice(30)].slice(0, limit);
const concurrency = live ? Math.min(limit, 3) : 1;
const batches = Array.from({ length: concurrency }, (_, n) =>
  ordered.filter((_, i) => i % concurrency === n),
);
let rows;
try {
  rows = (await Promise.all(batches.map(probe))).flat();
} finally {
  mock?.close();
}
assert.equal(rows.length, limit);
const times = rows.map((r) => r.ms).sort((a, b) => a - b);
const summary = {
  fixtureVersion: 2,
  p50Ms: times[Math.ceil(limit * 0.5) - 1],
  p95Ms: times[Math.ceil(limit * 0.95) - 1],
  input: "typed",
  surface: "synthetic",
  phase: "first decision",
  live,
  head,
  modified,
  concurrency,
  model: settings.SKY_LLM_MODEL,
  attempts: rows.length,
  matched: rows.filter((r) => r.ok).length,
  checks: Object.fromEntries(
    modes.map((mode) => [mode, rows.filter((r) => r.mode === mode && r.ok).length]),
  ),
};
mkdirSync("local-results/typed", { recursive: true, mode: 0o700 });
const path = join(mkdtempSync("local-results/typed/probe-"), "report.json");
writeFileSync(path, JSON.stringify({ ...summary, rows }, null, 2) + "\n", { flag: "wx", mode: 0o600 });
console.log(JSON.stringify(summary), path);
if (summary.matched !== limit) process.exitCode = 1;

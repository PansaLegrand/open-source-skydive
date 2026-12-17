// Diagnostic only. No real window, document, audio, controller or actuator.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { runDesktopTurn } from "../../../apps/desktop/pi/loop.mjs";
import { plannerProfile, testBinary } from "../../release/planner.mjs";
import { cases, corrections, matches } from "./cases.mjs";
import { schedule } from "./series.mjs";
import { openRecords } from "./records.mjs";
import { loopback } from "./loopback.mjs";

process.chdir(fileURLToPath(new URL("../../../", import.meta.url)));
const { values } = parseArgs({
  options: {
    live: { type: "string" },
    suite: { type: "string", default: "core" },
    model: { type: "string" },
    effort: { type: "string" },
  },
});
const core = [...cases.slice(10, 30), ...cases.slice(0, 10), ...cases.slice(30)];
const suites = new Map([
  ["core", core],
  ["corrections", corrections],
  ["combined", [...core, ...corrections]],
]);
const suite = suites.get(values.suite);
if (!suite) throw Error("Choose core, corrections or combined.");
const scheduleRun = schedule(values, suite);
const { live, count, concurrency } = scheduleRun;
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
  if (values.model) settings.SKY_LLM_MODEL = values.model;
  if (values.effort) settings.SKY_TYPED_EFFORT = values.effort;
  let origin;
  try {
    origin = new URL(settings.SKY_LLM_BASE);
  } catch {
    throw Error("Invalid planner profile.");
  }
  assert(
    settings.SKY_LLM_PROTOCOL === "responses" &&
      origin.protocol === "https:" &&
      /(^|\.)kie\.ai$/.test(origin.hostname),
    "Only approved Kie Responses profiles are eligible.",
  );
}
const effort = values.effort ?? (settings.SKY_LLM_MODEL.startsWith("gpt-6") ? "low" : "default");
const records = openRecords({
  suite: values.suite, effort, live, count, head, modified, concurrency, model: settings.SKY_LLM_MODEL,
});
const children = new Set();
let stopped = false;
function stop() {
  stopped = true;
  for (const child of children) child.kill();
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
      },
    },
  );
  children.add(worker);
  const ended = once(worker, "close");
  const read = createInterface({ input: worker.stdout, crlfDelay: Infinity })[Symbol.asyncIterator]();
  worker.stdin.on("error", () => {}); // a dropped child is reported as missing output
  async function infer(f, menu) {
    const input = {
      os: f.os,
      task: f.text,
      elements: f.elements,
      window: f.window,
      history: f.history ?? [],
      menu,
    };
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
    let receipt,
      plan,
      finished = false,
      calls = 0;
    const start = performance.now();
    try {
      await runDesktopTurn(
        { task: f.text, canStep: false, canInspect: false },
        async (request) => {
          if (request.op === "infer") {
            assert.equal(++calls, 1);
            const timer = setTimeout(() => worker.kill(), live ? 60000 : 10000);
            try {
              receipt = await infer(f, request.menu);
              plan = receipt.plan;
            } finally {
              clearTimeout(timer);
            }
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
        ? (receipt.failure ?? "no_decision")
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
      ok,
      failure,
      status: receipt.status,
      tokens: receipt.tokens,
      heartbeats: receipt.heartbeats,
      decision: plan?.kind ?? "none",
      finished,
      ms: Math.round(performance.now() - start),
    };
  }
  try {
    for (const { fixture: f, sample } of batch) {
      for (const mode of records.modes) {
        if (stopped) return;
        const finish = records.start(sample, mode, f);
        const row = finish(await turn(f, mode));
        if ((live || !row.ok) && !process.stdout.write(JSON.stringify(row) + "\n"))
          await once(process.stdout, "drain");
      }
    }
    worker.stdin.end();
    assert.equal((await ended)[0], 0, "Probe failed");
  } finally {
    children.delete(worker);
    if (worker.exitCode == null) worker.kill();
  }
}
process.once("SIGINT", stop);
process.once("SIGTERM", stop);
let complete = false;
try {
  const workers = Array.from({ length: concurrency }, (_, i) =>
    probe(scheduleRun.worker(i)).catch(() => {
      stop();
      throw Error("Typed diagnostic worker stopped.");
    }),
  );
  const results = await Promise.allSettled(workers);
  complete = !stopped && results.every(result => result.status === "fulfilled");
} finally {
  process.off("SIGINT", stop);
  process.off("SIGTERM", stop);
  mock?.close();
  const summary = records.close(complete);
  console.log(JSON.stringify(summary), records.path);
  if (!summary.complete) {
    console.error("Typed run incomplete. Inspect pending starts and outcomes before any new run.");
    process.exitCode = 2;
  } else if (summary.matched !== summary.requested) process.exitCode = 1;
}

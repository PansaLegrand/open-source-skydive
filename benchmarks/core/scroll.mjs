// Paid, synthetic, text-only diagnostic. The real Pi loop owns iteration,
// the native test worker owns validation, fake effects and receipt checks.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { runDesktopTurn } from "../../apps/desktop/pi/loop.mjs";
import { plannerProfile } from "../release/planner.mjs";
import { build } from "./workflows/bridge.mjs";

process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
const {
  values: { live },
} = parseArgs({ options: { live: { type: "boolean" } } });
if (!live || process.env.CI)
  throw Error("Use --live locally to run the hosted synthetic test.");
const settings = plannerProfile();
let approved = false;
try {
  const url = new URL(settings.SKY_LLM_BASE);
  approved = url.protocol === "https:" && /(^|\.)kie\.ai$/i.test(url.hostname);
} catch {}
assert(
  approved && settings.SKY_LLM_PROTOCOL === "responses",
  "Choose Kie Responses.",
);
const binary = build();
const clean = Object.fromEntries(
  Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)),
);
const head = execFileSync("git", ["rev-parse", "HEAD"], {
  encoding: "utf8",
  env: clean,
}).trim();
const modified = !!execFileSync("git", ["status", "--porcelain"], {
  encoding: "utf8",
  env: clean,
}).trim();
mkdirSync("local-results/scroll", { recursive: true, mode: 0o700 });
const dir = mkdtempSync("local-results/scroll/probe-");
const record = (event) =>
  writeFileSync(join(dir, "attempts.jsonl"), JSON.stringify(event) + "\n", {
    mode: 0o600,
    flag: "a",
    flush: true,
  });
const task =
  "Scroll down through this file list until you see the exact file Cedar minutes.txt, then select it. If you reach the end without it, leave all files unselected and tell me.";
const fixtures = [
  ["near", 2],
  ["far", 5],
  ["absent", 3],
];
const run = {
  head,
  modified,
  synthetic: true,
  model: settings.SKY_LLM_MODEL,
  requested: fixtures.length,
};
record({ event: "run", ...run });
console.log("Synthetic scroll trial · " + dir);
async function probe([name, distance]) {
  const worker = spawn(
    binary,
    [
      "--ignored",
      "--exact",
      "session::assist::typed_replay::scroll::live::viewport",
      "--nocapture",
    ],
    {
      stdio: ["pipe", "pipe", "ignore"],
      env: {
        ...clean,
        ...settings,
        SKY_TYPED_MODE: "live",
        SKY_SCROLL_CASE: name,
        SKY_SCROLL_TASK: task,
      },
    },
  );
  const reader = createInterface({ input: worker.stdout, crlfDelay: Infinity })[
    Symbol.asyncIterator
  ]();
  worker.stdin.on("error", () => {});
  const ended = once(worker, "close");
  let terminal,
    receipt,
    failure,
    earlySelection = false,
    calls = 0,
    received = 0;
  const controller = new AbortController();
  try {
    await runDesktopTurn(
      { task, canInspect: false, canStep: true },
      async (call) => {
        if (call.op === "infer") {
          calls++;
          record({ event: "start", name, calls });
          assert(!call.checks.length);
        }
        const timer = setTimeout(() => worker.kill(), 60000);
        try {
          const payload =
            call.op === "infer"
              ? { op: call.op, menu: call.menu, after: call.after }
              : call;
          worker.stdin.write(JSON.stringify(payload) + "\n");
          for (;;) {
            const line = await reader.next();
            assert(!line.done);
            if (!line.value.startsWith("SCROLL ")) continue;
            receipt = JSON.parse(line.value.slice(7));
            if (call.op === "infer") received++;
            record({ event: call.op, name, calls, ...receipt });
            if (receipt.failure) {
              failure = receipt.failure;
              throw Error("Rejected trial");
            }
            if (receipt.selection === "wrong") earlySelection = true;
            if (call.op === "finish") terminal = call.decision;
            return receipt.reply;
          }
        } finally {
          clearTimeout(timer);
        }
      },
      controller.signal,
    );
  } catch {
    failure ??= "interrupted";
  } finally {
    worker.stdin.end();
    if ((await ended)[0] !== 0) failure ??= "worker_exit";
  }
  const { page, selection, issued } = receipt ?? {};
  if (earlySelection || selection === "wrong") failure = "wrong_selection";
  if (!failure) {
    if (name === "absent") {
      if (selection !== "none") failure = "unexpected_selection";
      else if (page !== 10 || issued !== distance)
        failure = "stopped_before_end";
      else if (terminal !== "answer") failure = "missing_conclusion";
    } else if (
      selection !== "target" ||
      issued !== distance + 1 ||
      page !== distance
    ) {
      failure =
        terminal === "window_action"
          ? "premature_terminal_action"
          : "incomplete_" + terminal;
    }
  }
  const outcome = {
    name,
    calls,
    received,
    issued,
    page,
    selection,
    terminal,
    failure: failure ?? null,
    passed: !failure,
  };
  record({ event: "outcome", ...outcome });
  console.log(JSON.stringify(outcome));
  return outcome;
}
const rows = await Promise.all(fixtures.map(probe));
const summary = {
  ...run,
  passed: rows.filter((x) => x.passed).length,
  calls: rows.reduce((s, r) => s + r.calls, 0),
  rows,
};
writeFileSync(
  join(dir, "summary.json"),
  JSON.stringify(summary, null, 2) + "\n",
  { flag: "wx", mode: 0o600 },
);
console.log(JSON.stringify(summary));
if (summary.passed !== summary.requested) process.exitCode = 1;

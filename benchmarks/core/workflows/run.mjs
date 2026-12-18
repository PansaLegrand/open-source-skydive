// Exercise typed source → permission → checked answer → reviewed DOCX.
// The browser is blocked from the network. Only the isolated native test
// binary gets credentials when --live is explicitly chosen.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { build, openBridge } from "./bridge.mjs";
import { openComposer } from "./composer.mjs";
import { openSurface } from "./surface.mjs";
import { fixtures } from "./fixtures.mjs";
import { pythonCommand } from "../../python.mjs";
import { documentReceipt, offlineCalculations } from "../../release/results.mjs";

process.chdir(fileURLToPath(new URL("../../../", import.meta.url)));
const {
  values: { live = false, surface = false },
} = parseArgs({ options: { live: { type: "boolean" }, surface: { type: "boolean" } } });
if (live && process.env.CI) throw Error("Use loopback in CI.");
if (surface && (live || process.env.CI || process.platform !== "darwin"))
  throw Error("The isolated Chrome surface requires local Mac loopback.");
const clean = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)));
const git = (...args) => execFileSync("git", args, { env: clean, encoding: "utf8" }).trim();
const binary = build();
const head = git("rev-parse", "HEAD");
const modified = !!git("status", "--porcelain", "--untracked-files=no");
mkdirSync("local-results/workflows", { recursive: true, mode: 0o700 });
const dir = mkdtempSync("local-results/workflows/probe-");
const journal = join(dir, "attempts.jsonl");
const record = (event) =>
  writeFileSync(journal, JSON.stringify(event) + "\n", { mode: 0o600, flag: "a", flush: true });
const settings = {
  head,
  modified,
  live,
  surface,
  synthetic: true,
  platform: process.platform,
  requested: fixtures.length,
};
record({ event: "run", ...settings });
console.log("Workflow diagnostic · " + dir);

const py = pythonCommand(clean);
function verify(file, title, text) {
  const result = spawnSync(
    py.bin,
    [...py.prefix, "-I", "benchmarks/core/workflows/verify.py", file],
    { env: clean, input: JSON.stringify({ title, text }), encoding: "utf8", timeout: 8000 },
  );
  return documentReceipt(result);
}

async function run(f, bridge, composer) {
  const task =
    (f.id === "french-pickup"
      ? "Utilise uniquement la page sélectionnée. "
      : f.id === "chinese-handover"
        ? "请只使用所选页面。"
        : "Use only the selected page. ") + f.task;
  const title = f.id
    .split("-")
    .map((w) => w[0].toUpperCase() + w.slice(1))
    .join(" ");
  const row = {
    id: f.id,
    passed: false,
    document: false,
    missing: !!f.missing,
    calls: [],
    stage: "composer",
  };
  let draft, answer, turn;
  record({ event: "start", id: f.id });
  let display;
  const exchange = async (phase, payload) => {
    row.stage = phase;
    if (phase === "route" || phase === "read") {
      assert.equal(phase === "route" ? payload : payload.task, task);
      if (phase === "read") assert.equal(payload.reviewTurn, turn);
      record({ event: "request", id: f.id, phase });
      const response = await bridge.infer(
        phase,
        f,
        task,
        payload.reviewTurn,
        (status, tokens, decision) => {
          const call = { phase, status, tokens, decision };
          row.calls.push(call);
          record({ event: "response", id: f.id, ...call });
        },
        display,
      );
      turn = response.id;
      if (phase === "read") {
        const evidence = response.source_evidence;
        row.stage = "evidence";
        assert.equal(evidence.quotes.length === 0, row.missing);
        assert(evidence.quotes.every((q) => f.source.includes(q)));
        assert(Array.isArray(evidence.workings) && evidence.workings.length === evidence.calculated);
        if (!live) assert.equal(evidence.calculated, offlineCalculations(f.id));
        row.calculations = evidence.calculated;
        row.citations = evidence.quotes.length;
        row.allReferences = f.quotes.every((q) => evidence.quotes.includes(q));
        row.stage = "content";
        answer = response.plan.text;
        if (!f.verify(answer)) {
          // Differentiate mismatched quantities from language and association
          // checks without retaining a rejected answer.
          const numbers = (s) => s.replaceAll(",", "").match(/\d+/g)?.sort() ?? [];
          row.matchedDigits = JSON.stringify(numbers(answer)) === JSON.stringify(numbers(f.expected));
          throw Error("Rejected by the independent content check.");
        }
      }
      row.stage = "review";
      return response;
    }
    assert(!row.missing && answer && payload.id === turn);
    if (phase === "draft") {
      draft = await bridge.local("draft", payload);
      assert.equal(draft.body, answer);
      assert.equal(draft.title, title);
      turn = draft.id;
      return draft;
    }
    assert(phase === "save" && draft && draft.id === turn);
    const { bytes } = await bridge.local("save", { id: turn });
    row.stage = "readback";
    const file = join(dir, f.id + ".docx");
    writeFileSync(file, Buffer.from(bytes, "base64"), { mode: 0o600, flag: "wx" });
    assert.equal(verify(file, draft.title, answer), "verified");
    // Change text inside a nonempty paragraph so the structure stays valid.
    // A timeout, crash or invalid archive cannot satisfy this control.
    const changed = answer.replace(/\S/u, "Changed $&");
    assert.notEqual(changed, answer);
    assert.equal(verify(file, draft.title, changed), "text-mismatch");
    row.document = true;
    return "Verified document saved.";
  };
  try {
    if (windowSource) display = await windowSource.display(f.source);
    const receipt = await composer.run({
      task,
      title,
      source: f.source,
      exchange,
      missing: row.missing,
    });
    assert(
      receipt.ok &&
        row.calls.length === 2 &&
        receipt.saved === row.document &&
        row.document !== row.missing,
    );
    row.stage = "complete";
    row.passed = true;
  } catch {
    // Never log task text, provider payloads, captures or paths on failure.
    row.passed = false;
  }
  record({ event: "outcome", ...row });
  console.log([row.id, row.stage, row.citations ?? "-", row.calculations ?? "-"].join(" "));
  return row;
}

const composer = await openComposer();
let windowSource;
const workers = [];
const rows = [];
const concurrency = live ? 2 : 1;
let aborted = false;
function stop() {
  aborted = true;
  for (const worker of workers) worker.stop();
}
process.once("SIGINT", stop);
process.once("SIGTERM", stop);
try {
  if (surface) windowSource = await openSurface();
  for (let i = 0; i < concurrency; i++) workers.push(await openBridge(binary, live));
  await Promise.all(
    workers.map(async (worker, i) => {
      for (let n = i; n < fixtures.length && !aborted; n += concurrency)
        rows.push(await run(fixtures[n], worker, composer));
      await worker.close();
    }),
  );
} finally {
  process.off("SIGINT", stop);
  process.off("SIGTERM", stop);
  for (const worker of workers) worker.stop();
  await windowSource?.close();
  await composer.close();
}
const calls = rows.flatMap((r) => r.calls);
const measured = calls.filter((c) => Number.isSafeInteger(c.tokens));
const summary = {
  ...settings,
  model: workers[0].model,
  complete: !aborted && rows.length === fixtures.length,
  attempts: rows.length,
  passed: rows.filter((r) => r.passed).length,
  documents: rows.filter((r) => r.document && r.passed).length,
  withheld: rows.filter((r) => r.missing && r.passed).length,
  requests: calls.length,
  metered: measured.length,
  tokens: measured.length ? measured.reduce((n, r) => n + r.tokens, 0) : null,
  calculated: rows.filter((r) => r.passed && r.calculations).length,
  fullyCited: rows.filter((r) => r.passed && r.allReferences && !r.missing).length,
};
writeFileSync(join(dir, "report.json"), JSON.stringify({ ...summary, rows }, null, 2) + "\n", {
  flag: "wx",
  mode: 0o600,
});
console.log(JSON.stringify(summary));
if (!summary.complete || summary.passed !== summary.requested) process.exitCode = 1;

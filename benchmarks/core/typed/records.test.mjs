import assert from "node:assert/strict";
import test from "node:test";
import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { cases } from "./cases.mjs";
import { openRecords } from "./records.mjs";

// Test the file writer in isolation. No worker or transport is started.
function fixture(t, count, live = true) {
  const root = mkdtempSync(join(tmpdir(), "typed-records-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const records = openRecords({
    suite: "core", effort: "low", live, count, head: "a".repeat(40), modified: false,
    concurrency: live ? Math.min(count, 3) : 1, model: "test",
    key: "private-key", url: "https://private.invalid",
  }, root);
  const log = join(dirname(records.path), "attempts.jsonl");
  const summary = () => JSON.parse(readFileSync(records.path, "utf8"));
  const events = () => readFileSync(log, "utf8").trim().split("\n").filter(Boolean).map(JSON.parse);
  return { ...records, summary, events, log };
}
const good = {
  ok: true, finished: true, status: 200, heartbeats: 1, tokens: null,
  decision: "guide_element", ms: 1,
};

test("starts and outcomes survive before summary finalization and preserve no private payload", t => {
  const run = fixture(t, Number.MAX_SAFE_INTEGER);
  assert.equal(run.summary().complete, false);
  assert.deepEqual(run.events(), []);
  const done = run.start(1, "live", { ...cases[0], text: "private-request" });
  assert.deepEqual(run.events().map(e => e.event), ["start"]);
  run.start(2, "live", cases[1]);
  done({ ...good, plan: { text: "private-response" }, key: "private-key" });
  assert.deepEqual(run.events().map(e => [e.sample, e.event]),
    [[1, "start"], [2, "start"], [1, "outcome"]]);
  assert.equal(run.summary().complete, false);
  const summary = run.close(false);
  assert.deepEqual(run.summary(), summary);
  assert.equal(summary.complete, false);
  assert.equal(summary.started, 2);
  assert.equal(summary.attempts, 1);
  assert.equal(summary.pending, 1);
  assert.equal(summary.reportedTokens, null);
  for (const path of [run.path, run.log]) {
    assert.doesNotMatch(readFileSync(path, "utf8"), /private|https?:|request":|plan":|content":/);
    if (process.platform !== "win32") assert.equal(statSync(path).mode & 0o077, 0);
  }
});

test("concurrent lanes can finish out of order but never overwrite, skip or replay", t => {
  const run = fixture(t, 4);
  assert.throws(() => run.start(4, "live", cases[3]));
  const first = run.start(1, "live", cases[0]);
  const second = run.start(2, "live", cases[1]);
  assert.throws(() => run.start(4, "live", cases[3]));
  second(good);
  first(good);
  const fourth = run.start(4, "live", cases[3]);
  assert.throws(() => first(good));
  assert.throws(() => run.start(1, "live", cases[0]));
  fourth(good);
  assert.equal(run.close(true).complete, false);
  assert.throws(() => run.start(3, "live", cases[2]));
  assert.throws(() => run.close(true));
});

test("a worker failure cannot promote a full number of receipts, or store diagnostic prose", t => {
  const run = fixture(t, 1);
  const done = run.start(1, "live", cases[0]);
  for (const patch of [{ failure: "private" }, { decision: "sensitive" },
    { tokens: -1 }, { status: "200" }, { ms: 2.5 }, { finished: 1 }]) {
    assert.throws(() => done({ ...good, ...patch }));
  }
  done(good);
  assert.equal(run.events().length, 2);
  assert.equal(run.close(false).complete, false);
});

test("exact nearest ranks count repeats, zeros and failures while metering stays separate", t => {
  const run = fixture(t, 20);
  for (let i = 0; i < 20; i++) {
    const result = { ...good, ms: [990, 250][i] ?? (i < 10 ? 10 : 0) };
    if (i === 0) Object.assign(result, { ok:false, failure:"no_decision", finished:false, decision:"none" });
    if (i % 2 === 0) result.tokens = i;
    run.start(i + 1, "live", cases[i])(result);
  }
  const summary = run.close(true);
  assert.deepEqual(run.summary(), summary);
  assert.equal(summary.complete, true);
  assert.equal(summary.matched, 19);
  assert.deepEqual(summary.checks, { live: 19 });
  assert.equal(summary.metered, 10);
  assert.equal(summary.reportedTokens, 90);
  assert.equal(summary.p50Ms, 0);
  assert.equal(summary.p95Ms, 250);
  assert(!("rows" in summary));
});

test("offline controls have distinct identities and incomplete runs have no invented timings", t => {
  const run = fixture(t, 1, false);
  for (const mode of run.modes) run.start(1, mode, cases[0])(good);
  assert.equal(run.close(true).complete, true);
  assert.equal(new Set(run.events().map(e => e.mode)).size, 5);
  const empty = fixture(t, 1).close(false);
  assert.equal(empty.p50Ms, null);
  assert.equal(empty.p95Ms, null);
  assert.equal(empty.complete, false);
});

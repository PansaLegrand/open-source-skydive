// Private diagnostics, never observer evidence. Flush the intent before
// starting work so even a killed worker leaves an unresolved attempt.
import {
  closeSync, fsyncSync, mkdirSync, mkdtempSync, openSync, readFileSync,
  renameSync, writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { cases, corrections } from "./cases.mjs";

const catalog = JSON.parse(readFileSync(new URL("../../../apps/desktop/pi/catalog.json", import.meta.url)));
const decisions = new Set(["none", ...Object.keys(catalog.definitions)]);
const tasks = new Set([...cases, ...corrections].map(f => f.task));
const failures = new Set([
  "incomplete_stream", "before_response", "http", "invalid_result",
  "no_decision", "incomplete_turn", "decision_kind", "target_app", "arguments",
]);
const countable = n => Number.isSafeInteger(n) && n >= 0;
function requireValid(condition) {
  if (!condition) throw Error("Invalid typed diagnostic record or sequence.");
}

function percentiles(frequencies, n) {
  const bins = [...frequencies.keys()].sort((a, b) => a - b);
  function rank(percent) {
    // Keep nearest ranks exact even for counts near the safe-integer limit.
    let left = Number((BigInt(n) * BigInt(percent) + 99n) / 100n);
    for (const ms of bins) {
      left -= frequencies.get(ms);
      if (left <= 0) return ms;
    }
    return null;
  }
  return { p50Ms: rank(50), p95Ms: rank(95) };
}

function outcome({ ok, finished, failure, decision, ms, status, tokens, heartbeats }) {
  requireValid(typeof ok === "boolean" && typeof finished === "boolean" &&
    (ok ? failure === undefined : failures.has(failure)) && decisions.has(decision) &&
    countable(ms) && countable(heartbeats) && (tokens === null || countable(tokens)) &&
    (status === null || (Number.isInteger(status) && status >= 100 && status <= 599)));
  return { ok, finished, failure, decision, ms, status, tokens, heartbeats };
}

export function openRecords(
  { suite, effort, live, count, head, modified, concurrency, model },
  root = "local-results/typed",
) {
  const modes = live ? ["live"] : ["expected", "wrong-id", "unknown-tool", "truncated", "stop"];
  const requested = count * modes.length;
  requireValid(typeof live === "boolean" && typeof modified === "boolean" &&
    typeof head === "string" && /^[a-f0-9]{40}$/.test(head) &&
    typeof model === "string" && /^[\w.-]+(?:\/[\w.-]+)*$/.test(model) && model.length <= 96 &&
    ["core", "corrections", "combined"].includes(suite) &&
    ["default", "low", "minimal"].includes(effort) &&
    countable(count) && count > 0 && countable(requested) &&
    concurrency === (live ? Math.min(3, count) : 1));
  const metadata = {
    formatVersion: 2, fixtureVersion: 4, events: "attempts.jsonl", suite, effort, requested,
    input: "typed", surface: "synthetic", phase: "first decision",
    live, head, modified, concurrency, model,
  };
  mkdirSync(root, { recursive: true, mode: 0o700 });
  const dir = mkdtempSync(join(root, "probe-"));
  const path = join(dir, "report.json");
  function report(summary) {
    const temp = path + ".tmp";
    writeFileSync(temp, JSON.stringify(summary, null, 2) + "\n", { flag: "wx", mode: 0o600, flush: true });
    renameSync(temp, path);
  }
  report({ ...metadata, complete: false });
  const fd = openSync(join(dir, metadata.events), "wx", 0o600);
  function append(event) {
    writeFileSync(fd, JSON.stringify(event) + "\n");
    fsyncSync(fd);
  }

  // A lane has at most one unresolved attempt. Keep no per-sample history.
  const lanes = Array.from({ length: concurrency }, (_, i) => ({ next: i + 1, index: 0 }));
  const frequencies = new Map();
  const checks = Object.fromEntries(modes.map(mode => [mode, 0]));
  let closed = false, started = 0, attempts = 0, matched = 0, metered = 0, total = 0;

  function start(sample, mode, { task, os: platform, expected }) {
    requireValid(!closed && countable(sample) && sample >= 1 && sample <= count &&
      tasks.has(task) && ["macos", "windows"].includes(platform) &&
      decisions.has(expected.kind) && expected.kind !== "none");
    const lane = lanes[(sample - 1) % concurrency];
    requireValid(!lane.pending && lane.next === sample && modes[lane.index] === mode);
    const identity = { sample, mode, task, platform, expected: expected.kind };
    append({ event: "start", ...identity });
    lane.pending = identity;
    started++;
    return raw => {
      requireValid(!closed && lane.pending === identity);
      const row = { ...identity, ...outcome(raw) };
      append({ event: "outcome", ...row });
      attempts++;
      frequencies.set(row.ms, (frequencies.get(row.ms) ?? 0) + 1);
      if (row.tokens !== null) {
        metered++;
        total += row.tokens;
      }
      if (row.ok) {
        checks[mode]++;
        matched++;
      }
      lane.pending = null;
      if (++lane.index === modes.length) {
        lane.index = 0;
        lane.next += concurrency;
      }
      return row;
    };
  }
  function close(completed) {
    requireValid(!closed);
    closed = true;
    closeSync(fd);
    const summary = {
      ...metadata, complete: completed === true && requested === attempts && started === attempts,
      started, pending: started - attempts, attempts, matched, checks, metered,
      reportedTokens: metered && Number.isSafeInteger(total) ? total : null,
      ...percentiles(frequencies, attempts),
    };
    report(summary);
    return summary;
  }
  return { path, modes, start, close };
}

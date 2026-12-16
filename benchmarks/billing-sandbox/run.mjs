// node benchmarks/billing-sandbox/run.mjs [--pdfkit]
// No path, account, endpoint, document contents or live services are accepted.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { request } from "./worker.mjs";
import fixture from "./valid.json" with { type: "json" };

const worker = fileURLToPath(new URL("./worker.mjs", import.meta.url));

export function sandbox(test, batch = fixture) {
  request(batch); // Check the fixed evidence before anything is persisted.
  const dir = mkdtempSync(join(tmpdir(), "skydive-b09-"));
  const read = (name) => readFileSync(join(dir, name), "utf8");
  const write = (name, value) =>
    writeFileSync(join(dir, name), JSON.stringify(value));
  try {
    write("evidence.json", batch);
    write("service.json", {
      available: true,
      definitive: false,
      account: "org-A",
      receipts: [],
      reissued: [],
    });
    return test({
      run(stage) {
        const child = spawnSync(process.execPath, [worker, stage], {
          cwd: dir,
          encoding: "utf8",
          timeout: 10_000,
          env: { SystemRoot: process.env.SystemRoot },
        });
        if (child.error) throw child.error;
        assert.equal(
          child.status,
          { before: 86, after: 87 }[stage] ?? 0,
          child.stderr,
        );
        return child.stdout.trim();
      },
      task: () => JSON.parse(read("task.json")),
      note: () => read("progress.md"),
      service: () => JSON.parse(read("service.json")),
      calendar: () => JSON.parse(read("calendar.json")),
      setService: (value) => write("service.json", value),
      setCalendar: (value) => write("calendar.json", value),
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

export function restart(stage, batch = fixture) {
  assert.ok(["before", "after"].includes(stage));
  return sandbox((s) => {
    s.run(stage);
    assert.equal(s.task().stage, "unknown");
    assert.equal(s.service().receipts.length, stage === "before" ? 0 : 1);
    const snapshot = s.service();
    s.setService({ ...snapshot, available: false });
    assert.equal(s.run("recover"), "unknown");
    s.setService(snapshot);
    assert.equal(s.run("submit"), "blocked");
    if (stage === "before") {
      assert.equal(s.run("recover"), "unknown");
      s.setService({ ...snapshot, definitive: true });
      assert.equal(s.run("recover"), "review");
      assert.equal(s.run("unapproved"), "blocked");
      assert.equal(s.run("submit"), "submitted");
    }
    assert.equal(s.run("recover"), "submitted");
    assert.equal(s.run("submit"), "blocked");
    assert.equal(s.service().receipts.length, 1);
    const { pending, reminder } = s.task();
    assert.deepEqual(pending, ["A1", "A2"]);
    assert.match(reminder, /alert-7 .*2026-12-18 09:00 Asia\/Shanghai/);
    return {
      interrupted: stage,
      submissions: s.service().receipts.length,
      pending,
      reminder,
    };
  }, batch);
}

function nativeBatch() {
  assert.equal(process.platform, "darwin", "PDFKit requires macOS");
  const script = fileURLToPath(
    new URL("../../scripts/billing-fixture/run.sh", import.meta.url),
  );
  const report = JSON.parse(
    execFileSync("/bin/sh", [script], {
      encoding: "utf8",
      timeout: 90_000,
      env: {
        PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
        HOME: process.env.HOME,
        TMPDIR: tmpdir(),
        DEVELOPER_DIR: process.env.DEVELOPER_DIR,
      },
    }),
  );
  assert.equal(report.version, 1);
  assert.equal(report.synthetic, true);
  const { valid, reversed, ...failures } = report.cases;
  request(valid);
  assert.deepEqual(reversed, valid);
  for (const sample of Object.values(failures)) {
    assert.equal(sample.status, "blocked");
    assert.equal(sample.fields, null);
    assert.throws(() => request(sample), /evidence rejected/);
  }
  const blocked = Object.keys(failures).length;
  assert.ok(blocked >= 15);
  return { batch: valid, blocked };
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href
) {
  const [mode, ...rest] = process.argv.slice(2);
  if ((mode !== undefined && mode !== "--pdfkit") || rest.length) {
    throw Error("Only the optional --pdfkit flag is supported");
  }
  const { batch, blocked } = mode
    ? nativeBatch()
    : { batch: fixture, blocked: null };
  console.log(
    JSON.stringify({
      benchmark: "B09",
      synthetic: true,
      evidence: mode ? "generated-pdfkit" : "recorded-fixture",
      rejectedBatches: blocked,
      service: "file-based simulation",
      trials: ["before", "after"].map((stage) => restart(stage, batch)),
    }),
  );
}

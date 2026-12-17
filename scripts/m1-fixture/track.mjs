// Only the temporary Reports fixture takes focus. Its independent event log
// never goes to the native observer. No synthetic input or hosted service.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as wait } from "node:timers/promises";
import { testBinary } from "../../benchmarks/release/planner.mjs";

if (process.platform !== "darwin" || process.env.CI)
  throw Error("Run this trial on an interactive Mac outside CI.");
process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
const env = Object.fromEntries(
  Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)),
);
function run(cmd, args) {
  const r = spawnSync(cmd, args, {
    env,
    encoding: "utf8",
    timeout: 180_000,
    maxBuffer: 32 * 1024 * 1024,
    stdio: ["ignore", "pipe", "inherit"],
  });
  assert.equal(r.status, 0, "Tracking trial did not complete.");
  return r.stdout;
}

const output = run("cargo", [
  "test",
  "--locked",
  "--manifest-path",
  "apps/desktop/src-tauri/Cargo.toml",
  "--no-run",
  "--message-format=json",
]);
const observer = testBinary({ code: 0, output });
assert.ok(observer, "Missing desktop test binary.");
const root = mkdtempSync(join(tmpdir(), "skydive-tracking-"));
try {
  const app = join(root, "Skydive Reports.app");
  const bin = join(app, "Contents/MacOS/skydive-reports");
  mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
  copyFileSync(
    "scripts/m1-fixture/Info.plist",
    join(app, "Contents/Info.plist"),
  );
  run("swiftc", [
    "-swift-version",
    "5",
    "-D",
    "M1_TRACKING",
    "-parse-as-library",
    "scripts/m1-fixture/Reports.swift",
    "-o",
    bin,
  ]);
  run("codesign", ["--force", "--sign", "-", app]);
  const fixture = spawn(bin, [], {
    env,
    timeout: 18_000,
    stdio: ["pipe", "pipe", "ignore"],
  });
  const finished = once(fixture, "close");
  let trace = "",
    receipts = "",
    failed = false,
    requested = false,
    acknowledged = false;
  fixture.stdin.on("error", () => {
    failed = true;
  });
  fixture.stdout.on("data", (chunk) => {
    trace += chunk;
  });
  try {
    await once(fixture.stdout, "data", { signal: AbortSignal.timeout(5000) });
    await wait(350);
    const test = spawn(
      observer,
      [
        "--ignored",
        "--exact",
        "session::assist::reference::tests::foreground_reports_tracking",
        "--nocapture",
      ],
      {
        env: { ...env, SKY_TEST_REPORTS_PID: String(fixture.pid) },
        timeout: 12_000,
        stdio: ["pipe", "pipe", "inherit"],
      },
    );
    test.stdin.on("error", () => {
      failed = true;
    });
    test.stdout.on("data", (chunk) => {
      receipts += chunk;
      if (!requested && receipts.includes("tracking_before=")) {
        requested = true;
        fixture.stdin.write("reorder\n");
      }
    });
    fixture.stdout.on("data", () => {
      if (
        requested &&
        !acknowledged &&
        trace
          .split("\n")
          .slice(0, -1)
          .some((line) => JSON.parse(line).event === "reorder")
      ) {
        acknowledged = true;
        test.stdin.end("ready\n");
      }
    });
    const [code] = await once(test, "close");
    assert.equal(code, 0, "Native observation did not finish.");
    assert.ok(acknowledged && !failed, "Missing tracking phase.");
  } finally {
    fixture.stdin.end();
    const [code] = await finished;
    assert.equal(code, 0, "Reports did not exit cleanly.");
  }
  const rows = trace
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
  assert.deepEqual(
    rows.map((r) => r.event),
    ["start", "reorder", "finish"],
  );
  const [start, reordered] = rows;
  assert.equal(start.order.indexOf("Blue Report"), 2);
  assert.equal(reordered.order.indexOf("Blue Report"), 0);
  for (const [i, r] of rows.entries()) {
    assert.equal(r.run, start.run);
    assert.equal(r.seq, i);
    assert.equal(r.selected, "Amber Report");
    assert.ok(!r.details && !r.compact && !r.decoy);
  }
  assert.ok(start.blue[1] > reordered.blue[1]);
  for (const [phase, expected] of [
    ["before", start.blue],
    ["after", reordered.blue],
    ["choice", reordered.blue],
  ]) {
    const key = "tracking_" + phase + "=";
    const matches = receipts.split("\n").filter((line) => line.startsWith(key));
    assert.equal(matches.length, 1);
    const actual = JSON.parse(matches[0].slice(key.length));
    assert.equal(actual.length, 4);
    assert.ok(
      actual.every(
        (v, i) => Number.isFinite(v) && Math.abs(v - expected[i]) <= 1,
      ),
      "The guide missed the independently measured report.",
    );
  }
  console.log("m1_tracking=matched frames=2 selection_changes=0");
} finally {
  rmSync(root, { recursive: true, force: true });
}

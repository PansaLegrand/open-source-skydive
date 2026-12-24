// Live signed-app macOS verification for transient top-layer AX priority
// (`AXMenu`, `AXPopover`), password-field popover masking, enclosing-dialog
// `AXStaticText` risk inheritance (`OK` disabled, `Cancel` allowed), and
// non-activating Background Mode typing/clicking (`AX` + `CGEventPostToPid`).
// Also tests Freefall's local `FixtureApp.app` when present on disk.
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const fixtureSource = join(here, "transient-fixture.swift");
const previewApp = join(
  homedir(),
  "Applications",
  "Skydive Preview",
  "Open Source Skydive.app",
);
const freefallFixtureApp = resolve(here, "../../../freefall/app/build/FixtureApp.app");

if (!existsSync(previewApp)) {
  throw new Error("Signed Skydive Preview not installed. Run `npm run dev:mac` first.");
}

const scratch = mkdtempSync(join(tmpdir(), "skydive-transient-ax-"));
const appBundle = join(scratch, "SkydiveTransientFixture.app");
const macosDir = join(appBundle, "Contents", "MacOS");
mkdirSync(macosDir, { recursive: true });

writeFileSync(
  join(appBundle, "Contents", "Info.plist"),
  `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>SkydiveTransientFixture</string>
  <key>CFBundleIdentifier</key><string>org.skydive.transient-fixture</string>
  <key>CFBundleName</key><string>SkydiveTransientFixture</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>`,
);

function findPid(execName, bundlePath) {
  const res = spawnSync("/usr/bin/pgrep", ["-n", "-f", join(bundlePath, "Contents", "MacOS", execName)], {
    encoding: "utf8",
  });
  const pid = Number.parseInt((res.stdout || "").trim(), 10);
  return Number.isFinite(pid) && pid > 0 ? pid : 0;
}

function killPid(pid) {
  if (!pid) return;
  try {
    process.kill(pid, "SIGTERM");
  } catch {}
}

async function runScenario(bundlePath, bundleId, execName, envScenario, verifyScenario) {
  spawnSync("/usr/bin/pkill", ["-x", execName], { stdio: "ignore" });
  await delay(180);
  // LaunchServices launch (never activated). `--env` is stripped for
  // Hardened Runtime bundles, so the scenario is also passed as argv.
  const openArgs = ["-g", "-n"];
  if (envScenario) openArgs.push("--env", `FIXTURE_SCENARIO=${envScenario}`);
  openArgs.push(bundlePath);
  if (envScenario) openArgs.push("--args", "--scenario", envScenario);
  execFileSync("/usr/bin/open", openArgs, { timeout: 10_000 });
  let pid = 0;
  for (let i = 0; i < 40 && !pid; i++) {
    pid = findPid(execName, bundlePath);
    if (!pid) await delay(100);
  }
  if (!pid) {
    throw new Error(`Fixture ${bundleId} did not start.`);
  }
  let runSeq = 0;
  try {
    await delay(600);
    const outPath = join(scratch, `out-${verifyScenario}-${Date.now()}-${++runSeq}.json`);
    writeFileSync(outPath, "", { flag: "wx", mode: 0o600 });
    execFileSync(
      "/usr/bin/open",
      [
        "-n",
        "-g",
        "--stdout",
        outPath,
        previewApp,
        "--args",
        "--verify-transient-ax",
        String(pid),
        verifyScenario,
      ],
      { timeout: 20_000 },
    );
    let out = "";
    for (let i = 0; i < 200; i++) {
      out = readFileSync(outPath, "utf8");
      if (out.endsWith("\n")) break;
      await delay(50);
    }
    if (!out.endsWith("\n")) {
      throw new Error(`${bundleId}:${verifyScenario} timed out waiting for signed preview stdout.`);
    }
    const parsed = JSON.parse(out.trim().split("\n").at(-1));
    if (!parsed.ok) {
      throw new Error(`${bundleId}:${verifyScenario} failed: ${out.trim()}`);
    }
    return parsed;
  } finally {
    killPid(pid);
    spawnSync("/usr/bin/pkill", ["-x", execName], { stdio: "ignore" });
  }
}

try {
  execFileSync(
    "/usr/bin/swiftc",
    ["-O", fixtureSource, "-o", join(macosDir, "SkydiveTransientFixture")],
    { stdio: "inherit", timeout: 60_000 },
  );
  execFileSync("/usr/bin/codesign", ["--force", "--sign", "-", appBundle], {
    stdio: "ignore",
    timeout: 15_000,
  });

  const results = {};
  results.menu = await runScenario(
    appBundle,
    "org.skydive.transient-fixture",
    "SkydiveTransientFixture",
    "menu",
    "menu",
  );
  results.popover = await runScenario(
    appBundle,
    "org.skydive.transient-fixture",
    "SkydiveTransientFixture",
    "popover",
    "popover",
  );
  results.dialog = await runScenario(
    appBundle,
    "org.skydive.transient-fixture",
    "SkydiveTransientFixture",
    "dialog",
    "dialog",
  );
  results.backgroundAct = await runScenario(
    appBundle,
    "org.skydive.transient-fixture",
    "SkydiveTransientFixture",
    "",
    "background_act",
  );

  if (existsSync(freefallFixtureApp)) {
    // Stage outside ~/Downloads so macOS TCC Downloads prompts never block launch.
    const stagedFreefall = join(scratch, "FixtureApp.app");
    execFileSync("/bin/cp", ["-R", freefallFixtureApp, stagedFreefall], { timeout: 10_000 });
    results.freefallFixture = {
      menu: await runScenario(stagedFreefall, "ai.freefall.fixture", "FixtureApp", "menu", "menu"),
      popover: await runScenario(
        stagedFreefall,
        "ai.freefall.fixture",
        "FixtureApp",
        "popover",
        "popover",
      ),
      backgroundAct: await runScenario(
        stagedFreefall,
        "ai.freefall.fixture",
        "FixtureApp",
        "",
        "background_act",
      ),
    };
  }

  console.log("transient_ax_verify=" + JSON.stringify({ ok: true, results }));
} finally {
  spawnSync("/usr/bin/pkill", ["-x", "SkydiveTransientFixture"], { stdio: "ignore" });
  spawnSync("/usr/bin/pkill", ["-x", "FixtureApp"], { stdio: "ignore" });
  rmSync(scratch, { recursive: true, force: true });
}

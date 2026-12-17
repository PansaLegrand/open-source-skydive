// Development only. Never issue or change a permission, or replace an
// unrelated installation. Stage and verify the whole pair before quitting.
import { execFileSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { setTimeout as delay } from "node:timers/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { pinnedIdentity, setup, verifySigned } from "./signing.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const parent = join(homedir(), "Applications");
const target = join(parent, "Skydive Preview");
const app = "Open Source Skydive.app";
const fixture = "Skydive Reports.app";
const id = "io.github.pansalegrand.opensourceskydive";
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, stdio: "inherit" });

function verify(folder, identity, expected = id + ".preview") {
  const item = lstatSync(folder);
  const files = readdirSync(folder);
  if (!item.isDirectory() || item.uid !== process.getuid() ||
      files.some(name => ![app, fixture, ".DS_Store"].includes(name)))
    throw Error("Unexpected preview directory or extra files. Kept the existing folder.");
  return [
    verifySigned(join(folder, app), expected, identity),
    verifySigned(join(folder, fixture), id + ".fixture", identity),
  ];
}

// LaunchServices attributes the probe to the installed app, even if the
// invoking terminal has separate rights. No provider or microphone startup.
async function checkAccess() {
  const scratch = mkdtempSync(join(tmpdir(), "skydive-check-"));
  try {
    const result = join(scratch, "access.json");
    writeFileSync(result, "", { flag: "wx", mode: 0o600 });
    execFileSync("/usr/bin/open", [
      "-n", "-g", "--stdout", result, join(target, app), "--args", "--check-preview-access",
    ], { timeout: 20000 });
    // A fast probe can finish before open -W obtains its PID. Wait for
    // the complete line instead. No second launch on missing output.
    let line = "";
    for (let attempt = 0; attempt < 200; attempt++) {
      line = readFileSync(result, "utf8");
      if (line.endsWith("\n")) break;
      await delay(50);
    }
    if (!line.endsWith("\n")) throw Error("The preview did not return an access report.");
    const flags = JSON.parse(line);
    const fields = ["controls", "globalStop", "takeover"];
    if (!fields.every(k => typeof flags[k] === "boolean")) throw Error("Missing access report.");
    console.log(fields.map(k => k + "=" + (flags[k] ? "on" : "off")).join(" "));
    if (!fields.every(k => flags[k])) {
      console.error("Open Skydive Preview → … → Ink & diagnostics and recheck access.");
      process.exitCode = 1;
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

function install(action) {
  const identity = pinnedIdentity();
  mkdirSync(parent, { recursive: true });
  const stage = mkdtempSync(join(parent, ".skydive-build-"));
  try {
    run("/bin/sh", ["scripts/package-mac.sh", "--stage-preview", stage, identity]);
    const requirements = verify(stage, identity);
    const existing = existsSync(target);
    if (existing) {
      // The first signed dev.11 builds shared an ID with older test ZIPs.
      // Only migrate an intact pair signed by the pinned key, never an ad-hoc app.
      const field = name => execFileSync("/usr/bin/plutil", [
        "-extract", name, "raw", join(target, app, "Contents/Info.plist"),
      ], { encoding: "utf8" }).trim();
      const legacy = field("CFBundleIdentifier") === id && field("SkydivePreviewVersion") === "0.7.3-dev.11";
      const previous = verify(target, identity, legacy ? id : id + ".preview");
      if (previous[1] !== requirements[1] || (!legacy && previous[0] !== requirements[0]))
        throw Error("The code identity changed. Kept the installed preview.");
    }
    run("/usr/bin/xcrun", ["swift", "scripts/mac-preview/install.swift", stage, target,
      existing ? "replace" : "create", action]);
    console.log("Developer preview in " + target);
    if (action === "run") run("/usr/bin/open", [join(target, app), "--args", "--compose"]);
  } finally {
    // After RENAME_SWAP this path holds only the verified old pair.
    rmSync(stage, { recursive: true, force: true });
  }
}

try {
  if (process.platform !== "darwin") throw Error("This development setup requires macOS.");
  const [action, ...args] = process.argv.slice(2);
  if (action === "setup" && (!args.length || (args.length === 2 && args[0] === "--identity")))
    setup(args[1]);
  else if (["verify", "access"].includes(action) && !args.length) {
    verify(target, pinnedIdentity());
    console.log("Verified the installed preview and Reports against the pinned certificate.");
    if (action === "access") await checkAccess();
  } else if (["build", "run"].includes(action) && !args.length) install(action);
  else throw Error("Choose setup [--identity SHA1], build, run, access or verify.");
} catch (error) {
  console.error(error.status === undefined ? error.message : "Mac preview step failed. Check the preceding error.");
  process.exitCode = 1;
}

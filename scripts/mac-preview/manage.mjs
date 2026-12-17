// Development only. Never issue or change a permission, or replace an
// unrelated installation. Stage and verify the whole pair before quitting.
import { execFileSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { homedir } from "node:os";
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

function verify(folder, identity) {
  const item = lstatSync(folder);
  const files = readdirSync(folder);
  if (!item.isDirectory() || item.uid !== process.getuid() ||
      files.some(name => ![app, fixture, ".DS_Store"].includes(name)))
    throw Error("Unexpected preview directory or extra files. Kept the existing folder.");
  return [
    verifySigned(join(folder, app), id, identity),
    verifySigned(join(folder, fixture), id + ".fixture", identity),
  ];
}

function install(action) {
  const identity = pinnedIdentity();
  mkdirSync(parent, { recursive: true });
  const stage = mkdtempSync(join(parent, ".skydive-build-"));
  try {
    run("/bin/sh", ["scripts/package-mac.sh", "--stage-preview", stage, identity]);
    const requirements = verify(stage, identity);
    const existing = existsSync(target);
    if (existing && verify(target, identity).some((dr, i) => dr !== requirements[i]))
      throw Error("The code identity changed. Kept the installed preview.");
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
  else if (action === "verify" && !args.length) {
    verify(target, pinnedIdentity());
    console.log("Verified the installed preview and Reports against the pinned certificate.");
  } else if (["build", "run"].includes(action) && !args.length) install(action);
  else throw Error("Choose setup [--identity SHA1], build, run or verify.");
} catch (error) {
  console.error(error.status === undefined ? error.message : "Mac preview step failed. Check the preceding error.");
  process.exitCode = 1;
}

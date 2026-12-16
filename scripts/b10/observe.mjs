// Opt-in, foreground-only diagnostic. Never initiate an OS permission prompt.
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve, join } from "node:path";
import { fileURLToPath } from "node:url";

import { editorCases } from "../../benchmarks/release/results.mjs";

if (process.platform !== "darwin" || process.env.CI)
  throw Error("Requires an interactive Mac.");
process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
const env = Object.fromEntries(
  Object.entries(process.env).filter(([key]) => !/^SKY_/i.test(key)),
);
function run(cmd, args) {
  const r = spawnSync(cmd, args, {
    env,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "inherit"],
  });
  if (r.status !== 0) throw Error("Failed to prepare the editor diagnostic.");
  return r.stdout;
}
run("cargo", [
  "build",
  "--locked",
  "-p",
  "skydive-computer-use",
  "--example",
  "document-readiness",
]);
const probe = resolve("target/debug/examples/document-readiness");
if (
  !run(probe, []).includes(
    "Accessibility already available to this process: true",
  )
)
  throw Error("Accessibility unavailable. No prompt was requested.");
const dir = mkdtempSync(join(tmpdir(), "skydive-observe-"));
const app = join(dir, "Editor.app");
const bin = join(app, "Contents/MacOS/B10Editor");

async function trial(mode, expected) {
  const editor = spawn(bin, [], {
    env,
    timeout: 32000,
    stdio: ["pipe", "pipe", "ignore"],
  });
  const ended = once(editor, "close");
  let fixtureOutput = "";
  let failed = false;
  editor.stdin.on("error", () => {
    failed = true;
  });
  editor.stdout.on("data", (b) => {
    fixtureOutput += b;
  });
  try {
    const [ready] = await once(editor.stdout, "data", {
      signal: AbortSignal.timeout(6000),
    });
    if (!ready.toString().includes("fixture-ready"))
      throw Error("Editor unavailable.");
    const observer = spawn(probe, [app, "--compare"], {
      env,
      timeout: 23000,
      stdio: ["ignore", "pipe", "pipe"],
    });
    let output = "",
      sent = false;
    observer.stdout.on("data", (chunk) => {
      output += chunk.toString();
      if (!sent && output.includes("Baseline ready.")) {
        sent = true;
        editor.stdin.write(mode + "\n");
      }
    });
    let reason = "";
    observer.stderr.on("data", (chunk) => (reason += chunk));
    const [code] = await once(observer, "close");
    const results = output
      .split(/\r?\n/)
      .filter((line) => line.startsWith("surface_change="));
    const actual = results.length === 1 ? results[0].slice("surface_change=".length) : null;
    if (
      code !== 0 ||
      failed ||
      !fixtureOutput.includes("fixture-applied") ||
      !expected.includes(actual)
    ) {
      throw Error(
        `${mode} expected ${expected}, received ${actual ?? "no result"}. ${reason.trim()}`,
      );
    }
    console.log(`b10_observe=${mode} result=${actual}`);
  } finally {
    editor.stdin.end();
    await ended;
  }
}
try {
  mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
  writeFileSync(
    join(app, "Contents/Info.plist"),
    `<?xml version="1.0"?><plist version="1.0"><dict>
    <key>CFBundleIdentifier</key><string>io.github.pansalegrand.opensourceskydive.editorprobe</string>
    <key>CFBundleExecutable</key><string>B10Editor</string>
    <key>CFBundleName</key><string>Disposable editor</string>
    <key>CFBundlePackageType</key><string>APPL</string>
  </dict></plist>`,
  );
  run("swiftc", [
    "-swift-version",
    "5",
    "-parse-as-library",
    "scripts/b10/Editor.swift",
    "-o",
    bin,
  ]);
  run("codesign", ["--force", "--sign", "-", app]);
  for (const [mode, expected] of Object.entries(editorCases))
    await trial(mode, expected);
} finally {
  rmSync(dir, { recursive: true, force: true });
}

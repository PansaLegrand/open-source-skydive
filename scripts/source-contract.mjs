// Source checks cover every layer after a split, including new modules.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).split("\0").filter(Boolean);
const roots = ["--", "apps", "crates"];
const planner = "apps/desktop/src-tauri/src/agent.rs";

export function checkSource(file, source) {
  const lines = source.trimEnd().split(/\r?\n/).length;
  assert(lines <= 1000, `${file} has ${lines} lines (cap 1000). Split by responsibility (AGENT.md §3).`);
  // Agent prose originates in validated provider output. The device, UI
  // and fixtures retain independent receipt, permission and error labels.
  if (file === "apps/desktop/src-tauri/src/session/proposal/infer.rs") {
    assert.doesNotMatch(source, /Plan::Answer\s*\{\s*text\s*:/, "Do not synthesize an assistant answer in the router");
  }
  if (file === "apps/desktop/ui/voice-ui.js") {
    assert.doesNotMatch(source, /case\s+["'](?:document|offer|permission|launch)["']\s*:/,
      "Final speech must pass through the agent before proposing a tool");
  }
  if (file.endsWith(".rs") || file.endsWith(".swift")) {
    // kCGHIDEventTap (0) injects upstream of .hidSystemState and pollutes
    // physical HID takeover counters; always post synthetic events at
    // kCGSessionEventTap (1) downstream of .hidSystemState (AGENT.md §3).
    assert.doesNotMatch(
      source,
      /\b(?:CG_HID_EVENT_TAP|kCGHIDEventTap)\b|\.\s*cgHIDEventTap\b/,
      `Do not post or tap at HID event tap in ${file}; use session event tap so synthetic input never self-triggers physical takeover (AGENT.md §3)`,
    );
  }
  if (!file.endsWith(".rs")) return;
  assert.doesNotMatch(source, /\b(?:MovePair|move_pair)\b/, file);
  // Prevent benchmark-shaped corridors: no hardcoded website tables, fixture-only
  // UI control gates, or verbatim prompt-substring validators in drivers or session.
  assert.doesNotMatch(
    source,
    /\bconst\s+SITES\s*:|\b(?:check_request|for_request|sample_setting|display_control|display_setting)\b/,
    `Hardcoded site/fixture/prompt-substring corridor in ${file} (AGENT.md §3)`,
  );
  assert.doesNotMatch(
    source,
    /\btask\.contains\(\s*text\s*\)/,
    `Do not gate model-authored content on verbatim prompt substrings in ${file}`,
  );
  // Include child modules so moving code does not erase an existing boundary.
  if (/^apps\/desktop\/src-tauri\/src\/(agent|session)(?:\.rs$|\/)/.test(file)) {
    assert.doesNotMatch(source, /reqwest::blocking|notion::/, file);
    if (file.includes("/agent")) assert.doesNotMatch(source, /\bPage\s*\{/, file);
  }
  if (file !== planner) return;
  // Count declarations at enum depth, even when submitted on one line.
  const formatted = execFileSync("rustfmt", ["--edition", "2021", "--emit", "stdout",
    "--config", "skip_children=true,hard_tabs=false,tab_spaces=4"], { input: source, encoding: "utf8" });
  const body = /^pub enum Plan \{\r?\n([\s\S]*?)^\}/m.exec(formatted)?.[1];
  assert(body, "Could not locate pub enum Plan in agent.rs");
  const count = body.match(/^ {4}(?:r#)?[\p{ID_Start}_]/gmu)?.length ?? 0;
  assert(count > 0 && count <= 17,
    `Top-level Plan has ${count} variants (max 17). Extend existing primitives (AGENT.md §3).`);
}

export function checkSources(mode) {
  const files = mode === "head" ? git("ls-tree", "-rz", "--name-only", "HEAD", ...roots)
    : git("ls-files", "-z", ...(mode === "staged" ? [] : ["--others", "--cached", "--exclude-standard"]), ...roots);
  // A smaller unstaged edit must never hide an oversized staged blob.
  const changed = new Set(mode ? git("diff", "-z", "--no-renames", "--name-only",
    ...(mode === "head" ? ["HEAD"] : []), ...roots) : []);
  assert(files.includes(planner), "Missing planner");
  for (const file of files) {
    if (!/\.(?:rs|swift|[cm]?[jt]s|[jt]sx)$/.test(file)) continue;
    const source = changed.has(file)
      ? execFileSync("git", ["show", (mode === "head" ? "HEAD:" : ":") + file], { encoding: "utf8" })
      : readFileSync(file, "utf8");
    checkSource(file, source);
  }
}

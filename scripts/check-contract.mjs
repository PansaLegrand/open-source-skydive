// Cheap review gates, not a replacement for real app / hardware evidence.
import assert from "node:assert/strict";
import { checkWorkspaces } from "./boundaries.mjs";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { execFileSync } from "node:child_process";

const read = (p) => readFileSync(p, "utf8");
const json = (p) => JSON.parse(read(p));
const app = "apps/desktop/src-tauri";
const rust = join(app, "src");
const docNames = [
  "README.md",
  "ROADMAP.md",
  "AGENT.md",
  "AGENTS.md",
  "SECURITY.md",
  "CONTRIBUTING.md",
  ...readdirSync("docs")
    .filter((f) => f.endsWith(".md"))
    .map((f) => "docs/" + f),
];
for (const file of docNames) {
  const text = read(file);
  for (const [, target] of text.matchAll(/\]\(([^)\n ]+)\)/g)) {
    if (/^https?:\/\//.test(target) || target.startsWith("#")) continue;
    assert(
      !target.startsWith("file:") &&
        !target.startsWith("/") &&
        existsSync(join(dirname(file), target.split("#")[0])),
      "Broken or private path in " + file + ": " + target,
    );
  }
}
for (const file of ["AGENT.md", "ROADMAP.md"])
  for (const id of ["M1", "M2", "M3", "M4", "Tier 0", "Tier 1", "Tier 2"])
    assert(read(file).includes(id), file + " must identify " + id);

for (const file of ["AGENT.md", "ROADMAP.md", "README.md"]) {
  assert(
    read(file).includes("docs/company-billing.md"),
    file + " must reference B09",
  );
}
assert(
  json("package.json").scripts.test.includes("billing-contract.test.mjs"),
  "Keep B09 in offline tests",
);

for (const command of ["test", "bench:billing"]) {
  assert(
    json("package.json").scripts[command].includes("billing-sandbox/workflow.test.mjs"),
    "Keep the independent restart test in " + command,
  );
}

const version = json(app + "/tauri.conf.json").version;
assert.equal(json("package.json").version, version, "Version mismatch");
assert.equal(json("package-lock.json").version, version);
assert(read(app + "/Cargo.toml").includes('version = "' + version + '"'));
assert(read("README.md").includes(version));

checkWorkspaces();
assert(
  read("AGENT.md").includes("Anti-drift and scale rules"),
  "Keep anti-drift and scale rules in AGENT.md",
);
const plan = read(rust + "/agent.rs").replaceAll("\r\n", "\n");
assert.doesNotMatch(plan, /reqwest::blocking/);
assert.doesNotMatch(read(rust + "/session.rs"), /reqwest::blocking|notion::/);
assert.doesNotMatch(plan, /notion::|\bPage\s*\{|\bMovePair\b/);
const planBody = plan.split("pub enum Plan {\n")[1]?.split("\n}\n")[0];
assert(planBody, "Could not locate pub enum Plan in agent.rs");
const planVariants = [...planBody.matchAll(/^ {4}([A-Z][A-Za-z0-9]*)\b/gm)].map(
  (m) => m[1],
);
assert(
  planVariants.length >= 10 && planVariants.length <= 17,
  `Top-level Plan has ${planVariants.length} variants (max 17). Extend WindowTool or existing primitives instead of adding Plan variants (AGENT.md §3).`,
);
const legacyLineCaps = new Map([
  ["apps/desktop/ui/launcher.js", 3212],
  ["apps/desktop/src-tauri/src/agent.rs", 2532],
  ["crates/computer-use/src/macos/actions.rs", 1733],
  ["apps/desktop/src-tauri/src/session.rs", 1628],
  ["apps/desktop/src-tauri/src/session/proposal.rs", 1230],
  ["apps/desktop/src-tauri/src/session/focus.rs", 1145],
  ["apps/desktop/src-tauri/src/session/assist.rs", 1100],
  ["apps/desktop/src-tauri/src/session/handsfree.rs", 1016],
]);
const trackedSources = execFileSync(
  "git",
  ["ls-files", "-z", "--", "apps", "crates"],
  { encoding: "utf8" },
)
  .split("\0")
  .filter((f) => /\.(?:rs|swift|m?js)$/.test(f) && existsSync(f));
assert(trackedSources.length > 50, "Expected tracked source files");
for (const file of trackedSources) {
  const cap = legacyLineCaps.get(file) ?? 1000;
  const lines = read(file).trimEnd().split(/\r?\n/).length;
  assert(
    lines <= cap,
    `${file} has ${lines} lines (cap ${cap}). Split into focused sub-modules instead of growing monoliths (AGENT.md §3).`,
  );
}
assert.match(read(rust + "/session.rs"), /\.authorize\(/);
assert(
  !read(rust + "/live.rs").includes("launcher::"),
  "Live guidance must not dispatch app launches",
);
const handler = read(rust + "/main.rs")
  .split("tauri::generate_handler![")[1]
  .split("]")[0];
const registered = handler
  .split(",")
  .map((x) => x.trim().split("::").at(-1))
  .filter(Boolean);
const manifest = read(app + "/build.rs").split("AppManifest::new().commands(&[")[1]?.split("]")[0];
assert(manifest, "Missing command manifest");
const listed = [...manifest.matchAll(/"([a-z_]+)"/g)].map((x) => x[1]);
assert.deepEqual(
  registered.sort(),
  listed.sort(),
  "Scope every registered command through AppManifest",
);
const allowed = new Set();
for (const label of ["main", "practice", "overlay"]) {
  const cap = json(app + "/capabilities/" + label + ".json");
  assert.deepEqual(cap.windows, [label]);
  assert(!cap.remote, "Remote origins must not call desktop commands");
  for (const permission of cap.permissions) {
    if (
      ["core:event:allow-listen", "core:event:allow-unlisten"].includes(
        permission,
      )
    )
      continue;
    assert(
      permission.startsWith("allow-"),
      "Unexpected permission " + permission,
    );
    const name = permission.slice(6).replaceAll("-", "_");
    if (label === "overlay") assert.equal(name, "overlay_ready");
    if (label === "practice")
      assert(
        [
          "is_smoke",
          "complete_smoke",
          "arm_step",
          "dispatch_step",
          "cancel_step",
          "observe_step",
          "next_step",
        ].includes(name),
      );
    if (label === "main")
      assert(!name.endsWith("_step") && name !== "overlay_ready");
    allowed.add(name);
  }
}
assert.deepEqual(
  [...allowed].sort(),
  registered.sort(),
  "ACL and command list disagree",
);
if (process.argv.includes("--staged") || process.argv.includes("--head")) {
  const compare = process.argv.includes("--staged")
    ? ["--cached"]
    : ["HEAD^", "HEAD"];
  const changed = execFileSync(
    "git",
    ["diff", "--name-only", "-z", ...compare],
    { encoding: "utf8" },
  ).split("\0");
  if (
    changed.some((f) =>
      /^(?:apps\/desktop\/src-tauri\/(?:capabilities\/|build\.rs|src\/main\.rs|tauri\.conf\.json)|crates\/[^/]+\/Cargo.toml)/.test(
        f,
      ),
    )
  ) {
    for (const f of ["README.md", "ROADMAP.md"])
      assert(changed.includes(f), "Runtime boundary change requires " + f);
    assert(
      changed.some((f) => f.startsWith("docs/") && f.endsWith(".md")),
      "Include implementation evidence in docs",
    );
  }
}
console.log(
  "Verified roadmap, local links, versions, controller boundary and per-window command permissions.",
);

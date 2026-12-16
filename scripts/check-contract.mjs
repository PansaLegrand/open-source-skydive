// Cheap review gates, not a replacement for real app / hardware evidence.
import assert from "node:assert/strict";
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

for (const name of ["controller", "computer-use", "realtime-session"]) {
  const source = read("crates/" + name + "/Cargo.toml");
  assert(
    !/^(?:tauri|reqwest|tokio-tungstenite)\s*=/m.test(source),
    "Keep UI and transport dependencies out of " + name,
  );
}
const asr = read(app + "/asr/Cargo.toml");
assert.doesNotMatch(asr, /^(?:tauri|reqwest|cpal|tokio|skydive-controller|skydive-computer-use)\s*=/m,
  "Local recognition must build without a desktop, microphone, client or controller");
const office = read(app + "/office/Cargo.toml");
assert.doesNotMatch(office, /^(?:tauri|reqwest|cpal|tokio|skydive-[a-z-]+)\s*=/m,
  "The saved-file utility cannot access the desktop, planner or controller");
const plan = read(rust + "/agent.rs");
assert.doesNotMatch(plan, /reqwest::blocking/);
assert.doesNotMatch(read(rust + "/session.rs"), /reqwest::blocking|notion::/);
assert.doesNotMatch(plan, /notion::|\bPage\s*\{/);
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

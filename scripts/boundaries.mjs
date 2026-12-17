// Cargo resolves renamed packages, workspace inheritance, optional dependencies
// and target-specific sections. Inspect all direct edges, including inactive ones.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";

const boundaries = {
  "skydive-controller": {},
  "skydive-computer-use": { normal: ["serde", "skydive-controller", "windows", "jpeg-encoder", "zune-jpeg"] },
  "skydive-realtime-session": {
    normal: ["serde", "serde_json", "base64"],
    dev: ["skydive-controller", "skydive-computer-use"],
  },
  "skydive-local-asr": { normal: ["sha2", "whisper-rs"], dev: ["tempfile"] },
  "skydive-office-copies": { normal: ["quick-xml", "zip"] },
};

export function checkBoundaries(packages) {
  for (const [name, rules] of Object.entries(boundaries)) {
    const matches = packages.filter(p => p.name === name);
    assert.equal(matches.length, 1, "Expected a single workspace package for " + name);
    for (const dep of matches[0].dependencies) {
      const kind = dep.kind ?? "normal";
      // The private Mac browser pipe needs descriptor duplication, bounded
      // JSON messages and a temporary profile. No HTTP or Tauri dependencies.
      const macDriver = name === "skydive-computer-use" && kind === "normal" &&
        dep.target === 'cfg(target_os = "macos")' && ["libc", "serde_json", "tempfile"].includes(dep.name);
      assert(macDriver || rules[kind]?.includes(dep.name),
        `${name} has an unreviewed ${kind} dependency on ${dep.name}. Check the module boundary in AGENT.md.`);
    }
  }
}

export function checkWorkspaces() {
  const manifests = ["Cargo.toml", "apps/desktop/src-tauri/Cargo.toml"];
  checkBoundaries(manifests.flatMap(file => {
    const data = execFileSync("cargo", [
      "metadata", "--format-version", "1", "--no-deps", "--offline", "--locked", "--manifest-path", file,
    ], { encoding:"utf8" });
    return JSON.parse(data).packages;
  }));
}

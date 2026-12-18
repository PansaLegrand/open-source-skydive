import assert from "node:assert/strict";
import test from "node:test";
import { checkSource } from "../scripts/source-contract.mjs";
import { checkBoundaries } from "../scripts/boundaries.mjs";

function fixture() {
  return ["controller", "computer-use", "realtime-session", "local-asr", "office-copies"]
    .map(name => ({name: "skydive-" + name, dependencies:[]}));
}

test("the kernel rejects all dependency kinds and renamed or inactive edges", () => {
  for (const kind of [null, "dev", "build"]) {
    const packages = fixture();
    packages[0].dependencies.push({name:"serde", kind, optional:true, target:"cfg(windows)"});
    assert.throws(() => checkBoundaries(packages), /skydive-controller.*serde/);
  }
  for (const [index, name] of [[1,"reqwest"],[1,"tauri"],[2,"skydive-controller"],[3,"cpal"],[4,"tokio"]]) {
    const packages = fixture();
    packages[index].dependencies.push({name, rename:"helper", kind:null, target:"cfg(windows)"});
    assert.throws(() => checkBoundaries(packages), /unreviewed normal dependency/);
  }
});

test("media replays may use the fake driver only as a test dependency", () => {
  const packages = fixture();
  packages[2].dependencies.push({name:"skydive-computer-use", kind:"dev"});
  checkBoundaries(packages);
  assert.throws(() => checkBoundaries(packages.slice(1)), /skydive-controller/);
  assert.throws(() => checkBoundaries([...packages, packages[0]]), /skydive-controller/);
});

test("every module shares the same source limit, including the former exceptions", () => {
  for (const file of ["apps/desktop/ui/launcher.js", "apps/desktop/ui/new.js",
    "crates/computer-use/src/macos/actions.rs", "crates/computer-use/src/macos/actions/other.rs"]) {
    checkSource(file, "// line\r\n".repeat(1000));
    assert.throws(() => checkSource(file, "// line\n".repeat(1001)), /cap 1000/);
  }
  for (const file of ["agent/validate.rs", "session/proposal/infer.rs"]) {
    const path = "apps/desktop/src-tauri/src/" + file;
    for (const blocked of ["MovePair", "reqwest::blocking", "notion::"]) {
      assert.throws(() => checkSource(path, blocked));
    }
  }
});

test("inline Plan variants count once each, nested fields do not", () => {
  const variant = (n) => `pub enum Plan { ${Array.from({length:n}, (_, i) =>
    `Action${i} { field: Option<(u32, u32)> }`).join(",")} }`;
  const check = (text) => checkSource("apps/desktop/src-tauri/src/agent.rs", text);
  check(variant(17));
  check(variant(2));
  assert.throws(() => check(variant(18)), /18 variants/);
  assert.throws(() => check("pub enum Other { X }"), /locate/);
});

test("the browser pipe dependencies are restricted to the macOS driver", () => {
  for (const name of ["libc", "serde_json", "tempfile"]) {
    const packages = fixture();
    const dep = {name, kind:null, target:'cfg(target_os = "macos")'};
    packages[1].dependencies.push(dep);
    checkBoundaries(packages);
    dep.target = null;
    assert.throws(() => checkBoundaries(packages), /unreviewed normal dependency/);
  }
});

test("a router cannot replace a model answer or dispatch a transcript as an action", () => {
  assert.throws(() => checkSource("apps/desktop/src-tauri/src/session/proposal/infer.rs",
    'plan = Plan::Answer { text: format!("Try another app") };'), /synthesize/);
  assert.throws(() => checkSource("apps/desktop/ui/voice-ui.js",
    'case "document": open(payload);'), /through the agent/);
  checkSource("apps/desktop/src-tauri/src/session/proposal/infer.rs", "matches!(plan, Plan::Answer { .. })");
});

test("source contract blocks hardcoded site tables, fixture control gates and prompt-substring checks", () => {
  for (const snippet of [
    "const SITES: &[Site] = &[];",
    "goal.check_request(task)?;",
    "Goal::for_request(host, query, task)",
    "sample_setting(&window, role, label)",
    "fixture::display_control(window, node, el)",
    'display_setting("AXCheckBox", "Show details")',
    "task.contains(text)",
  ]) {
    assert.throws(
      () => checkSource("crates/computer-use/src/semantic.rs", snippet),
      /corridor|substring/,
      snippet,
    );
  }
});

test("source contract blocks HID-level Quartz event taps that self-trigger physical takeover", () => {
  for (const [file, snippet] of [
    ["crates/computer-use/src/macos/actions/keyboard.rs", "CGEventPost(CG_HID_EVENT_TAP, down);"],
    ["crates/computer-use/src/macos/actions/keyboard.rs", "const TAP: u32 = kCGHIDEventTap;"],
    ["crates/computer-use/src/macos_access.swift", "CGEvent.tapCreate(tap: .cgHIDEventTap)"],
  ]) {
    assert.throws(() => checkSource(file, snippet), /session event tap/, snippet);
  }
  checkSource("crates/computer-use/src/macos/actions/keyboard.rs", "CGEventPost(CG_SESSION_EVENT_TAP, down);");
});

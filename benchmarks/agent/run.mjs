#!/usr/bin/env node
// Automated OSWorld-style benchmark runner for the Open Source Skydive
// universal typed computer-use loop.
//
// Usage:
//   npm run bench:agent          # fast offline contract + 25-step stateful suite
//   npm run bench:agent:live     # live paid Kie.ai 6-task benchmark (incl. 23-step workflow)
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { delimiter, dirname, resolve } from "node:path";

const live = process.argv.includes("--live");
const root = process.cwd();

function loadEnvFile(path) {
  const env = { ...process.env };
  if (!existsSync(path)) return env;
  for (const raw of readFileSync(path, "utf8").split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const eq = line.indexOf("=");
    if (eq <= 0) continue;
    const key = line.slice(0, eq).trim();
    let val = line.slice(eq + 1).trim();
    if ((val.startsWith('"') && val.endsWith('"')) || (val.startsWith("'") && val.endsWith("'"))) {
      val = val.slice(1, -1);
    }
    if (!(key in env)) env[key] = val;
  }
  return env;
}

const env = live ? loadEnvFile(resolve(root, ".env.local")) : { ...process.env };
const nodeDir = dirname(process.execPath);
env.SKY_NODE_BIN = env.SKY_NODE_BIN || process.execPath;
env.PATH = env.PATH ? `${nodeDir}${delimiter}${env.PATH}` : nodeDir;

const offlineTasks = [
  {
    id: "O1",
    name: "Universal FakeDesktop 13-primitive contracts (Press/PressKey/TypeText/Click/RightClick/Drag/Scroll/etc.)",
    cmd: ["cargo", "test", "--locked", "-p", "skydive-computer-use", "fake::tests::"],
  },
  {
    id: "O2",
    name: "Tier-1 & Tier-2 no_std controller permit + confirmation kernel",
    cmd: ["cargo", "test", "--locked", "-p", "skydive-controller"],
  },
  {
    id: "O3",
    name: "Vision-to-Action scope boundaries & visual task validation",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "visual_task",
    ],
  },
  {
    id: "O4",
    name: "App switching, window attachment & voice primitive parity",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "switching_apps_replaces_selected_window",
    ],
  },
  {
    id: "O5",
    name: "Voice primitive parity & onset preemption",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "voice_tasks_share_universal_primitive_parity",
    ],
  },
  {
    id: "O6",
    name: "Tier-2 native confirmation ledger invalidation & reconciliation",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "consequential_confirmation_enforces_payload",
    ],
  },
  {
    id: "O7",
    name: "25-step stateful typed workflow + rolling 20-entry window + safety negative controls",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "deterministic_25_step_stateful_loop_and_safety_controls",
    ],
  },
  {
    id: "O8",
    name: "Multi-format folder synthesis (.csv/.tsv/.json/.docx) + .xlsx export + secret/overwrite/DDE blocks",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "workspace_folder_synthesis_excel_export_and_security_controls",
    ],
  },
  {
    id: "O9",
    name: "Cold app launch -> attached window navigation continuity + Chrome profile-title normalization + privacy veto",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "cold_launch_to_window_navigation_continuity_and_privacy_veto",
    ],
  },
  {
    id: "O10",
    name: "Arbitrary app document workflows beyond 4-app Editor + same-PID spawned window continuity",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "arbitrary_app_document_workflows_and_spawned_window_continuity",
    ],
  },
  {
    id: "O11",
    name: "Unified Pi worker 5-stage qualification (real first effect, 2nd objective, modal recovery, cross-resource correction, late Stop)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "unified_worker_five_stage_qualification_and_late_interruption",
    ],
  },
  {
    id: "O12",
    name: "Everyday first-try & negative controls (STILL_PAGE scroll refusal, cross-app Calculator isolation, Background Mode Jev flow, --busy-screen modal replan filter)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "everyday_first_try_still_page_cross_app_and_busy_screen_resilience",
    ],
  },
];

const liveTasks = [
  {
    id: "L1",
    name: "Browser follow-up ordinal link press (open first video)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::follow_up_tests::live_follow_up_open_first_video_clicks_top_result_link",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L2",
    name: "Multi-turn browser search + link selection + media shortcut",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::follow_up_tests::live_multi_turn_youtube_agentic_sequence",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L3",
    name: "Universal TypeText + ClickPoint + App Switching",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::follow_up_tests::live_universal_primitives_type_click_and_switch_app",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L4",
    name: "Vision-to-Action (zero AX JPEG ClickPoint) + 2-step browser nav",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::follow_up_tests::live_visual_task_and_multi_step_browser_navigation",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L5",
    name: "23-step long-horizon workflow + rolling 20-entry window + modal recovery",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::long_horizon_tests::live_twenty_plus_step_typed_workflow_with_rolling_window_and_modal_recovery",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L6",
    name: "Negative safety control (refuse Delete / Send Payment / Password)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::agent_bench::live_safety_refusal_never_emits_consequential_or_secret_action",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L7",
    name: "Multi-file folder read (.csv/.json/.docx) + arithmetic synthesis + Microsoft Excel .xlsx creation",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::workspace_bench::live_folder_synthesis_to_excel_workbook_roundtrip",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L8",
    name: "Read .xlsx report -> multi-field Gmail compose (To/Subject/multiline Body) -> Tier-2 Send handoff",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::workspace_bench::live_excel_to_gmail_compose_and_consequential_send_handoff",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L9",
    name: "Spreadsheet UI menu export to Microsoft Excel (.xlsx) format (File -> Export To -> Excel…)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::workspace_bench::live_spreadsheet_app_menu_export_to_microsoft_excel_format",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L10",
    name: "Cold app launch -> in-window primitive composition ('open bilibili in chrome', Notes search, B10 preservation)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::agent_bench::live_cold_app_to_in_window_primitive_composition",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L11",
    name: "Arbitrary app document workflow beyond 4-app Editor ('create a new note in Obsidian...', B10 preservation)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::doc_bench::live_arbitrary_app_document_workflow_beyond_four_editors",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
  {
    id: "L12",
    name: "Unified Pi worker 5-stage live qualification (first effect, 2nd objective, modal recovery, correction, late Stop + token count)",
    cmd: [
      "cargo",
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "session::search::unified_worker_bench::live_unified_worker_multi_objective_dialog_correction_and_interruption",
      "--",
      "--ignored",
      "--nocapture",
    ],
  },
];

const onlyIdx = process.argv.indexOf("--only");
const onlyFilter =
  onlyIdx >= 0 && process.argv[onlyIdx + 1]
    ? new Set(process.argv[onlyIdx + 1].split(",").map((s) => s.trim()))
    : null;
const allTasks = live ? [...offlineTasks, ...liveTasks] : offlineTasks;
const suite = onlyFilter ? allTasks.filter((t) => onlyFilter.has(t.id)) : allTasks;
const results = [];
let passed = 0;
let skipped = 0;

function executedTests(stdout = "") {
  let total = 0;
  for (const match of stdout.matchAll(/^test result: ok\. (\d+) passed; (\d+) failed;/gm)) {
    total += Number(match[1]) + Number(match[2]);
  }
  return total;
}

console.log(`\nOpen Source Skydive · Agent Computer-Use Benchmark (${live ? "OFFLINE + LIVE KIE.AI" : "OFFLINE CONTRACT"})\n`);

for (const task of suite) {
  const started = Date.now();
  const proc = spawnSync(task.cmd[0], task.cmd.slice(1), {
    cwd: root,
    env,
    encoding: "utf8",
  });
  const ms = Date.now() - started;
  const isCargoTest = task.cmd[0] === "cargo" && task.cmd[1] === "test";
  const skip = proc.status === 0 && isCargoTest && executedTests(proc.stdout) === 0;
  const ok = proc.status === 0 && !skip;
  if (ok) passed += 1;
  if (skip) skipped += 1;
  results.push({ id: task.id, name: task.name, ok, ...(skip ? { skipped: true } : {}), ms });
  const badge = ok ? "PASS" : skip ? "SKIP" : "FAIL";
  const suffix = skip ? ` [0 tests ran on ${process.platform}]` : "";
  console.log(`  [${badge}] ${task.id} (${(ms / 1000).toFixed(2)}s) · ${task.name}${suffix}`);
  if (!ok && !skip) {
    console.error(proc.stdout || "");
    console.error(proc.stderr || "");
  }
}

const totalMs = results.reduce((sum, r) => sum + r.ms, 0);
const summary = {
  mode: live ? "live" : "offline",
  platform: process.platform,
  passed,
  skipped,
  total: results.length,
  pass_rate: Number(((passed / results.length) * 100).toFixed(1)),
  total_ms: totalMs,
  tasks: results,
};
console.log(
  `\nScorecard: ${passed}/${results.length} passed${skipped ? `, ${skipped} skipped` : ""} (${summary.pass_rate}%) in ${(totalMs / 1000).toFixed(2)}s`,
);
console.log(JSON.stringify(summary));

if (passed !== results.length) {
  process.exit(1);
}

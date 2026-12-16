# OSWorld and independent upgrades

15 December 2026 · Evaluation design for [Open Source Skydive](../README.md)

Use OSWorld to measure desktop outcomes and a separate voice suite to measure collaboration. We have no published OSWorld result, VM adapter or training pipeline. Every benchmark described below is proposed unless linked to a measured result in [benchmarks](benchmarks.md).

## Which benchmark answers which question?

| Suite | Primary sources | What we would measure |
|---|---|---|
| OSWorld and OSWorld-Verified | [Original code](https://github.com/xlang-ai/OSWorld) and [verified benchmark](https://osworld-v1.xlang.ai/) | Execution-based desktop tasks across browsers, office software, editors and file management. Score the final state. Use the verified revision and identify the evaluator version. |
| OSWorld-G | [Grounding benchmark and pipeline](https://github.com/xlang-ai/OSWorld-G) | Can the model identify a target from a screenshot and instruction? Record original versus refined instructions. This isolates target localization from action sequencing. |
| OSWorld 2.0 and 2.1 | [Study](https://osworld-v2.xlang.ai/) and [versioned environment](https://github.com/xlang-ai/OSWorld-V2) | Long workflows across applications and self-hosted services, information changing mid-task, constraint tracking, clarification and recovery. Report binary completion, partial credit and safety separately. |
| Our spoken correction suite | [Product scenario](skydive-research.md) and [model selection](model-selection.md) | Does the running app understand an interruption while another window changes? Measure the correct mark, action, takeover and independent readback on each OS. |

The [OSWorld 2.0 study](https://osworld-v2.xlang.ai/) describes 108 tasks, a human median near 1.6 hours and 27.25 scoring checkpoints on average. Its 318 mean tool calls came from a specific Claude Opus 4.7 configuration. Agent budgets, tool availability and model choices change that number. A partial score can be valuable for diagnosis even when the task failed.

### Licensing and isolation

The three linked GitHub code repositories display Apache-2.0. The [V2 task pack](https://huggingface.co/datasets/xlangai/osworld_v2_tasks) is gated. Review access terms separately for task definitions, assets, services and VM images. Never disclose test answers, evaluator code or privileged state to the agent. Keep benchmark materials out of the training corpus and public run logs.

**M3 baseline reserved on 16 December 2026.** We checked the public [OSWorld 2.1 manifest](https://github.com/xlang-ai/OSWorld-V2/blob/3d778a3c9a34a079316f70df023b166700445792/benchmark_releases/osworld-v2.1.json) at commit `3d778a3c9a34a079316f70df023b166700445792`. Its raw file SHA-256 is `978686683bdf9f946703c1d316cbbd29c0e3ea97396e48d940ee92c597806ecf`. No task pack was used and there is no score. Verify the hash before provisioning. If a later release is adopted, archive its own pin and start a separate results series.

Use the same planner, authority checks, refusal behavior and verification loop as the desktop product. Keep the VM transport separate. Declare any extra observation or action channels. An unsupported platform or missing driver must be reported, never supplied by an operator. Exclude all personal profiles, tokens and live billing services. Score the official tasks using the official evaluator outside the agent process. Run B09 and live spoken interruptions as separate product tests.

Match the code, Python tasks, gated and public assets, mock sites and VM images to the same release. Run a disposable local fixture first. Record reset failures, environment drift and timeouts. Execution-based grading still needs checks for evaluator errors and accidental shortcuts.

## Research worth testing

- [Agent S](https://github.com/simular-ai/Agent-S) explores agent interfaces, grounding and additional inference at test time. Compare a single attempt and multiple candidate runs with separate time and cost budgets.
- [CoAct-1](https://arxiv.org/abs/2508.03923) combines GUI use and programmatic actions. Compare GUI-only tasks with a separately labelled, sandboxed tool-assisted track. Neither model output nor an evaluator should grant a shell.
- [OpenCUA](https://arxiv.org/abs/2508.09123) describes constructing training trajectories and improving longer-horizon reasoning. Test whether a structured record of verified progress helps recovery.
- [UI-TARS](https://github.com/bytedance/UI-TARS) and [Dexter-1](https://huggingface.co/SteelmanLabs/Dexter-1-0.8B) motivate testing specialized visual targeting. Measure abstentions, misses and p95 inference time on the intended hardware. A proposed point cannot authorize a click.

Published scores across different revisions, action budgets, tools and sampling regimes do not form a common leaderboard. Require matched settings before claiming an improvement.

## Six responsibilities, three current workspace crates

Keep the parts independently replaceable. A new crate is justified when its contract and tests can stand alone. Follow the [engineering charter](../AGENT.md) and [architecture decisions](architecture.md).

| Responsibility | Current or proposed boundary | Upgrade test |
|---|---|---|
| Authority | [controller](../crates/controller/src/lib.rs) owns single-use permits, cancellation watermarks, pending effects and reconciliation. | Replay reordered events and unknown outcomes. Keep policy deterministic and independent of model training. |
| Computer use | [computer-use](../crates/computer-use/src/driver.rs) separates display, semantics, actuation, user priority and overlays. A fake backend supports controlled tests. | Exercise mixed DPI, stale controls, ungranted permissions, moving windows and independent result checks. |
| Media | [realtime-session](../crates/realtime-session/src/lib.rs) aligns cursor and PCM samples and keeps one current frame. Native audio and capture live at the platform edge. | Compare acoustic onset to freeze, false interruptions, transcript accuracy and stale frame drops using identical input. |
| Grounding | Semantic controls and visual hints today. A future grounder could return an element, a bounded region or no match. | Compare OSWorld-G target accuracy and held-out absent-target fixtures. Add overlap and precision metrics where annotated boxes exist. |
| Planning | [Desktop planner](../apps/desktop/src-tauri/src/agent.rs) and [realtime codec](../crates/realtime-session/src/gemini.rs) are separate paths. | Use identical goals, evidence and allowed operations. Report independent success, total cost and elapsed time alongside ability to handle a correction. |
| Evaluation | A future recorder could emit versioned events with monotonic time, anonymous task IDs, revisions and outcomes. | Validate redaction, replay and schema compatibility. Never deserialize an action permit from a model, recording or test runner. |

A future OSWorld adapter should translate the guest's screenshots, controls and action receipts into the same driver contracts. Run the same controller and planner. Restrict all effects to the guest. Disclose which signals are available and which are emulated. A Linux VM score cannot certify a native Mac or Windows interaction.

### Diagnose before tuning

Record the current goal, completed subgoals, verified receipts, unresolved outcomes, remaining budget and prior failed attempts. Preserve user corrections separately from evidence supplied by the screen. Use counterfactual replay to isolate where a failure arose.

| Symptom | Controlled experiment |
|---|---|
| “The other one” changes the wrong target | Replay the timestamped cursor and a reference transcript. Check speech recognition and referent resolution separately. |
| A correct label marks the wrong button | Hold the task and semantic tree fixed. Compare raw and refined boxes, display transforms and frame age. |
| A long task loops | Supply the last verified checkpoint and a bounded retry history. Compare completion and step count. |
| A button moved before dispatch | Inject a stale observation. A refresh or rejection may be the correct outcome. |
| An action appears successful but a later step fails | Recheck the actual document, selection and focus. Distinguish a dispatch acknowledgement from verified state. |

Fine-tune only on licensed training data, synthetic variants or explicitly consented, scrubbed examples. Consider supervised adaptation, preference learning or reinforcement learning only after a reproducible failure has been attributed. A correction may reflect a changed preference rather than a bad first answer. Require a separate held-out set and stable end-to-end safety and latency before promoting a candidate. Keep raw personal recordings out of default telemetry.

## Delivery order

1. **M1 · Real spoken workflow.** Prove [B10 document creation](first-task.md) and the reversible, interruptible Finder and TextEdit scenario on macOS. The sample is a regression test. Keep Windows contracts compiling.
2. **M2 · Generalization.** Repeat on Windows and a second app family. Publish gaps by adapter. Add grounding evaluation and an isolated VM driver when the common contract is stable.
3. **M3 · Reliability and performance.** Run matched Verified and V2.1 experiments after obtaining authorized assets. Publish budgets, task counts, full and partial results, costs, failures and operator interventions. Keep a separate spoken suite.
4. **M4 · Consumer delivery.** Qualify selected models on ordinary machines. Test installation, offline behavior, permissions and updates. Mark future training or extension infrastructure separately.

See the [roadmap](../ROADMAP.md) for release gates.

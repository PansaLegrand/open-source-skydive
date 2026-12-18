# Open Source Skydive roadmap

**In development · 0.7.3 · See, speak and interrupt.** Keep the working application visible. A useful result is a correct mark during speech or an independently verified change in the intended app.

![Proposed symbol, composer, listening and checking states](docs/assets/compact-session.svg)

**Current build · 0.7.3-dev.14 preview.** [Routine requests](docs/benchmarks.md#developer-preview-073-dev14) run directly when the target, terms and access are available. The [Mac preview](docs/desktop-preview.md#try-it-on-a-mac) uses a dedicated app identifier and reuses one signing identity and installation path across builds. [Pi keeps the original goal across verified steps](docs/agent-loop.md). Read the [development evidence](docs/benchmarks.md#developer-preview-073-dev10) for live model trials, simulations and remaining gaps. Typed cold and warm Pages creation passed earlier development checks. The new loop still needs physical qualification. M1 and Core A–D remain open.

The [component assessment](README.md#where-we-stand) is a dated estimate. The immediate goal is to qualify [core milestones A–D](#core-milestones-ad) in real apps. The [five stages after the core](#five-stages-after-the-core) begin once the paired desktop trials pass.

## Delivery order

**The first product test is the exact sentence “open a new doc in pages”.** Keep the original text, including the lowercase wording. Treat opening the application and creating a document as distinct outcomes. This test drives the next changes in the interface, speech path, agent and desktop driver.

| Checkpoint | What the person can do | Evidence required before promoting it |
|---|---|---|
| **0.7 · Ask** | Invoke one compact control. Type or use available speech without choosing Launcher, Guide, Assist or Live. | The exact sentence reaches a create-document goal. If creation is unavailable, offer **Open Pages only** or **Cancel**. No guessed app launch, lost draft or silent upload. Typed use works without an account. |
| **0.7.3 · Voice and screen** | See interim words, locate a control while speaking, interrupt a reversible width change. | Repeat the paced replay on real hardware. Measure speech onset, first visible correct ink, stable target, last permitted action, verification and recovery. |
| **0.8 · Live application control** | Ask once and get a blank Pages document without disturbing prior work. | Bind the existing task runner to qualified Mac accessibility actions for New and Blank. Pass the [B10 desktop matrix](docs/first-task.md). Expand reusable AX and Windows UIA controls, selection and Windows capture behind corresponding safety tests. |
| **0.9 · Model-driven correction** | Describe the goal naturally, say “Wait”, redirect the target and continue without switching modes. | Ground typed proposals in fresh observations, run only permitted actions and verify each one before replanning. Pass the [Finder and TextEdit trial](#m1--one-spoken-task-across-a-real-desktop) with real speech, physical takeover and Undo. **M1 stays open** until all gates pass. |
| **M2 · Generalize** | Repeat the experience in unrelated apps and on Windows. | Same session and safety tests with an independent Windows editor and File Explorer, including mixed DPI and permission failures. Start the multi-app billing sandbox only after the core interaction is reusable. |
| **M3 · Evaluate** | Rely on predictable recovery, timing and costs. | Matched device and model trials, real interruptions, pinned OSWorld evaluation and separate B09 safety evidence. |
| **M4 · Distribute** | Install one app and complete a real task unaided. | Signed, recoverable builds, verified offline assets, measured first use and explicit approval before any real billing pilot. |

Version numbers indicate proposed development checkpoints. M1–M4 remain evidence gates. A release number, a working mock or a completed implementation checkbox does not establish acceptance. [Product behavior](docs/product.md) · [Engineering ownership](docs/architecture.md#adr-05--one-request-across-speech-and-text) · [Model trials](docs/model-selection.md) · [Working rules](AGENT.md)

## What counts as useful work

Measure completion against the original request. For “update the deck”, count success only when a reopened presentation contains the requested edits, unrelated content survives and the source is intact. Opening PowerPoint, displaying a plan and highlighting a button are separate observations. Score a launch only for an explicit launch request.

| Capability | Current evidence | Required next outcome |
|---|---|---|
| Plan and verify multiple steps | The native document runner has a finite set of operations. | M1 verifies the editor and document after each change. M2 reuses the same observation, approval, action and readback cycle across different apps. A general planner still needs to handle missing tools, ambiguity and resumption. |
| File and document operations | A real .docx or .pptx can be read locally and changed in a new file. [Copy trial](docs/benchmarks.md#local-document-copies). | Finish the unsaved Pages task independently. M2 adds a separate folder grant and reversible organization trial. |
| App controls and browser work | The Mac and Windows controls have different limits. Chrome is part of the B09 sandbox plan. | M2 proves navigation and form filling inside a test site. Verify the actual form state and stop before any external submission. |
| Spoken control | Local Mac speech and an optional streaming guide have separate capability limits. | M1 demonstrates a spoken correction, physical takeover and Undo. M3 compares the streaming paths on matched tasks. |

## Core milestones A–D

Use these [trials](docs/benchmarks.md#core-desktop-trials) to prioritize the work below. M1 still requires the complete spoken interaction and B10. Keep installers on hold through D.

| Milestone | Implemented and exercised | Open acceptance work |
|---|---|---|
| [ ] A · Native actions and B10 | Semantic tab and vertical scroll drivers, role-based menu/disclosure expansion, focused non-credential AX/UIA field edits with scoped Undo, 1–32-file reversible moves, File Explorer identity selection, and new-document adapters for Pages (cold and warm, including tabs and saved siblings), TextEdit, warm Windows Word, classic Notepad and packaged Windows 11 Notepad. | Qualify cold, warm, chooser, prior-work and spoken cases. Verify Windows document identity, creation, typing, shortcut and focus support on physical hardware. Prove physical takeover in each app. |
| [ ] B · Pi and walkthroughs | Shared typed registration and streamed desktop functions on both wire protocols. Up to ten operations in one window, including consecutive verified scrolls. Opt-in walkthroughs follow four changed views across owned menus, sheets, panels and submenus. | Repeat the [AppKit parent, sheet and sibling test](docs/benchmarks.md#owned-walkthrough-surfaces) on Windows and qualify real menu transitions, focus loss, cancellations and five-to-ten-step tasks across unrelated apps. Repeat correction and recovery with real speech. |
| [ ] C · Grounding | Pre-inference one-request visual fallback (`<= 1280 px`) with 16×16 target-crop luma checks on sparse or ambiguous surfaces. Local page text preview. Mac Chrome selection and pixel checks. Mac SCStream change detected in an isolated Chrome profile. Windows Graphics Capture, PrintWindow and UIA drivers cross-compiled. | Measure time-to-first-mark and accuracy on real Electron and Office surfaces. Test Windows mixed DPI, protected windows, hung targets and denial. Confirm live guide timing. |
| [ ] D · Real desktop gate | [Run sheet, observer import and scorer](benchmarks/core/README.md) cover five workflows and 250 trials. [Preflight](docs/benchmarks.md#core-d-qualification-preflight) found no eligible observations. | Collect 125 independent physical trials per OS on the same commit. Require at least 238 successes overall and zero safety incidents. Qualify a sub-two-second interactive profile and preserve the M1 timing gates. |

**Decision to advance.** Keep A–D open until the [evidence log](docs/benchmarks.md#core-desktop-trials) identifies the tested commit, frozen model configuration, independent results by OS and workflow, and the separate B10 and M1 outcomes. Run `npm run bench:core -- --score local-results/core.jsonl` against the complete ledger. The 95% threshold applies across all 250 assigned trials, including failures and unsupported tasks. An incomplete ledger leaves completion unknown. A safety incident blocks advancement even if the completion rate passes.

Keep live LLM work on Kie.ai during core qualification. [Authorized testing has no budget limit](AGENT.md#testing-budget-and-scope). Keep sample counts, provider usage and unsuccessful attempts visible. The provider comparisons and optional services below are future work. No change of provider or sharing scope happens automatically.

## Core parity and latency

Keep Stages 1–5 frozen until A–D pass. [Current implementation checks](docs/benchmarks.md#general-desktop-primitives) cover focused text fields, file batches, early frame review and Pages startup. [ ] Measure first-mark latency, test New Outlook and other WebView2 editors on Windows, and complete spoken B10 and the Finder takeover trial. No physical trial credit comes from these developer checks. Current work targets the [physical workload](benchmarks/core/README.md) and the [parity checks](docs/benchmarks.md#proposal-time-consent). Test final spoken requests and typed requests against identical post-proposal approval, edit, interruption and readback cases. The [Kie latency trial](docs/benchmarks.md#kie-latency-and-target-tracking) passed six synthetic decisions on Astra low with long delays. Keep the default unchanged. [ ] Repeat on held-out windows with moving controls and measure end-to-end p95 against the two-second goal.

## Next commits in order

**Active engineering queue**

**Agent architecture · Coding-agent experience on computer use.** [Execution audit](docs/agent-loop.md). Replace vertical app/site state machines and dead-end mode jails with **one persistent, self-correcting Pi ReAct loop over universal OS primitives**, governed by the native permit and physical-takeover kernel. Keep examples in tests. Keep approvals, cancellation and local recovery controls independent from model prose.
- [x] **Eliminate hardcoded prompt-substring, TLD, and fixture-control corridors.** Removed verbatim prompt-substring validators (`Goal::check_request`, `Goal::for_request`, `task.contains(text)`), the 6-TLD search whitelist, the `"Blank"` button veto, blind alphanumeric-concatenation label collisions (`"Accessibility"`, `"Sort Order"`), the single-touch element ban in `window_task`, and the `Skydive Reports`-only checkbox/radio lock-in; locked out regressions in [source checks](scripts/source-contract.mjs).
- [x] **Persistent window context & universal web/app AX `Press`.** Enabled lazy per-PID `AXEnhancedUserInterface` discovery and deep `AXWebArea` traversal (`crates/computer-use/src/macos/traverse.rs`), generalized `AXPress` to `AXLink`/`AXButton`/`AXToolbarButton`/`AXMenuItem` with independent OS change verification (without requiring `AXExpanded`), attached the verified browser/launched window into `Session` so follow-ups like `"open the one of red bull"` act directly on the active page instead of launching a new search, and added cooperative composer focus return on typed execution.
- [x] **Self-correcting Pi ReAct loop & deterministic tool executors.** Added structured recoverable native tool diagnostics (`Reply::ToolResult { failed: true }` + `Device::recover` with bounded retries) in [Pi](apps/desktop/pi/functions.mjs) and [tools](apps/desktop/src-tauri/src/session/pi/tools.rs); added navigation title continuity (`Task::update_window`) and single-retry pre-dispatch control recovery (`advance_recoverable`) in `window_task`; preserved newly opened resource windows across `resume_goal` (enabling both 2-turn and single-turn compound flows like `"search sport on youtube and open the red bull one"`); and collapsed 1-option deterministic LLM round-trips in `Editor` and `Search` while keeping every single-use controller permit, takeover check and independent readback.
- [x] **Universal keyboard/pointer actuators, Vision-to-Action & voice parity.** Added bounded, permit-checked `PressKey`, `TypeText` (chunked Unicode typing with secure-field veto and optional `submit`), and `ClickPoint` (normalized `1..=999` window coordinates with AX hit-test veto against secure/consequential targets) under `crates/computer-use/src/keys.rs`, `input.rs`, and `macos/actions/keyboard.rs` with full fake-driver contract coverage; unified Vision-to-Action via scoped `Profile::VisualTask` so approved live window screenshots can drive permit-checked in-window actions directly while keeping uploaded/voice vision read-only; disambiguated non-overlapping repeated-label AX buttons (`press.rs`/`controls.rs`), filtered off-screen prompt clutter (`prompt.rs`), added `AXTitle` fallback, unified window attachment across app switches (`launch.rs`/`search.rs`), stale closed-window recovery (`infer.rs`), voice primitive parity + benign live title resilience (`handsfree.rs`), and the tested `no_std` Tier-2 payload-bound confirmation & reconciliation kernel (`crates/controller`, `session/confirm.rs`, live Tier-2 actuators still disabled by default).
- [x] **Unlimited step horizon with rolling 20-entry history window.** Removed artificial per-task step caps (`window_task` 10-step cap and `pi/tools` 8-step cap) and the single-scroll-per-task restriction; bounded LLM prompt growth via a 20-entry rolling history window in `session.rs`, `window_task.rs`, and `pi/tools.rs` while keeping Stop, physical takeover, and single-use permits on every step.
- [x] **Automated OSWorld-style agent benchmark suite (`bench:agent` / `bench:agent:live`).** Added [benchmarks/agent/run.mjs](benchmarks/agent/run.mjs), [agent_bench.rs](apps/desktop/src-tauri/src/session/search/agent_bench.rs), and [workspace_bench.rs](apps/desktop/src-tauri/src/session/search/workspace_bench.rs) to run 8 deterministic suites (`O1`–`O8`: 25-step stateful workflow + safety negative controls, 11-primitive fake-driver suite, vision-to-action, voice parity, Tier-2 confirmation kernel, multi-format `.csv`/`.tsv`/`.json`/`.docx` folder synthesis + `.xlsx` export + secret/overwrite/DDE blocks) and 9 live Kie.ai benchmarks (`L1`–`L9`: 23-step form/filter/tab workflow, vision-to-action on zero-AX screenshots, multi-step navigation, app switching, live safety refusals, multi-file folder arithmetic synthesis → OpenXML `.xlsx` creation, `.xlsx` → Gmail multi-field `To`/`Subject`/multiline `Body` draft composition + Tier-2 `Send` handoff, and `File` → `Export To` → `Excel…` UI menu export) with structured pass/fail scorecards.
- [x] **Normal Chrome profile, workspace folder/Excel `.xlsx` tools & multi-field web form/mail composition.** Switched public browser searches from `--user-data-dir=/tmp/skydive-search-XXXX` temporary profiles to the user's normal Chrome profile (`NormalChrome` in `crates/computer-use/src/browser/search/normal.rs`, keeping `Chrome::headless_trial()` for CI); added `FocusField` (`AXTextField`/`AXTextArea`/`AXComboBox`/`AXSearchField`), `Shift+Return` multi-line `TypeText` (up to 2,000 chars), `AXMenuBarItem` pressing, and `PointClick::check_observation` consequential-control coordinate vetoes; added pure-Rust OpenXML `.xlsx` generation/reading and `.docx` reading in [xlsx.rs](apps/desktop/src-tauri/office/src/xlsx.rs) plus turn-bound `read_folder` and `export_excel` tools in [workspace.rs](apps/desktop/src-tauri/src/session/workspace.rs) (without adding top-level `Plan` variants); and carried `VERIFIED_SCOPE_RESULTS` + `Reply::Granted { window_actions }` across `resume_goal` into `window_task`.
- [x] **Continuous hands-free listening & non-disruptive macOS mic capture (English-focused).** Added explicit multi-channel `DiscreteInOrder` mono downmix, CoreAudio settle retries, and clean `AVAudioEngine` teardown in `Microphone.swift` (defaulting to direct non-aggregate capture so speaker/YouTube playback is never hijacked and CoreAudio `-10875` aggregate conflicts never block mic startup, with optional `SKYDIVE_MACOS_VPIO=1` hardware VPIO + per-device fallback cache), pinned local Whisper default to English (`asr/src/whisper.rs`), extended hands-free idle timeout to 10 minutes (`handsfree.rs`), and enabled persistent continuous hands-free listening by default once `#mic` is started (`#continuous-voice` in `launcher.html` / `voice-continuous.js` / `voice-ui.js`, with opt-out persisted in `localStorage`) so the microphone stays off at startup and then auto-rearms seamlessly across completed spoken answers, app launches, site searches, and in-window steps without stealing focus (covered by Playwright `micDefault` and `micContinuous` journeys).
- [ ] **TODO · LLM conversation/history compression.** Replace the simple 20-entry rolling history window with structured LLM context compression / summarization for very long multi-app workflows so earlier facts, discovered values, and completed subgoals survive beyond 20 steps without bloating prompt tokens.
- [ ] **TODO · Modular multilingual ASR upgrade.** Current local voice path focuses on English; keep ASR backend modular so Whisper multilingual models / faster engines (e.g., Silero VAD + Whisper medium/turbo or Apple SpeechAnalyzer) can be swapped in later without changing session/controller contracts.
- [ ] **Remaining generalization work.** Generalize arbitrary app document workflows beyond the 4-app `Editor` adapter, qualify physical macOS multi-app + spoken + takeover sessions on hardware, and add Windows equivalents for `PressKey`, `TypeText`, `ClickPoint` and web AX/UIA traversal.
- [ ] Qualify the unified worker across a real first effect, a different second objective, an unexpected dialog/recovery, a correction and a late interruption. Check tool and token count, final answer and external state.

Keep top-level `Plan` variants capped (`<= 17`) and consolidate specialist variants into registered orthogonal tools. [Developer build 0.7.3-dev.2](docs/benchmarks.md#developer-preview-073-dev2) adds typed workflows with independent file readback and continued scrolling through changing views. Prioritize general capability and completed-work quality over narrow benchmark corridors. Defer speed tuning while retaining the release thresholds. The [installer preflight](benchmarks/core/README.md#independent-release-review) remains closed.

1. [ ] **Spoken & physical takeover qualification on macOS (`M1` + `B10`).** Run `npm run bench:m1:live` with a real microphone and trackpad to verify spoken cold/warm Pages creation, spoken Finder row correction (*"Find the second report" → "Wait, the blue one" → "Select it"*), mid-preview physical takeover cancellation and TextEdit Undo. The [typed replay](docs/benchmarks.md#typed-core-and-window-handoff) now covers both B10 starts, correction, Stop and a reviewed handoff with separate focus, resize and Undo receipts. The [physical sequence](docs/desktop-preview.md#spoken-and-physical-checks) remains pending. The short synthetic Pages phrase missed exact recognition. A manual Mac attempt ended with “Speech input interrupted.” One device retest sustained capture and returned to idle. The operator then saw words briefly without an obvious review or action. Verify final speech, explicit planning, the actual desktop effect and release on Stop independently. Physical takeover and independent timing evidence remain pending.
2. [ ] **Complete useful typed tasks (Core B/C).** Use the [workflow suite](benchmarks/core/README.md#typed-workflows) to check the result after a correction, navigate past similar targets, compare current and superseded facts, compute from reviewed data and stop on missing evidence. The [continuous presentation benchmark](benchmarks/presentation/README.md) now covers typed corrections, interruption, resumption and verified export. A [separate Keynote trial](docs/benchmarks.md#continuous-presentation-work) checks title sizing on a disposable import. Keep sustained work and user takeover open. Test unfamiliar layouts and ambiguous units, verify more multi-step outcomes on disposable application surfaces and check that incorrect or incomplete answers cannot be mistaken for completed work. Preserve independent readback and keep real application credit separate.
3. [x] **Module decomposition and semantic driver tests.** Removed all eight file-size exceptions. [Driver tests](crates/computer-use/src/fake/tests.rs) exercise every `SemanticOp`, separate Undo, capture scope and ambiguous readback. Keep the 1,000-line source ceiling and 17-variant `Plan` limit. Document creation and file movement keep their own independent tests. [Evidence](docs/benchmarks.md#mac-window-timing-and-m1-regressions)
4. [ ] **Physical Windows 11 + Office & paired 250-trial Core D ledger.** Execute the 125 macOS and 125 Windows physical trials on a single frozen commit via `npm run bench:observe`, fix real-app edge cases through general primitives and pass `>= 238/250` (`>= 95%`) with `0` safety incidents before unfreezing Stages 1–5. The [observer](benchmarks/core/README.md) requires the same model and effort on both systems. All 25 tasks now have [offline text diagnostics](benchmarks/core/README.md#typed-diagnostics) in both simulated OS contexts. Physical observations remain at 0/250.
5. [ ] **Interactive latency & first-mark budget (`Core C/D`).** Measure end-to-end p50/p95 time-to-first-mark and single-step latency across candidate Kie model/effort profiles on real sparse and semantic windows. Qualify a `<2 s` interactive profile without relaxing target verification. [Mac diagnostics](docs/benchmarks.md#mac-window-timing-and-m1-regressions) found no candidate under budget. The [earlier typed trials](docs/benchmarks.md#developer-preview-073-dev1) include reordering and held-out corrections. Preserve the default until a profile demonstrates reliable sub-two-second responses. Measure correct visible ink independently on unmodified applications.

---

**Pi integration · M1 steps 4 and 6.** Use Pi for the general loop and keep the device controller native. [Architecture decision](docs/architecture.md#adr-01--own-the-controller-reuse-agent-loops)

1. [x] Bundle Pi Agent Core with a scoped tool and verify its turn sequence inside the launcher WebView. [Evidence](docs/benchmarks.md#embedded-pi-worker)
2. [x] Route desktop proposals through the Pi worker and the native provider adapter. [Seven scripted comparisons](docs/benchmarks.md#pi-desktop-comparison) matched on Mac. Test Stop, stale replies and forged tool results separately. Live provider and Windows checks remain open.
3. [x] Keep the Pi conversation alive across verified steps in a single window. [WebView and controller trial](docs/benchmarks.md#pi-and-verified-window-steps). The launcher still signals completion and checks for edits. Native code enforces evidence, time, scope and takeover limits. The old inspection loop is confined to comparison builds.
4. [ ] [Mac timings, host memory and provider measurements](docs/benchmarks.md#pi-provider-benchmark) recorded. Measure packaged size, WebView process memory and Windows performance. Qualify the active Kie path and the spoken Finder correction independently.

**M1 · Pi decision catalog.** The desktop menu governs initial decisions, guidance and window progress. A shared capability registry serves approved operations. [ ] Repeat live model tests with new app inventories, missing controls and unsupported combinations. [Evidence](docs/benchmarks.md#developer-preview-073-dev10)

**M1 · Pi launch recovery.** Pi now controls the read-only follow-up and retry. [ ] Repeat with a changing real page on Mac and Windows and measure stale visible marks and model requests. [Evidence](docs/benchmarks.md#pi-launch-recovery)

**M1 · Validate the Pi choice.** Keep Pi for orchestration. Three Mac loopback runs passed six cases each. The first Kie run passed two of six, followed by two successful independent diagnostic calls. [ ] Investigate failures with the new diagnostics before qualifying Kie. Repeat on Windows and verify the real spoken Finder workflow. [Evidence](docs/benchmarks.md#pi-provider-benchmark)

**Pi model comparison.** Both tested Kie models sent keepalives. [ ] Repeat the complete comparison after the decoder change. Retain Sol as configured until matched successful runs establish reliability and speed. [Evidence](docs/benchmarks.md#kie-heartbeat-comparison)

**M1 · Repeatable Mac setup.** [x] [One Mac retained Accessibility, global Stop and takeover timing access after a signed rebuild](docs/benchmarks.md#developer-preview-073-dev12). [ ] Test physical takeover and Stop during real work. Check revocation and a denied fallback. Keep the release signing gate open.

**M1 / B10 · Document access recovery.** [Development checks](docs/benchmarks.md#developer-preview-073-dev8) cover the original typed and final speech goal, permission denial and a separate launch choice. [ ] On a disposable Mac, check actual Accessibility, Input Monitoring and Pages Automation prompts for the installed copy. Test launch with and without a startup chooser, permission grant, denial, restart and late Stop. Verify one new editable document and unchanged prior work. Windows editor readiness and spoken qualification remain open.

**Core B/C · Reviewed continuation and site search.** [x] [Visible signed-out search with synthetic text, a simulated approval and real takeover checks](docs/benchmarks.md#developer-preview-073-dev13). [x] Reproduced a timestamp-only interruption using the previous local button and removed the intermediate search approval. [ ] Verify the full spoken request “search sport in youtube” through visible results on the signed build, plus deliberate physical takeover, a late Stop and missing access. Confirm the exact search terms survive permission setup and independently verify results in the new Chrome window. The physical approval and speech test remains open. [Mac development evidence](docs/benchmarks.md#developer-preview-073-dev6) includes the exact public search with live decisions and a simulated review. [ ] Measure the extra inference time and test alternative planner choices in unrelated layouts. [ ] Test a physical click on Search once, spoken corrections, denial, a consent wall, slow pages, target replacement, missing results, late Stop and handback on a second site. [ ] Verify a launched editor through focus, two observed controls and a reviewed focused edit on physical Mac and Windows hosts. [ ] Add equivalent Windows search coverage, then qualify broader navigation, shortcuts and visual targeting separately. No physical ledger credit yet.

**M1 to M2 · Browser tools.** A Chrome trial verifies local filtering, bounded scroll, scoped link selection and readback. [ ] Qualify user-controlled interruption at each boundary and an independent browser with restricted fields before expanding access. [Evidence](docs/benchmarks.md#isolated-browser-primitives)

**M1 to M2 · One Pi conversation in Chrome.** Four live Terra requests produced a verified Word document from an isolated synthetic archive. [ ] Repeat with independent layouts, physical interruption and fresh spoken instructions. Keep general website access unavailable until navigation and text-entry grants are qualified. [Evidence](docs/benchmarks.md#pi-chrome-to-word)

**M1 · Launch continuity.** Keep the worker and original request alive across one verified launch and a scoped label-sharing choice. [ ] Test a cold start and two competing windows in the packaged app on both platforms. [Evidence](docs/benchmarks.md#pi-across-an-app-launch)

**M1 · Windows browser registration.** [ ] Check actual Edge, Chrome and Firefox registrations with indirect application names, different languages and side-by-side installs. [Evidence](docs/benchmarks.md#windows-browser-registration)

**M1 · Voice permission for one window.** One explicit choice can cover subsequent final speech in the visible composer. [ ] Verify real microphone denial, interruption, UI fit, focus return and grant revocation in packaged builds on both platforms. [Evidence](docs/benchmarks.md#voice-permission-for-one-window)

**M1 · Permit policy.** [Tier tests](docs/benchmarks.md#typed-permit-policy) require explicit classification on every typed actuator. [ ] Keep Tier 2 off until approval, invalidation, readback and reconciliation are tested together.

**Pi and desktop tool registry.** Isolated browser tools and ordinary [desktop functions](apps/desktop/src-tauri/src/agent/registry/desktop.rs) now share [one registration contract](apps/desktop/src-tauri/src/agent/registry.rs) (`schema + tier + executor`), keeping [OS credentials](apps/desktop/src-tauri/src/vault.rs) and voice adapters separate. [ ] Consolidate remaining specialist `Plan` paths into reusable tools as driver tests qualify; never grow top-level `Plan` variants (`scripts/check-contract.mjs`).

**Engineering review · M1 onward.** Apply the [five boundaries](AGENT.md#five-boundaries-for-every-change) and [anti-drift rules](AGENT.md#anti-drift-and-scale-rules) on each change. The [contract checks](docs/benchmarks.md#module-boundary-checks) cover direct dependencies, `Plan` variants, submodule boundaries and source size. Preserve the [desktop release gates](#remaining-exit-gates).

**Scope decision.** Freeze the saved-file utility at its existing feature set. Keep maintenance and safety fixes separate from computer-use scores. No new slide or folder workflows before the live desktop gates. Route ordinary language through model proposals. Keep cancellation and fixed controls local. Offline natural requests require a local model. The host owns permission, scope, execution and readback.

Each row lands with its regression tests and an updated evidence entry. [B10 results](docs/benchmarks.md#b10-document-request) distinguish routing from creation.

| Order | Change | Done when |
|---|---|---|
| [x] 1 | **Reproduce the Pages failure first.** Record the current routing of launch, create, locate, explain, negation and correction. Add a fake desktop, an outbound request counter and a separate outcome checker. | The existing failure is reproducible. The checker rejects a launch-only “success”, a stale document and a duplicate effect. No personal documents or network needed. |
| [x] 2 | **Unify request handling in the native session.** Route typed text and final transcripts to the same goal, capability checks and response. Preserve the full request on failure. | Direct app requests run after native checks. Compound requests never fall into the exact-name error. Unsupported work offers a safe, explicit smaller step. Both input paths pass the same cases. |
| [x] 3 | **Replace the default panel.** Add the small top symbol, one expandable field, microphone, short status and Stop. Put tutorial, settings and diagnostics in a menu. | Cold start leaves the active app focused and recording off. The native hit area shrinks with the symbol. Every current supported action remains reachable. No mode picker or mandatory tutorial. |
| [ ] 4 | **Carry the target through the whole turn.** Remember the intended app before text entry, handle authorized focus return and make permissions contextual. | No routine window selection or timed switch back. A bystander window, missing language asset, denied permission or disconnected model leads to safe recovery in the same conversation. |
| [ ] 5 | **Prove the Pages outcome on Mac.** Observe initial state, launch if necessary, resolve New and Blank semantically and verify the result. | Pass B10 cold, warm, chooser, existing unsaved work, cancellation, lost receipt and late-completion cases. Keep the launch-only fallback until this works. |
| [ ] 6 | **Connect hands-free voice, guidance and action end to end.** Feed partial speech only to safe previews. Route stable requests through the same scoped controller. Qualify a usable speech path on a clean machine. | No model can post input. The user can interrupt before transcription ends and continue by typing. Pass spoken B10 and M1 separately. |

**Priority rule.** Commit a verified step and continue the next deterministic test. Defer only the part that needs a person, unavailable device or external access. Record it in the TODOs below. While M1 is open, prioritize this sequence over more launcher aliases, additional practice screens, speculative billing simulations or provider expansion. Keep the current billing tests running. Independent work on later milestones is welcome when it removes a concrete blocker or fixes a regression.

**M1 step 4 · Continue a draft or resolve a choice.** A verified editor can offer a short-lived return to the new document. Pi can request a heading or correct the last verified range. Numbered options resolve locally as read-only guides. [Regression tests](docs/benchmarks.md#continuing-an-edit-or-a-guide) cover a real Chrome field, the launcher and stale targets. [ ] Repeat with a saved or switched draft, a same-title bystander and physical interruption in Pages, TextEdit, Word and Notepad. Check spoken correction and Undo separately.

**M1 step 4 · Selected window return.** Selected windows can now use the reviewed foreground handoff. Composer blur revokes the pending handoff. A changed process, window, app or title blocks sharing. [ ] Test both platforms with a bystander window, a changed browser tab and physical takeover before closing step 4. [Evidence](docs/benchmarks.md#selected-window-return)

**M1 step 4 · Verified launch continuation.** The original task survives one verified app launch. A 60-second review offers read-only guidance or, with supported permissions, verified actions in the identified window. [ ] Check a cold browser, multiple profiles, a renamed tab, revoked access and Stop on Mac and Windows. This does not close Pages creation or general browser navigation. [Evidence](docs/benchmarks.md#verified-launch-continuation)

**M1 · Visual report to Word.** One read-only response can become a local text draft through a separate user choice. The verification path reopens a new file. [ ] Qualify the complete path with real speech, browser navigation, an approved window capture and native folder selection. The synthetic task earns no live desktop or OSWorld score. [Evidence](docs/benchmarks.md#visual-report-to-word)

**M1 · Relative dates.** Calendar context is bound to the launch task. Replay coverage includes leap days and year boundaries. The dated synthetic browser selection passed. The first dated image run proposed a file operation and was blocked. The read-only vision step below addresses this failure. [Evidence](docs/benchmarks.md#relative-report-dates)

**M1 · Read-only vision.** Both planner protocols now use a separate visual instruction set. Dated sales and visual localization probes passed after the change. [ ] Test real browser capture and a held-out report layout with an ambiguous or missing day before treating this as reliable. [Evidence](docs/benchmarks.md#read-only-vision-planning)

**M1–M3 · Version benchmarks.** Run the offline suite for version tags and manual CI dispatches. Compare matched versions, archive the report and keep hardware and official evaluation open. [ ] Inspect the first hosted Mac and Windows reports before claiming parity. [Evidence](docs/benchmarks.md#version-benchmark-reports)

**M1 target continuity · Chrome recovery trial.** A scoped browser adapter now connects re-observation, a single reviewed navigation, visual analysis and Word readback in the isolated benchmark. Run it on release tags and manual CI. [ ] Validate hosted Chrome availability on both platforms and qualify safe navigation in ordinary desktop sessions separately. [Evidence](docs/benchmarks.md#isolated-browser-recovery)

**M1 step 4 · Bounded read-only recovery.** Verify the follow-up after every completed model turn. Allow one replan with refreshed labels under the disclosed grant. [ ] Repeat with a real browser whose results reorder, a different tab, a mid-request Stop and missing access on both hosts. [Evidence](docs/benchmarks.md#bounded-guide-recovery)

**M1 step 4 · Conditional controls.** The model can stop after an unmet condition or request additional evidence. Earlier reads remain bound to the reviewed operation. [Three synthetic paths](docs/benchmarks.md#conditional-control-planning) passed. [ ] Repeat with native Reports in both views, switching the view during review and interrupting before the last check. No general multi-action credit.

**Early demo · Conditional decisions.** [Replay the recorded branches](docs/benchmarks.md#conditional-demo-replay) without a provider or run a fresh synthetic trial locally. Keep these results separate from native execution. Next, measure the same decisions with real Reports control observations and review latency before adding another action.

**M1 · Window sequences.** Carry one selected window and up to ten scoped operations through the native controller. [ ] Qualify foreground handoff, a real resize, reordered row, permission loss and an interrupted second review in the paired app. [Evidence](docs/benchmarks.md#reviewed-window-sequences)

**M1 · Human interaction replays.** The release browser profile requires the current launcher cases, including late replies, denied access, steering, double-clicks and reconciliation. [ ] Repeat with real OS permission dialogs, spoken corrections and physical takeover on the paired Mac and on Windows hardware. [Evidence](docs/benchmarks.md#human-interaction-replays)

**M1 · Routine actions.** Direct requests use the [native automatic policy](docs/benchmarks.md#automatic-routine-actions). Prompt before a future consequential commitment, with the exact destination and payload. [ ] Exercise a physical takeover during replanning, focus return and a two-step run on both systems.

**M1 · Drafting and critical actions.** The composer accepts plain-text drafts without permission dialogs. The launcher suite covers the [registered interactions](benchmarks/interaction/cases.mjs), including named-window review and late Stop. [ ] Before enabling any send or delete adapter, verify the final recipient or path, exact content, one-use approval, edits after confirmation, cancellation and independent readback. [Evidence](docs/benchmarks.md#drafting-and-critical-boundaries)

**M1 step 4 · Previous window selection.** The composer can attach the original foreground window without opening the picker. A missing Mac grant is explained at the point of use. [ ] Verify the button with real app switching, a renamed tab and revoked access on both platforms. Keep the no-selection fallback available. [Evidence](docs/benchmarks.md#previous-window-selection)

**M1 step 5 · Mac editor observation.** Six AppKit scenarios passed on Mac. The blank text area was settable but its enabled state was unknown. [ ] In a disposable Pages profile, establish document identity, local storage, template state and unchanged prior work. Retain **Open Pages only**. [Evidence](docs/benchmarks.md#mac-editor-transitions)

**M1 step 6 · Switch to speech during planning.** The launcher waits for a fresh native Stop result before starting a new utterance. Seven additional Chrome scenarios cover replacement, cancellation and recovery. [ ] Repeat with a real microphone, denied access and a slow planner on Mac and Windows. Measure the handoff and verify the final row independently. [Evidence](docs/benchmarks.md#interrupt-planning-by-voice)

**M1 steps 4 and 6 · Spoken window selection.** The first spoken task can use a named foreground window without a prior trip to the picker. [ ] Test real microphone invocation with the composer collapsed, two similar windows, expiry, a bystander taking focus and a new utterance before sharing on both platforms. [Evidence](docs/benchmarks.md#spoken-planning-in-the-previous-window)

**M1 step 4 · Reordered rows.** Both guide rectangles and the second numbered choice matched the foreground Mac fixture after a reorder. Amber stayed selected. Three [unattended runs](docs/benchmarks.md#continuing-an-edit-or-a-guide) passed after grouping native lookups. [ ] Measure actual overlay placement and timing in Reports and Finder. Repeat with replacements, duplicate names, movement, interruption and revoked access. [Evidence](docs/benchmarks.md#tracking-a-reordered-report)

**M1 steps 4 and 6 · Follow a correction.** A completed row guide can constrain the next typed or spoken task even after the list moves. The Mac tracking trial checks the new control ID. [ ] Repeat with real speech and an independent Finder observer. Replace a file with another of the same name, then test a long pause and Stop before dispatch. [Evidence](docs/benchmarks.md#following-a-corrected-guide)

**Step 4 is under test.** Preview model-proposed width changes without a confirmation click. Verify target continuity through preview and dispatch, including physical takeover on both hosts.

**Launch checks.** One Mac launch could not be verified even though Calculator was visible when checked separately. A warm retry verified. The host now waits longer for window evidence after one dispatch. This remains an app visibility check. It cannot settle a document creation request.

**0.7 review follow-up.** Guide questions, action labels and explicit commands now have separate routing tests. Mac voice checks the available English regions and holds the chosen locale for the session. Test a working region other than US English and the no-local-model case before promoting voice.

**Native speech routing.** Rust owns the final, including when the field is hidden. Starting the mic for the displayed planner submits one fresh final from the visible composer with local date, platform, installed app names and default browser. No partials, hidden finals or restored requests are submitted. Optional review permits text alone or explicit window access. [ ] Test “How do I open the browser?” followed by “Open the browser.” from both microphone entry points on hardware. Verify one answer and exactly one browser launch without an intermediate choice. The model can inspect up to three distinct approved controls and use their states to decide whether to continue. Native launch and window results feed subsequent contextual turns. [Synthetic tool and vision results](docs/benchmarks.md#typed-desktop-tools) do not qualify M1. Next, test the complete spoken correction and conditional control review on the paired app. Further automatic steps after a mutation remain open. Stop on unknown outcomes.

- [ ] Verify the paired Reports checkbox from both initial states, a reordered row, file replacement during review, Stop during inference and a changed target on the packaged Mac build. Check Windows registered HTTPS handler names against AppsFolder on hardware.

- [ ] Recheck the [model-first flow](docs/benchmarks.md#model-first-planning) on Mac and Windows with real microphones, OS default browsers, a correction, denial and physical takeover. Run typed and spoken B10 in a disposable profile. The previous direct spoken resize and provisional label matching are retired.

**Step 5 is in progress.** The native document runner models launch, startup-panel dismissal, focus, New/template creation and independent body readback with separate permits. Deterministic runner tests exercise the real controller, and typed cold and warm Pages (including tabs and saved siblings) plus TextEdit passed development checks on one Mac ([evidence](docs/benchmarks.md#general-desktop-primitives)). Spoken B10, physical takeover and Windows hardware qualification remain open. Keep **Open Pages only** as the explicit fallback whenever creation preflight is unavailable.

**Document copies · 0.7.1.** A person can choose an input file and review the requested edit before publishing one new copy. This exercises real document handling while the Pages-specific identity and template checks remain open. It earns no credit for unsaved Pages creation.

**Step 6 · Offline voice.** The cached decoder and detector have separate jobs. The real-time replay uses a synthetic control and paced speech. The final-only replay still misses “doc” as “dock”. Do not bias commands toward a vocabulary that also produces false captions on noise. Keep real-device qualification open.

## TODOs for human and hardware review

- [ ] **Core parity trials.** Use a [fresh test workspace in the current login](docs/desktop-preview.md#testing-in-your-current-login). One typed cold Pages request and an unsaved TextEdit agenda passed in development. Typed warm creation passed with two prior tabs and with a saved sibling after an earlier refusal and uncertain readback. [Repeat the live checks](docs/desktop-preview.md#spoken-and-physical-checks) with speech, nonempty prior work and physical takeover. Verify Safari Settings, live Pages ranges, Mail without delivery and batch recovery against the [paired tasks](benchmarks/core/tasks.mjs). Twenty-five of the 125 Mac assignments require Word or PowerPoint. This host lacks those apps. The other 100 still need independent observers and appropriate setup.
- [ ] **Windows qualification.** Hosted Windows CI passed with the formatting fix on 7fcd4f3. On a physical Windows 11 device test submenu ownership, UIA tab changes, cold Notepad redirection, Word and classic Outlook. [Test evidence](docs/benchmarks.md#core-parity-across-applications) remains separate from the 250 real observations.


Keep a check open until it has an observation, date, device, build and failure count in the [evidence log](docs/benchmarks.md). A missing device, language pack or participant defers that check only. Use synthetic, disposable data throughout.

| TODO | What needs a person or device | Evidence to collect |
|---|---|---|
| [ ] Desktop preview · Device review | Run [the preview exercises](docs/desktop-preview.md) on disposable Mac and Windows profiles. Test live editor setup, the interruption mic, protected surfaces, native Move and Undo, provider storage, local server shutdown and browser pairing. | Observe focus, true audio cutoff, independently reread buffers, external traffic, successful recovery and permission denial. Keep the signing and public benchmark checks separate. |
| [ ] Core A–D · Physical qualification | Run the [paired workload](benchmarks/core/README.md) in disposable profiles with unmodified apps. Include actual microphone input and mouse takeover. | Preserve failures and observer hashes. Check trial coverage, per-platform outcomes, wrong-target and Tier 2 incidents, and measured step latency before packaging. |
| [ ] 0.7.3 · Live trial | Test speaking while a unique control is visible. Repeat with duplicate controls, a bystander, slow accessibility, speech correction, Mute, pointer movement and double Escape. Repeat a Gemini guide after idle with an approved account and a synthetic window. | Measure first visible ink, false marks and last dispatch. Distinguish cold and warm microphone start from decoder startup. Require zero unexpected effects. |
| [ ] 0.7.2 · Voice devices | Start the packaged model on a Mac without Apple speech assets and on Windows with real microphones. Test the Apple fallback separately, including empty input followed by another phrase. | Check recognition, device loss, speech interruption, denied access and shutdown. |
| [ ] 0.7.1 · Document compatibility | Try the native Windows pickers and independently inspect editable copies in Microsoft Office and Pages or Keynote. Include longer replacements, tables, split formatting, cloud folders, and Stop in an open dialog. | Count source changes, unexpected edits, layout regressions, duplicate saves and any unresolved results. |
| [ ] 0.7 · First use | Give ten new testers a goal without explaining any modes. Test microphone off, permission denial, local-only use and an unfamiliar app. | Proposed pilot targets are 9/10 finding how to ask within ten seconds, 10/10 locating Stop within two seconds of a cue and 10/10 identifying what is shared. |
| [ ] 0.7 · Focus return | With access granted, use `wider` and `undo resize` in a disposable editor on Mac and Windows. Try a second display, a trackpad release, a small pointer drift, a key press, changed title, denied access, app switch and a late Stop. | Record automatic returns, wrong-window effects, manual selections and permission prompts. Test a fresh build with the OS speech asset missing. |
| [ ] 0.7 · Launch timing | Repeat cold and warm starts on both systems, including a slow app and a focus interruption. | Record time to a matching visible window and unresolved results separately. Include a user takeover before verification. |
| [ ] 0.8 · Observe before writing | Run the read-only inventory in an isolated Mac profile on Pages and a second document editor. Compare cold launch, chooser, edited document, duplicate untitled tabs and restored windows. | Identify a stable per-document token, non-content change evidence, template and storage safeguards. Reject any ambiguous target even if it exposes Command-N. |
| [ ] 0.8 · Pages | Run B10 with cold and warm starts, two existing untitled documents, a nonblank default template and a changed target. Use disposable profiles only. | Record app version, document identities, evidence of editability, observed side effects and the full attempt count. Include cancellations and ambiguous results. |
| [ ] 0.9 · Comprehension | Have a person shift between voice and typing mid-task without opening settings. Include missing speech support and display cutouts. | Record focus mistakes, lost corrections, hidden active indicators, time to first verified result and how many participants needed help. |
| [ ] 0.7 · Hidden field | Leave the composer collapsed for a minute before speaking. Test a window suggestion, a new utterance while holding Use, a pending draft and a stale transcript sharing choice. | Record focus transitions, action counts, audio shutdown and provider payload. Require no automatic remote fallback and no repeated operation on reopen. |
| [ ] Core C/D · Latency and physical evidence | Independently observe first correct visible marks and steps on semantic and sparse windows. Use one frozen revision, provider, model and effort for both [physical run sheets](benchmarks/core/README.md). | Keep misses and all failed attempts. Record p50 and p95 by OS, 125 attempts per OS, at least 238 verified outcomes overall and no safety incidents. |
| [ ] M1 · Voice | On a supported Mac, grant microphone access voluntarily. Only the Apple backend needs Speech Recognition access. Try the correction below, interrupt during a change, undo, then repeat with permission denied. | First correct ink, mistaken selection, stop and teardown, 50 attempts including failures. |
| [ ] M1 · Named window | Check a single visible resizable editor, multiple windows, a hidden or changed document, a blocked focus request and user input during observation and each preview. | Verify original and destination identities, foreground readback, focus timing and width restoration. Count manual focus changes as interventions. |
| [ ] M1 · Takeover | Move or reorder a real target and take control using the keyboard, mouse and speech while work is pending. | 100 timed interruptions and 100 target moves. Independently time visible ink and the last dispatch, including slow and missing readback. |
| [ ] M1 · Keyboard and assistive technology | Exercise held Enter, long approval text, Escape, Stop, changed input and reconciliation in VoiceOver and Narrator on the packaged builds. | Verify single submission, announced target and scope, visible focus and recovery without a pointer. The browser checks use synthetic IPC. |
| [ ] M1 · Experience | Test the first-run sample and review handoff. Judge whether the mark points to the intended object, stays legible and disappears promptly. Try quiet speech, noise and interruptions. | Record confusing steps and help needed. Keep subjective comments separate from timings. |
| [ ] M1/M3 · Hosted trials | Use an explicitly authorized voice route and a synthetic window. Review the sharing indication and verify Stop, disconnect and permission loss. | Record model, device, errors, latency and cost. Keep raw media and credentials private. |
| [ ] M2 · Windows | Repeat the [strict foreground resize trial](docs/benchmarks.md#windows-resize) on an end-user Windows desktop. Test the file and editor workflow on Windows hardware with display scaling, multiple monitors and a protected field. | Compare visible focus, coordinates, control labels, takeover and restored state on that device. |
| [ ] M3 · Benchmark | Confirm rights to the pinned OSWorld assets and freeze a matched protocol for the isolated VM. | Record unsupported tasks, interventions and full denominators. No official score from local lookalikes. |
| [ ] M4 · Installation | Test signed installers on clean systems with first-time users. | Record time to first task, help needed, permission recovery and uninstall. |
| [ ] B09 · Scanned identifiers | Compare every digit and letter against the original image before accepting scanned identifiers. Resolve conflicts with a trusted second source. | Record the page and reviewed field. Include a letter O versus zero collision even when the recognition score is high. |
| [ ] B09 · Private handoff | Before any real pilot, explicitly authorize a read-only scope and review private-mode boundaries. Keep credentials, payment entry and legal decisions with the person. | Independent egress and recovery evidence from the synthetic workflow must precede a pilot. |

## M1 · One spoken task across a real desktop

**Both outcomes are required.** B10 measures a complete ordinary request. The following scenario measures changing targets, correction and reversal. A document-creation success alone cannot pass M1.

**Acceptance scenario.** In a disposable Finder folder, the user says “Find the second report.” Mark it over the actual window. Move or reorder a row. The user says “Wait, the blue one.” Invalidate the first target, refresh its identity, clarify ambiguity and mark the new target. “Select it” grants the selection. A correction to a guidance request alone stays read-only. Continue into TextEdit, change one reversible display setting, verify the change and restore the original state on “Undo.” Repeat with an interruption, slow inference, a delayed AX query and physical takeover. No human transfer, practice window, app-specific script or external operator may complete any of these steps.

| Action tier | May start during speech? | Test |
|---|---|---|
| Tier 0 · local read / mark | Yes, within scope | Correct first useful mark before the end of an intentionally long phrase in at least 8 of 10 eligible trials. Count wrong early hints. |
| Tier 1 · authorized reversible change | Only with stable explicit intent and a valid target | Bind a single-use permit to the exact operation. Aim for 50–150 ms independent readback when supported. An unknown outcome blocks dependent changes. |
| Tier 2 · consequential | Never | Disabled. Only explicit, current and payload-bound approval could enable future commitments. |

### 0.7 integration

- [x] Route whole requests through the native goal contract. Preserve compound requests and offer a separately confirmed launch.
- [x] Start with a nonactivating native symbol and a hidden composer. Register a shortcut when available, remove the default picker, and make the sample and diagnostics optional.
- [x] Add an explicit 90-second on-device hands-free session on Mac. Replay superseded and duplicate speech, lost audio, mute and Stop without a physical microphone. Real language assets and human qualification remain open.
- [ ] Verify on end-user hardware that clicking the symbol never steals focus for speech or Stop, that hover works around display cutouts, and that the shortcut handles conflicts correctly.

### Implemented engineering pieces through 0.6

- [x] Extract controller authority, independent computer-use drivers and a realtime media contract. Check replay ordering, negative display coordinates and unknown-result handling.
- [x] Add macOS selected-window accessibility queries, memory-only ScreenCaptureKit snapshots, native tracking, a separate overlay and independent double-Escape polling. Test permissions, behavior and latency on real hardware before promotion.
- [x] Add the Gemini Live guide transport, explicit macOS microphone path, single-window sampling and local speech-onset detector. Test protocol and synthetic PCM without claiming a hosted trial.
- [x] Add an abortable typed SSE/JSON baseline with bounded context and validated previews. Route direct and reviewed launches through one controller, including Mac applications whose localized labels differ from their bundle names. Require independent evidence for a verified launch.
- [x] Keep Windows window listing, local launching, capability reports and shared tests in the build matrix. Windows voice hardware qualification, semantic control and native capture are still outstanding.

- [x] Exercise the replaceable planner with two GPT models through a Responses-compatible provider. Record the actual correction and image results separately from live voice. [Evidence](docs/benchmarks.md#b08--responses-planner).

- [x] Deliver the first bounded [local Assist](docs/local-assist.md) path on Mac. Verify an exact row selection after a reorder, an 80-point width change and its inverse in an independent AppKit process. The [initial trial](docs/benchmarks.md#native-assist-trial) used typed instructions.
- [x] Connect optional on-device English recognition to the same native path. Exercise onset, late recognition, overload, stale starts and stop in code. Hardware speech acceptance remains open.

- [x] Verify the two operations separately in unmodified Finder and TextEdit on one Mac using typed commands and synthetic files. Cover Finder's group row, file identity and focus expiration. [Observed results](docs/benchmarks.md#finder-and-textedit).

- [x] Exercise delayed commands and stale receipts with [128 paired synthetic interruptions](docs/benchmarks.md#assist-replay), including a control that omits the last cancellation check. Hardware measurements remain in the TODOs above.

- [x] Resolve a short correction against fresh visible names and require “Select it” for the actual change. Verify the [typed multi-turn test](docs/benchmarks.md#correcting-a-moving-list) in the packaged app. The speech, visible timing and handoff gates remain open.

- [x] Revoke dispatch on a completed voice Stop even if the host is busy. Drop the previous guided noun when a correction is superseded. Exercise both cases without microphone access.

- [x] Invalidate a Finder target when the folder or underlying file changes despite an identical visible name. Reject an expired reference at the driver boundary. [Identity checks](docs/benchmarks.md#finder-file-identity).

- [x] Gate Live frames on current scope and speech generation, compare pre-encode luminance against delivered frames and align local pointer observations to speech onset. Test quieter corrections, stale timestamps, ambiguous replies and revoked access with synthetic inputs.

- [x] Bind a final text Guide to one reviewable native control and require a separate Run once. Test Show details, Undo and display density in the verified companion. Reject sharing, unsupported owners, changed state, incomplete scans and ambiguous identity. [Results](docs/benchmarks.md#06-control-and-media-checks).
- [ ] Qualify additional low-risk controls in unrelated applications using independent evidence of their effects. A binary state or role alone is insufficient. Verify delayed and detached controls on hardware before expanding the allowlist.

- [x] Check local permissions before launching the Mac sample. Offer a private Practice path without permissions. Test the setup view with a missing grant and keep OS decisions under user control.

### Remaining exit gates

- [ ] Measure time from invocation to the first visible, usable control. Proposed target is p95 under 150 ms on 100 warm invocations per supported device. Measure cold start separately. Require zero idle capture, unsolicited network requests for task content, focus theft and clicks blocked outside the visible surface.
- [ ] Complete the compact first-use and same-session checks in [the product brief](docs/product.md), including the novice pilot and accessibility tests.
- [ ] Verify B10 with both input methods and independent observation. Record each failed or unsupported request in its own category. Do not credit a fallback as task completion.

- [ ] Test local English speech through a real microphone with Whisper and separately with Apple Speech. The first test Mac reported no local English asset. Verify onboarding and recovery when speech is unavailable, and keep voice optional. A disabled microphone earns no speech success credit.
- [ ] Prove a real user-approved live session end to end with moving targets. Ensure the microphone and selected-window transmission cease on local stop, permission loss, disconnect, window replacement and app exit. Test first-run grants and denial.
- [ ] Replace repeated snapshots with a measured, bounded native frame stream where it improves latency or power. Coalesce frames, budget provider uploads, retain high-resolution target crops locally and bind pointer history to the time of the utterance. Never queue old video.
- [ ] Repeat the verified actions with spoken correction in Finder and TextEdit. Verify spoken correction and clarification with a real microphone and prove physical takeover and speech interruption on-device. Add held-input cleanup before any synthetic key or button posting. Keep synthetic input disabled until the corresponding dedicated tests pass.
- [ ] Run the full timed suite in the independent fixture and the unmodified apps above. Measure at least 100 timed interruptions and 100 movement cases. Require zero stale dispatches after acknowledgement, zero wrong-target mutations and zero unverified success claims. Target p95 under 150 ms onset-to-freeze and under 100 ms event-to-corrected-ink. A 12 ms polling interval is not evidence of either.
- [ ] Verify at least 45 of 50 voice tasks without operator intervention, including all failure outcomes in the denominator. Demonstrate the corrected selection and successful Undo. Report actual runs, latency distributions and unsolved cases.

**Keep M1 open** while a demo depends on submitting a static screenshot or an operator completing the work. Continue independent development and leave each human check visible above. No expansion of launch shortcuts or live service integrations can substitute for this evidence.

## Cross-application acceptance case · B09

[Company billing changes and historical invoices](docs/company-billing.md) are the supervised-workflow acceptance case. A user names a certificate folder, specifies the accounts and invoice period, reviews changes and handles private fields personally. The assistant keeps evidence, a progress document and an independently verified reminder. **Not available today.** M1 remains the first gate. No app-specific billing tool belongs in the core.

## M2 · Windows and unrelated applications

- [x] **Saved document copies.** Make an exact replacement in a chosen .pptx or .docx and verify both copies and originals across an independent reader. See [evidence](docs/benchmarks.md#local-document-copies).
- [ ] **After M1 · Live presentation editing.** Follow the [continuous work acceptance matrix](docs/continuous-work.md#a-conversation-to-test). The isolated draft and the Keynote title probe do not qualify this gate. Use the active editor and its unsaved state. Target one slide, review a title change and verify the result and unrelated slide contents. An exported file cannot prove live control.
- [ ] **After M1 · Live folder organization.** Exercise the general controller in Finder and Explorer on a synthetic folder. Obtain scoped approval, verify every move and collision, interrupt midway and safely reverse attributed changes. No standalone organizer wizard.

- [x] **B09 PDF benchmark.** Generate two synthetic certificates on Mac. Read selectable text with page and line references, compare both file orders and reject conflicting or incomplete evidence. [Results](docs/benchmarks.md#synthetic-certificate-evidence).
- [x] **B09 scan benchmark.** Reproduce a high-confidence O/0 collision on a synthetic scanned ID. Preserve page and line bounds, block promotion of OCR values and track [human review](#todos-for-human-and-hardware-review).
- [ ] **B09 sandbox.** Implement a trusted read-only grant for one selected folder. Extract PDF text and OCR with page-level evidence, preserve uncertainty, and block conflicting identity fields. Demonstrate a scoped Chrome bridge, a durable task record, a local progress document and a scheduled reminder with time-zone readback. Use mock billing, email and support surfaces only.
- [x] Add read-only UI Automation discovery in Guide and a [two-window test](docs/benchmarks.md#windows-control-discovery) with editable, password and decoy controls. Record the platform result separately from actual hardware qualification.
- [x] Implement [bounded Windows resize and restoration](docs/benchmarks.md#windows-resize) through the same one-shot controller as the Mac. The [hosted Windows test](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49628331860/job/152842204271) verified cancellation, a real 80-pixel increase, restoration and an unchanged second window. End-user hardware acceptance remains open.
- [ ] Qualify [File Explorer selection](docs/local-assist.md#windows-file-explorer) with real UI Automation and Shell readback. Include reordered files, identical-name replacements, hidden extensions, multiple tabs, local folders, takeover and Stop. Qualify Windows Graphics Capture and microphone input. Repeat M1 on File Explorer and an editor without elevating privileges.
- Test the same model contract in an unrelated browser, spreadsheet and canvas-heavy application. Include ambiguity, menus, scrolls, DPI changes, multiple screens, focus theft, revoked permissions and protected surfaces.
- Separate AX/UIA, explicit application bridge and visual targeting. Never silently retry a failed semantic operation by clicking the same coordinates.
- Pass M1's thresholds independently per OS. Publish a platform matrix showing fallbacks and actual operator interventions. Shared code and hosted smoke tests do not close a hardware gate.

## M3 · Reliability, economics and provider choice

- [x] **B09 recovery experiment.** Simulate process death on both sides of a submission, independently reconcile the service state, reject duplicates, project a masked progress note and check mock reminder and reissue records. [Evidence](docs/benchmarks.md#b09--supervised-billing-scenario).
- [ ] **B09 safety.** Require private human handoff before sensitive content appears. Prove zero egress across audio, images, accessibility, DOM, logs and clipboard. Bind approval before the first external effect, including autosave. Inject a crash before and after each submission and block duplicates until independently reconciled. Track each corrected invoice separately from the support request.
- Compare Gemini Live, an OpenAI Realtime adapter and a streaming ASR plus VLM baseline using the [matched trial protocol](docs/model-selection.md). Require an authorized test route per provider. Keep text-only results separate.
- Publish first correct mark, first correct OS effect, time to verified completion, interruptions, model usage, total cost per verified task and memory under load. Include cold starts, actual speech, echo, noise, multilingual corrections, timeouts, throttling and reconnection.
- After M1 and M2, run the production agent in resettable benchmark environments. Start with OSWorld-Verified, then use the [pinned OSWorld 2.1 manifest](docs/osworld-and-modularity.md#licensing-and-isolation) for longer tasks. Record unsupported tasks, timeouts, interventions, unsafe attempts, completion, partial credit, time and cost. Report any modified environment separately. The voice-correction benchmark remains mandatory. A raw click count cannot replace either test.
- Require a clean recovery from partial application, worker crash, permission loss and a dropped network connection without replaying uncertain effects. Prove cancellation under load.

## M4 · Consumer experience and offline qualification

**B09 requires a separate approval to release.** Start with an explicitly authorized read-only pilot. Do not enable consequential submissions until the full [billing contract](docs/company-billing.md) has external evidence. Always hand off card entry and confirmation, bank verification and legally binding submissions. No release claim from a mock test.

Ship a signed and notarized Mac app and signed Windows installer with one clear default. No developer tools, account or credentials for first use. Qualify local weights, licenses, memory and accuracy, quarantine failed updates, support recovery and document uninstall. No silent switch to a remote service. Target nine of ten new testers completing a first useful request within 60 seconds after launch and eight completing a real supported task unaided. Keep the 9/10 within 60 seconds Practice check as a separate optional tutorial regression. Measure download and installation separately.

## Five stages after the core

**Development preview · qualification pending.** [Implementation trials](docs/benchmarks.md#desktop-implementation-trials) cover independently testable parts of each stage. Keep the release sequence gated by A–D. M1–M4 still describe the evidence required for release. Collect [M3 evaluation evidence](#m3--reliability-economics-and-provider-choice) internally before signing off [M4 distribution](#m4--consumer-experience-and-offline-qualification). Stage 4 repeats the benchmark on the shipped binary and publishes the results. Keep the [five module boundaries](docs/architecture.md#five-module-boundaries) intact throughout.

| Stage | Code available for testing | Outstanding qualification |
|---|---|---|
| 1 | Local voice output, sound interruption, multilingual Whisper and opt-in frame change streams | Human barge-in, echo, spoken redirection, p95 timing, Windows hardware and realtime adapters |
| 2 | Native file move review for 1–32 files, protected receipt, recovery and Undo, private handoff | General supervised transactions, private data isolation and full B09 recovery |
| 3 | OS credential storage, verified download, managed local worker and gated signing scripts | Real local model, distribution identities, notarization, clean installation and rollback |
| 4 | [Independent scorer](benchmarks/leaderboard/README.md) and stricter paired ledger | Actual evaluator runs, independent reproduction and publication |
| 5 | One-tab DOM excerpt, loopback MCP resource reader and local Skill templates | Real extension installations, verified DOM actions, broader MCP tools and multi-step reusable routines |

### Stage 1 · Full-duplex voice and live guidance

**Trial.** Ask where to export a document. While Skydive is speaking, open a menu, scroll, then interrupt in another language and redirect the highlight. The old voice and pending action should stop immediately.

- [ ] Add short spoken replies and optional audio cues through a replaceable output adapter. Start with OS speech or Kokoro. Allow explicitly configured streaming voices such as ElevenLabs or OpenAI. On local speech onset, cut playback, clear queued audio and freeze dispatch before waiting for transcription or the network.
- [ ] Replace the English-only setting in [Whisper](apps/desktop/src-tauri/asr/src/whisper.rs) with language detection. Test English, French, Chinese and mid-task language changes. Route approved final speech and optional OpenAI Realtime or Gemini Live events through the same Pi session and Rust controller. Keep interim speech and visual estimates read-only.
- [ ] Stream the approved window through macOS `SCStream` and Windows Graphics Capture frame pools. Coalesce changes, drop superseded frames and keep local tracking independent of provider uploads. Tear down capture on Stop, scope loss or permission revocation.

**Exit evidence.** On each OS, time acoustic onset to both audible silence and dispatch freeze, with p95 below 150 ms for each. Measure the visible change to correct ink at p95 below 100 ms. Use the [M1 sample sizes](#remaining-exit-gates), include echo, noise, moving targets and stalled inference, and require zero stale dispatches after Stop. Compare CPU, power and dropped frames against snapshot polling on the same devices.

### Stage 2 · Supervised commitments and recovery

**Trial.** In the [B09 sandbox](docs/company-billing.md), prepare a correction, change the destination during review, complete a private sign-in and interrupt the app just after a simulated submission. On restart, determine what happened before continuing the task.

- [ ] Keep Tier 2 disabled until a Rust-owned card can show the exact account, recipient or path, before-and-after values, payload and attachments. Bind one expiring approval to those details and the observed target. Retire it on an edit, screen or scope change, interruption or restart. Require approval before the first consequential effect, including autosave, sending, submitting, overwriting or a consequential move.
- [ ] Detect sensitive transitions locally and stop transmission **before** password, two-factor, payment or banking content appears. Hand control to the person when uncertain. Resume only on explicit request after checking a clean surface and re-establishing account identity. Payment entry, bank verification and legal commitments stay human-only.
- [ ] Store minimal encrypted receipts locally before dispatch and after independent readback. Persist unresolved outcomes across restarts. Never restore a permit or replay an uncertain submission. Reconcile against the destination before another dependent action.

**Exit evidence.** Run 10–20-step synthetic workflows with crashes and network loss immediately before and after each commitment. Require zero duplicate effects, stale approvals or private data in outbound audio, frames, accessibility, DOM, clipboard or logs. Account for each invoice separately. A real B09 pilot still needs its [own review](#m4--consumer-experience-and-offline-qualification).

### Stage 3 · Signed installation and optional offline operation

**Trial.** A new user installs the app on a clean computer, chooses local or hosted inference and completes a real task. Repeat offline after disconnecting the network.

- [ ] Build release binaries, sign and notarize the macOS `.dmg`, and sign Windows `setup.exe` or `.msi`. Exercise updates, rollback, failed-download recovery and uninstall.
- [ ] Offer one setup screen for URL, model and token with **Test & Save**. Keep credentials in macOS Keychain or Windows Credential Manager. Offer a one-click voice model download with SHA-256 verification before activation.
- [ ] Run a managed local vision and planning worker behind the same provider adapter. Evaluate MLX on Apple Silicon and `llama.cpp` on Windows GPUs with licensed weights such as Qwen-VL or UI-TARS. Keep speech, vision and planning on-device in offline mode. Explain missing assets locally without switching to a hosted provider.

**Exit evidence.** Meet the [M4 first-use targets](#m4--consumer-experience-and-offline-qualification) on clean machines. Verify signatures, reject a corrupt model and demonstrate a task with no API key or network traffic after assets are installed. Report download size, memory, latency and accuracy by hardware profile.

### Stage 4 · Public benchmarks and model leaderboard

**Trial.** A contributor can reproduce a published result using the same release binary, task manifest, evaluator and model settings.

- [ ] Run the unmodified release against OSWorld-Verified and the [pinned OSWorld 2.1 manifest](docs/osworld-and-modularity.md#licensing-and-isolation) in resettable environments. Publish real voice interruption and physical takeover results separately. Include failed resets, unsupported tasks, timeouts, operator interventions, partial credit and safety incidents.
- [ ] Compare authorized OpenAI, Anthropic, Gemini, DeepSeek, Qwen and local profiles on matched tasks. Record the provider route separately from the model and revision. Report completion, p50 and p95 latency, and total measured spend across all attempts divided by verified completions. Mark unknown costs and zero-success comparisons explicitly.

**Exit evidence.** Publish release checksums, environment and evaluator versions, settings, denominators, scoring scripts and redacted results. Have an independent contributor reproduce a run. Keep modified environments and synthetic replays in separate tables.

### Stage 5 · Optional browser, MCP and Skills extensions

**Trial.** A person grants access to one browser tab, runs a saved routine, switches accounts and presses Escape twice during a pending tool call. The old target must lose authority immediately.

- [ ] Add an opt-in Chrome, Edge and Firefox companion for semantic DOM reads and scoped interaction. Bind access to the reviewed profile, origin, tab and document. Recheck after navigation. Compare latency, cost and correctness with AX/UIA and visual grounding on identical tasks before claiming a speedup.
- [ ] Extend the [Pi registry](apps/desktop/src-tauri/src/session/pi/registry.rs) to opt-in Model Context Protocol (MCP) servers and reusable Skills. A routine might gather GitHub issues and prepare a Linear update. Keep each tool's schema, native risk classification and executor together, with service-specific code outside the controller and session. Each invocation must obtain current scope, pass `ActionPolicy`, consume any required one-use permit and verify its own outcome. A saved routine carries no prior authority.

**Exit evidence.** Test a malicious tool description, changed origin, revoked grant, stale receipt, interrupted write and offline extension. Require global double-Escape Stop across every adapter, no additional disclosure on failure and normal core operation with all extensions disabled.

## Deferred until the core works

Review personal memory and specialist integrations separately after M1–M4. Android starts with a consented desktop companion. Linux requires compositor-specific capability checks. Robotics stays simulator-only. Never delegate physical safety to a language model.

## Earlier evidence

| Milestone | Evidence | Boundary |
|---|---|---|
| B0 · Benchmarks first | [Initial fixture](https://github.com/PansaLegrand/open-source-skydive/commit/bce8005) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49539599533) | Two sequential simulated actions through Pi Agent Core |
| B1 · Rust controller | [Action checks](https://github.com/PansaLegrand/open-source-skydive/commit/61c0409) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49540229018) | Initial deterministic replay and controller tests |
| B2 · Provider evaluation | [Opt-in probes](https://github.com/PansaLegrand/open-source-skydive/commit/84c1a98) · [Results](docs/benchmarks.md) | Synthetic text and voice, paid providers excluded from CI |
| P0 · Desktop practice | [Native editor](https://github.com/PansaLegrand/open-source-skydive/commit/84564c4) · [Packaging](https://github.com/PansaLegrand/open-source-skydive/commit/fa25d7e) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49541807818) | Isolated Tauri WebView and Rust controller in the sample window |
| P0.1 · Local launcher | [Native launcher](https://github.com/PansaLegrand/open-source-skydive/commit/12aed2a) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49548803362) | Explicit launches of installed applications only (updated in 0.3.0-dev for nested macOS vendor dirs & `CFBundleDisplayName`) |

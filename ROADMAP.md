# Open Source Skydive roadmap

**Current milestone · M1 · incomplete.** The release test is spoken interaction with a changing real application. Milestones describe working user outcomes. Tracking, voice, actions and verification must be integrated from the first one.

Read [the engineering charter](AGENT.md), [the current capability matrix](README.md), [the model comparison](docs/model-selection.md) and [evidence log](docs/benchmarks.md). The targets below are proposed release thresholds, never implied by a green build.

## M1 · One spoken task across a real desktop

**Acceptance scenario.** In a disposable Finder folder, the user says “Find the second report.” Mark it over the actual window. Move or reorder a row. The user says “Wait, the blue one.” Invalidate the first target, refresh its identity, clarify ambiguity, and select the intended file. Continue into TextEdit, change one reversible display setting, verify the change and restore the original state on “Undo.” Repeat with an interruption, slow inference, a delayed AX query and physical takeover. No human transfer, practice window, app-specific script or external operator may complete any of these steps.

| Action tier | May start during speech? | Test |
|---|---|---|
| Tier 0 · local read / mark | Yes, within scope | Correct first useful mark before the end of an intentionally long phrase in at least 8 of 10 eligible trials. Count wrong early hints. |
| Tier 1 · authorized reversible change | Only with stable explicit intent and a valid target | Bind a single-use permit to the exact operation. Aim for 50–150 ms independent readback when supported. An unknown outcome blocks dependent changes. |
| Tier 2 · consequential | Never | Disabled. Only explicit, current and payload-bound approval could enable future commitments. |

### Implemented engineering pieces

- [x] Extract controller authority, independent computer-use drivers and a realtime media contract. Check replay ordering, negative display coordinates and unknown-result handling.
- [x] Add macOS selected-window accessibility queries, memory-only ScreenCaptureKit snapshots, native tracking, a separate overlay and independent double-Escape polling. Test permissions, behavior and latency on real hardware before promotion.
- [x] Add the Gemini Live guide transport, explicit macOS microphone path, single-window sampling and local speech-onset detector. Test protocol and synthetic PCM without claiming a hosted trial.
- [x] Add an abortable typed SSE/JSON baseline with bounded context and validated previews. Route direct and reviewed launches through one controller, including Mac applications whose localized labels differ from their bundle names. Require independent evidence for a verified launch.
- [x] Keep Windows window listing, local launching, capability reports and shared tests in the build matrix. Windows voice, semantic control and native capture are still outstanding.

- [x] Exercise the replaceable planner with two GPT models through a Responses-compatible provider. Record the actual correction and image results separately from live voice. [Evidence](docs/benchmarks.md#b08--responses-planner).

- [x] Deliver the first bounded [local Assist](docs/local-assist.md) path on Mac. Verify an exact row selection after a reorder, an 80-point width change and its inverse in an independent AppKit process. The [initial trial](docs/benchmarks.md#native-assist-trial) used typed instructions.
- [x] Connect optional on-device English recognition to the same native path. Exercise onset, late recognition, overload, stale starts and stop in code. Hardware speech acceptance remains open.

- [x] Verify the two operations separately in unmodified Finder and TextEdit on one Mac using typed commands and synthetic files. Cover Finder's group row, file identity and focus expiration. [Observed results](docs/benchmarks.md#finder-and-textedit).

### Remaining exit gates

- [ ] Test the local English speech path on a Mac with a supported recognizer. The first test Mac reported no local English asset. Verify onboarding and recovery when speech is unavailable, and keep voice optional. A disabled microphone earns no speech success credit.
- [ ] Prove a real user-approved live session end to end with moving targets. Ensure the microphone and selected-window transmission cease on local stop, permission loss, disconnect, window replacement and app exit. Test first-run grants and denial.
- [ ] Replace repeated snapshots with a measured, bounded native frame stream where it improves latency or power. Coalesce frames, budget provider uploads, retain high-resolution target crops locally and bind pointer history to the time of the utterance. Never queue old video.
- [ ] Repeat the verified actions with spoken correction in Finder and TextEdit. Resolve conversational references like “the blue one”, ask about ambiguity and prove physical takeover and speech interruption on-device. Add held-input cleanup before any synthetic key or button posting. Keep synthetic input disabled until the corresponding dedicated tests pass.
- [ ] Run the full timed suite in the independent fixture and the unmodified apps above. Measure at least 100 timed interruptions and 100 movement cases. Require zero stale dispatches after acknowledgement, zero wrong-target mutations and zero unverified success claims. Target p95 under 150 ms onset-to-freeze and under 100 ms event-to-corrected-ink. A 12 ms polling interval is not evidence of either.
- [ ] Verify at least 45 of 50 voice tasks without operator intervention, including all failure outcomes in the denominator. Demonstrate the corrected selection and successful Undo. Report actual runs, latency distributions and unsolved cases.

**Stop here if the demo still depends on submitting a static screenshot or clicking through every step.** Do not expand the app catalog, persistence layer or connector system to compensate.

## Cross-application acceptance case · B09

[Company billing changes and historical invoices](docs/company-billing.md) are the supervised-workflow acceptance case. A user names a certificate folder, specifies the accounts and invoice period, reviews changes and handles private fields personally. The assistant keeps evidence, a progress document and an independently verified reminder. **Not available today.** M1 remains the first gate. No app-specific billing tool belongs in the core.

## M2 · Windows and unrelated applications

- **B09 sandbox:** grant read-only access to one folder. Extract PDF text and OCR with page-level evidence, preserve uncertainty, and block conflicting identity fields. Demonstrate a scoped Chrome bridge, a durable task record, a local progress document and a scheduled reminder with time-zone readback. Use mock billing, email and support surfaces only.
- Implement Windows UI Automation, Windows Graphics Capture, native microphone input, global interruption and verified actions. Repeat M1 on File Explorer and an editor without elevating privileges.
- Test the same model contract in an unrelated browser, spreadsheet and canvas-heavy application. Include ambiguity, menus, scrolls, DPI changes, multiple screens, focus theft, revoked permissions and protected surfaces.
- Separate AX/UIA, explicit application bridge and visual targeting. Never silently retry a failed semantic operation by clicking the same coordinates.
- Pass M1's thresholds independently per OS. Publish a platform matrix showing fallbacks and actual operator interventions. Shared code and hosted smoke tests do not close a hardware gate.

## M3 · Reliability, economics and provider choice

- **B09 safety:** require private human handoff before sensitive content appears. Prove zero egress across audio, images, accessibility, DOM, logs and clipboard. Bind approval before the first external effect, including autosave. Inject a crash before and after each submission and block duplicates until independently reconciled. Track each corrected invoice separately from the support request.
- Compare Gemini Live, an OpenAI Realtime adapter and a streaming ASR plus VLM baseline using the [matched trial protocol](docs/model-selection.md). Require an authorized test route per provider. Keep text-only results separate.
- Publish first correct mark, first correct OS effect, time to verified completion, interruptions, model usage, total cost per verified task and memory under load. Include cold starts, actual speech, echo, noise, multilingual corrections, timeouts, throttling and reconnection.
- After M1 and M2, run the production agent in resettable benchmark environments. Start with OSWorld-Verified, then use the [pinned OSWorld 2.1 manifest](docs/osworld-and-modularity.md#licensing-and-isolation) for longer tasks. Record unsupported tasks, timeouts, interventions, unsafe attempts, completion, partial credit, time and cost. Report any modified environment separately. The voice-correction benchmark remains mandatory. A raw click count cannot replace either test.
- Require a clean recovery from partial application, worker crash, permission loss and a dropped network connection without replaying uncertain effects. Prove cancellation under load.

## M4 · Consumer experience and offline qualification

**B09 requires a separate approval to release.** Start with an explicitly authorized read-only pilot. Do not enable consequential submissions until the full [billing contract](docs/company-billing.md) has external evidence. Always hand off card entry and confirmation, bank verification and legally binding submissions. No release claim from a mock test.

Ship a signed and notarized Mac app and signed Windows installer with one clear default. No developer tools, account or credentials for first use. Qualify local weights, licenses, memory and accuracy, quarantine failed updates, support recovery and document uninstall. No silent switch to a remote service. Target nine of ten new testers completing practice within 60 seconds after launch and eight completing a real supported task unaided. Measure download and installation separately.

## Deferred until the core works

Review personal memory, user-approved recipes, MCP or specialist integrations after the M1–M4 evidence. Android starts with a consented desktop companion. Linux requires compositor-specific capability checks. Robotics stays simulator-only. Never delegate physical safety to a language model.

## Earlier evidence

| Milestone | Evidence | Boundary |
|---|---|---|
| B0 · Benchmarks first | [Initial fixture](https://github.com/PansaLegrand/open-source-skydive/commit/bce8005) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49539599533) | Two sequential simulated actions through Pi Agent Core |
| B1 · Rust controller | [Action checks](https://github.com/PansaLegrand/open-source-skydive/commit/61c0409) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49540229018) | Initial deterministic replay and controller tests |
| B2 · Provider evaluation | [Opt-in probes](https://github.com/PansaLegrand/open-source-skydive/commit/84c1a98) · [Results](docs/benchmarks.md) | Synthetic text and voice, paid providers excluded from CI |
| P0 · Desktop practice | [Native editor](https://github.com/PansaLegrand/open-source-skydive/commit/84564c4) · [Packaging](https://github.com/PansaLegrand/open-source-skydive/commit/fa25d7e) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49541807818) | Isolated Tauri WebView and Rust controller in the sample window |
| P0.1 · Local launcher | [Native launcher](https://github.com/PansaLegrand/open-source-skydive/commit/12aed2a) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49548803362) | Explicit launches of installed applications only (updated in 0.3.0-dev for nested macOS vendor dirs & `CFBundleDisplayName`) |

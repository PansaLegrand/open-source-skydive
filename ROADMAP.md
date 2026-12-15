# Open Source Skydive roadmap

**First platforms — macOS and Windows.** Release each capability against the same behavior contract. A platform with missing capabilities should state exactly what the user can do. This roadmap orders engineering work by evidence. It does not promise ship dates.

## Delivered milestones

| Milestone | Evidence | Boundary |
|---|---|---|
| B0 · Benchmarks first | [Initial fixture](https://github.com/PansaLegrand/open-source-skydive/commit/bce8005) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49539599533) | Two sequential simulated actions through Pi Agent Core |
| B1 · Rust controller | [Action checks](https://github.com/PansaLegrand/open-source-skydive/commit/61c0409) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49540229018) | Seven tests and 10,000 deterministic replay iterations |
| B2 · Provider evaluation | [Opt-in probes](https://github.com/PansaLegrand/open-source-skydive/commit/84c1a98) · [Results](docs/benchmarks.md) | Synthetic text and voice, paid providers excluded from CI |
| P0 · Desktop practice | [Native editor](https://github.com/PansaLegrand/open-source-skydive/commit/84564c4) · [Packaging](https://github.com/PansaLegrand/open-source-skydive/commit/fa25d7e) · [macOS and Windows CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49541807818) | Tauri WebView and Rust checks in the sample window only |
| P0.1 · Local launcher | [Native launcher](https://github.com/PansaLegrand/open-source-skydive/commit/12aed2a) · [CI](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49548803362) | Explicit launches of installed applications only. No in-app automation. |

## Connected preview · 0.2.1

[Current capabilities](docs/agent-preview.md) include opt-in typed proposals, static screenshot localization, single-use reviewed actions, verified local file output and an optional private Notion API adapter. The [benchmark log](docs/benchmarks.md) distinguishes live tests from simulated writes. These features exercise parts of P1, P3 and P4. All three gates still require independent real-surface testing.

## P1 · Guide a real window without posting input

**User story.** Open an unfamiliar app, select a window and ask where to change a setting. See one short label and a pencil stroke. Open the menu yourself. Watch the instruction follow your progress.

- [ ] Build a separate native fixture with stable semantic IDs, deliberate duplicate labels, a movable control, scrolling, delayed updates and inspectable final state. The evaluator must be independent of the agent.
- [ ] Implement scoped capture, window identity and semantic queries on macOS and Windows. Keep input APIs unavailable in Guide.
- [ ] Render nonactivating ink above that fixture. Exclude our own panels from observations and keep a separate focusable control panel.
- [ ] Correlate pointer and selection timestamps with the current instruction. Ask a numbered question when an object is ambiguous.
- [ ] Validate movement, DPI changes, multiple monitors, minimize, window replacement, permission loss and session termination. Include keyboard-only and reduced-motion paths.

**Exit gate.** In 100 scripted movements per supported display configuration, no obsolete actionable mark may remain after target invalidation. Aim for p95 under 100 ms from a native UI event to corrected ink. Record missing events and pixels-only fallback separately. Demonstrate the same flow in two unmodified everyday apps per OS.

## P2 · Push-to-talk, interruption and local commands

- [ ] Add a microphone grant at first use, persistent capture indicator, push-to-talk and keyboard-only parity.
- [ ] Use local voice activity detection, echo suppression and a physical stop independent of the model process. Test activation while speech is playing.
- [ ] Stream local ASR into a read-only preview. Maintain instruction versions across partial and final transcripts. Keep the last stable correction.
- [ ] Test short commands, words that sound like “stop”, negations, multi-sentence corrections, ambient conversations, Mandarin and English with real consenting users.
- [ ] Add optional spoken replies and adjustable ink, text size and audio level.

**Exit gate.** Measure p50 and p95 from acoustic onset to freeze on both platforms, targeting p95 below 150 ms. Zero fresh dispatches after cancellation acknowledgement. Separately report false pauses, missed interruptions, transcription error and end-to-end intent accuracy. Require a reliable hardware stop even on model failure.

## P3 · Do one reversible thing correctly

- [ ] Move target checks, final posting and readback wholly into trusted native adapters. The current practice bridge must never authorize OS effects.
- [ ] Add a single scoped reversible action. Re-read the target and expected current value before the effect. Reject an obsolete window and changed selection.
- [ ] Implement explicit handoff from Guide to Assist, automatic pause on physical takeover and cleanup for synthetic held keys.
- [ ] Verify state through an independent read. Add preconditioned Undo and a recovery path for unknown outcomes.
- [ ] Demonstrate cancellation just before issue, immediately after issue, during a delayed response and after an inference crash.

**Exit gate.** One unaided reversible task in a real app per OS, repeated with a moved window and a changed request. Zero duplicate mutations, wrong-target actions or false success claims in the release suite. A cancelled change that already happened must be reported accurately.

## P4 · Connect the planner and prove offline operation

- [ ] Define an asynchronous provider interface for observations, typed proposals, text, questions, cancellation and final claims. Keep a deterministic fake adapter.
- [ ] Test Pi in an isolated worker against a compact native planner using identical fixtures. Bind actions to local grants at dispatch. No unrestricted shell, filesystem or desktop tool in the model runtime.
- [ ] Qualify a local multimodal model and an English speech pack. Publish licenses, digests, tested hardware, peak memory, energy, cold start and latency. Evaluate multilingual options separately.
- [ ] Add advanced provider configuration with editable private base URL, model ID and credential storage. Health checks use synthetic content. Local mode must pass with all network access blocked.
- [ ] Integrate optional custom speech providers. Test transport interruption, unavailable models, unsupported image input, authentication failure and quota limits.

**Exit gate.** Start from a clean system with no credentials or developer tools. Finish two supported everyday tasks offline. Show exactly which data leaves the device when switching to a connected profile. No model download or endpoint failure may silently enable external transmission.

## P5 · First consumer preview

- [ ] Provide one complete installer per supported architecture, plus a smaller optional installer that retrieves signed model packages. Offer a practice task immediately.
- [ ] Sign and notarize for macOS. Sign the Windows package and handle WebView2 prerequisites. Verify updates and rollback on a broken manifest, failed download and insufficient disk space.
- [ ] Ship preferences, visible session controls, accessible labels, a private mode, sanitized diagnostics and a documented uninstall path including model data.
- [ ] Run paired real-app benchmarks and onboarding interviews. Publish the failures as well as the successes.
- [ ] Review dependency licenses, redistribution rights, project naming, contributor guidance, privacy boundaries and security reporting before broad distribution.

**Exit gate.** At least nine of ten new testers finish practice within 60 seconds of launch. At least eight of ten complete a supported real task unaided. Track acquisition and installation time separately. Verify upgrades, uninstall, permission revocation and offline boot on actual hardware.

## P6 · Durable memory, recipes and extensions

- [ ] Implement inspectable preferences, checkpointed task state and explicit forget/export. Verify deletion of derived indexes.
- [ ] Let users demonstrate a workflow, review a parameterized recipe, test it against sample data and approve saving. Recheck authority on every run.
- [ ] Add opt-in application adapters and scoped MCP tools with declared permissions, provenance and versioned schemas. Evaluate an optional coding specialist through Codex App Server.
- [ ] Offer an isolated browser workspace for work that can proceed without taking the user's mouse. Fail closed if isolation or target identity is lost.

**Exit gate.** Restore a task after a crash without duplicating the uncertain final operation. A saved recipe can be understood, edited and deleted by its owner. Untrusted content cannot create durable authorization.

## Later platform experiments

| Target | First experiment | Boundary |
|---|---|---|
| Linux | AT-SPI, X11 and Wayland with [ScreenCast](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html) and [RemoteDesktop](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html) portals | Publish compositor-specific capabilities. Use a private preview where global marks cannot be positioned. |
| Android companion | Pair with a desktop, send a voice request, inspect a selected view and stop that session | Device pairing grants no general control. Validate transport, device revocation and scoped approvals first. |
| Android guidance | User-approved [MediaProjection](https://developer.android.com/media/grow/media-projection), visual guidance and supported [intents](https://developer.android.com/guide/components/intents-common) | Respect the [Google Play accessibility policy](https://support.google.com/googleplay/android-developer/answer/10964491?hl=en) and [AppFunctions permissions](https://developer.android.com/ai/appfunctions). No assumption of universal cross-app execution. |
| Robotics | A separate [ROS 2 actions](https://github.com/ros2/ros2_documentation/blob/rolling/source/ROS-Framework/interfaces/About-Actions.rst) simulator adapter | Simulator only. Physical control and independent safety systems are outside this desktop release. |

## Milestone discipline

Every milestone gets a focused commit, reproducible evidence, explicit exclusions and an updated status. For each platform distinguish compiled, hosted smoke-tested, manually tested on hardware, packaged, publisher-signed and released. A successful CI build is not a consumer release.

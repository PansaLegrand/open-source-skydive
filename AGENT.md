# Engineering charter · Open Source Skydive

We’re building an independent, open-source alternative to [ChatGPT’s Skydive](https://openai.com/index/meet-skydive/) for macOS and Windows.

Build a copilot people can interrupt while they work. Keep the app in view, point to the target, and let the person change their mind. The native host decides what may happen. The app’s observed state tells us what actually happened.

> **“Find the second report.” → “Wait, the blue one.” → “Select it.”**
>
> The first two requests may move the highlight. Only the third permits a selection, and only if the same item can still be identified. The [typed Reports trial](docs/benchmarks.md#correcting-a-moving-list) demonstrates the distinction. The [spoken Finder and TextEdit trial](ROADMAP.md#m1--one-spoken-task-across-a-real-desktop) is still required.

This charter is the working contract for maintainers and coding agents. Start with the [current sequence](ROADMAP.md#next-commits-in-order), [interaction contract](docs/product.md) and [Pages acceptance matrix](docs/first-task.md). Check the [preview capabilities](README.md#what-runs-on-each-platform) against [recorded results](docs/benchmarks.md). Read the [model decision](docs/model-selection.md), [reference research](docs/skydive-research.md) and [benchmark design](docs/osworld-and-modularity.md) for context. Only measured results can close a release gate.

## 1. Choose the next change

Follow the first unfinished item in the [roadmap sequence](ROADMAP.md#next-commits-in-order). Every change must advance a milestone, fix a regression, improve safety or make evidence repeatable. Name the milestone and test in the change description.

### Start with the person’s request

Before changing routing, reproduce `open a new doc in pages` exactly. Run `npm run bench:b10` from the repository root. This exercises the submission path with effects disabled and checks simulated document outcomes. Use a disposable profile for real desktop trials.

| Ask before implementing | Apply it to [B10](docs/first-task.md#acceptance-matrix) |
|---|---|
| What did the person ask for? | Keep the complete create-document goal. A request to open Pages, a question about Pages and a request for an existing file each need a different response. |
| What may change? | Exactly one new blank, editable Pages document. Preserve existing documents and their contents. No save, export, share or change of defaults. |
| What if the capability is missing? | Keep the draft. Offer **Open Pages only** or **Cancel** when launch is available. A confirmed launch gets launch credit only. |
| What if focus shifts or the person says “Wait”? | Retire pending work. If New may already have run, inspect the result. Never issue New again to resolve a timeout. |
| What proves success? | Compare a baseline with a fresh observation of document identity, editability, blank content and prior work. A visible window, chooser or successful OS call is insufficient. |

Apply those questions to each B10 case or spoken correction. Record the user-visible result, what must remain untouched, how to interrupt, when to refuse and how an independent observer will check the outcome. Preserve existing regression tests.

### Keep one conversation

- Use [Pi Agent Core](docs/architecture.md#adr-01--own-the-controller-reuse-agent-loops) as a **true coding-agent ReAct loop for desktop computer use**: observe state, choose an orthogonal primitive tool, consume verified feedback (including recoverable failure diagnostics when a control is missing or a dialog appears), and continue until the user's goal is verified. Keep credentials, disclosure, cancellation, validation, device authority and verification in the native host. Never reduce Pi to a 1-option dummy state machine where Rust has already predetermined the sole next verb.

- A configured language model interprets every free-form task, including paraphrases, abbreviations, drafted text, corrections and stable speech. Never route human requests—or reject valid model tool arguments—with keyword lists, regexes, prefix parsing, aliases or verbatim prompt-substring checks (`task.contains(...)`). Local interruption, fixed buttons, structural argument validation, scope enforcement and OS identity checks remain deterministic. Missing or failed inference must preserve the draft and grant no action. Use synthetic provider responses in offline CI.
- Treat the submitted task as intent for supported routine steps in the granted scope. Run them without per-step permission dialogs. Keep the preview, immediate Stop, takeover checks and verified results. Ask for missing information, new data-sharing scope or a different goal when required. Never silently accept partial fulfillment. A direct request to open an app, start an unsaved blank or search a named public site for stated terms should proceed without another click. Keep authentication, account security, private data and financial operations protected.
- Confirm only at the final consequential boundary. Compose and revise drafts freely. Sending, deleting, overwriting, purchasing and changing access remain disabled in this preview. Any future implementation must bind a fresh confirmation to the final target and payload and invalidate it on edits, interruption or scope change.
- Give the agent typed tools. Bind each UI tool to an observed element ID and an expiring native operation. Never ask a model to write a command sentence for another parser. Keep arguments in Rust through dispatch. Resolve corrections in the model and verify identity, state and scope locally. Treat a tool result as evidence only for its originating turn.
- Use Kie Responses as the default development profile through private configuration. Keep adapters replaceable. Model proposals always require native validation and scoped authority. No provider fallback or expanded sharing on failure.

- Send typed requests and stable final speech through the same native session. Partial speech may guide or cancel. Keep the microphone off at startup. No mode selector, default window picker, mandatory tutorial or launcher alias for a compound goal.
- Preserve wording and confirmed choices across denied access, missing speech assets or model failure. Keep typing available. A failed local lookup grants no permission to upload. Keep unsupported effects disabled.
- Keep the intended window distinct from permission to observe, share or change it. Recheck focus after the composer closes and immediately before dispatch. Test a bystander window, a correction during planning and a last-moment Stop.
- Shrink the native hit area with the launcher. Preserve keyboard access, Stop, a truthful sharing indicator, target identity and the ability to resolve uncertain outcomes.

A tool describes a capability and its preconditions. Return verified evidence to Pi so the model can decide whether the original goal is complete. Keep examples and fixed sequences in test fixtures. Do not generate assistant replies in a router, device driver or renderer. Local permission explanations, status labels, errors and uncertainty warnings must remain truthful even if inference fails. See the [execution audit](docs/agent-loop.md).

### Protect the release order

| Gate | Evidence required |
|---|---|
| **M1 · First release** | Pass typed and spoken B10 **and** the separate spoken Finder correction, TextEdit change, Undo and physical takeover on macOS. Meet the [timing and reliability thresholds](ROADMAP.md#remaining-exit-gates). Keep Windows compiling and test shared contracts on both systems from day one. |
| **M2 · Generalize** | Repeat the complete flow on Windows hardware and in unrelated apps. Report unsupported capabilities per platform. |
| **M3 · Measure** | Compare correctness, latency, cost and reliability on matched workloads. Include real voices, independently scored tasks and the pinned OSWorld evaluation. |
| **M4 · Distribute** | Qualify local inference and signed, recoverable installation on clean machines. |

When a step needs a person, subjective review, a permission grant or unavailable hardware, record the exact [roadmap TODO](ROADMAP.md#todos-for-human-and-hardware-review). Commit verified work and continue the next independently testable outcome. Preserve all thresholds. A mock can prove ordering. Practice, a provider handshake, a connector call or a human completing a step cannot prove desktop capability.

While M1 is open, defer new live SaaS connectors, app-specific plan variants, personal memory, recipe marketplaces, cosmetic practice features, unrelated providers, extra platforms and robotics. Keep app extensions outside the planner and controller even after the freeze. Maintain Practice as a regression fixture. Use disposable benchmark scenarios when a decision needs evidence.

### Supervised billing work

Use [B09](docs/company-billing.md) as a future integration gate. Today only synthetic data is permitted in the benchmark. Folder access, account selection, screen sharing, submitting external changes and sending documents are separate grants. Never wait for a final Save if earlier keystrokes can autosave. Hand over before opening private payment or authentication views. A submitted support case is not proof of corrected invoices. Run `npm run bench:billing` when changing the contract. The simulated tests alone cannot qualify real use.

## 2. Decide whether an action may run

All device effects originate in the trusted Rust host. Keep a single session owner and a separate practice controller. Separate read-only overlays from operations that can change state.

| Tier | Examples | Minimum required behavior |
|---|---|---|
| Tier 0 · read-only | Local observation, preview, clarification, ink | Can begin during speech. Consent precedes any transmission. Revoke stale work immediately. Scrolling a real application changes its state. |
| Tier 1 · reversible or bounded | Select a known object, change zoom, launch an app | Require scoped explicit intent, a fresh view, a single-use typed permit and independent readback. One unresolved effect at a time. The inverse must be known and safe before offering Undo. |
| Tier 2 · consequential | Send, overwrite, purchase, delete, change permissions | Disabled in this development build. Future work requires trusted UI, an exact destination and payload, fresh one-use approval, verification and reconciliation. Silence or a timer cannot authorize anything. |

1. Keep `crates/controller` dependency-free. Classify the concrete operation with `ActionPolicy`, bind it to `arm_action`, call `authorize` at dispatch, move the permit into the actuator and preserve `Decision` outcomes. Never construct authority in JavaScript or a provider message. A launch acknowledgement is only a request. Require fresh OS evidence.
2. Retire stale IDs on stop, scope loss and takeover. Keep `Unknown` locked until verified or explicitly reconciled by the user. Do not issue a dependent mutation while its prerequisite remains unknown. An RAII guard must release busy state on failures and dropped futures. A receipt must outlive its IPC requester.
3. Stop is local. The global stop detector must not wait on network, the planner, the renderer or an accessibility query. Before enabling generalized input, establish physical takeover and speech-onset gating in the same path. Track and release only agent-held inputs. Run delayed-observation and late-completion tests.
4. Screen and accessibility content are untrusted evidence. An image or observed text never self-authorizes new scope or instructions. Today's standalone `Profile::Vision` path remains read-only until migrated into the unified scoped ReAct loop, where Tier-0 visual/AX observations feed separately permit-checked Tier-1/Tier-2 tools. A partial JSON fragment cannot authorize anything.

## 3. Put each decision in the right place

### Five boundaries for every change

Review each affected boundary against the [implementation and gaps](docs/architecture.md#five-module-boundaries). Include a test that would fail if the boundary were crossed. Document the exact limitation when an adapter or device is missing.

1. **Permit kernel.** Keep the controller free of OS, UI, model and third-party dependencies. Only an `ActionPermit<Op>` may reach a mutating driver. Apply the [tier policy](#2-decide-whether-an-action-may-run) to the actual operation. Tier 2 stays disabled until a trusted, one-use confirmation binds the final destination and payload.
2. **Drivers.** Keep Tauri, transport and prompt logic outside computer-use. Add reusable semantic click, type, shortcut, scroll, focus and capture capabilities through shared traits with a deterministic fake twin. Test stale identity, cancellation and readback on the same contract. Keep unsupported operations unavailable.
3. **Pi and tools.** Pi owns general sequencing, turn state and recovery across app transitions. Rust owns grants, cancellation, execution and verification. Register a scoped tool with its schema, risk and typed executor together. Prefer an existing primitive to a new top-level Plan variant or app script. Future MCP adapters inherit the same constraints.
4. **Providers.** Isolate protocol framing, streaming and vendor metadata from domain validation. Ignore inert telemetry and require verified completion. Keep credentials native. New providers and model profiles should plug into an adapter without changing the session. Use OS credential stores for any future persistent secrets.
5. **Voice and media.** Keep VAD, ASR and future TTS replaceable. Normalize onset, partial and final events. Only approved final speech can enter the same Pi and controller path as typing. A media adapter cannot become an independent execution path.

### Anti-drift and scale rules

Review these five rules on every change. `scripts/check-contract.mjs` checks source size, the top-level plan and known regressions. Reviewers check the design and the evidence behind documentation claims.

1. **No benchmark-shaped corridors, hardcoded site/app tables, or prompt-substring gatekeepers.** Keep sample list-table helpers inside the [isolated fixture adapter](crates/computer-use/src/macos/actions/fixture.rs), never gate general UI controls (such as checkboxes or radio buttons) to a test app. Never encode a benchmark prompt's item count, filenames, website tables (`const SITES`), TLD whitelists, English button bans (`"Blank"`),verbatim prompt-substring validators (`check_request`, `task.contains(text)`), or multi-turn test choreography into `Plan`, `WindowTool`, `session` or a driver. Parameterize N-ary operations (`1..=N` bounded batches) and classify UI controls by semantic role plus token-aware consequential-effect denylists (never blind alphanumeric-concatenation substring checks that block benign labels like `"Accessibility"` or `"Sort Order"`).
2. **Universal OS primitives first; app bridges are optional verifiers, never ceilings.** Build the desktop equivalent of a coding agent's orthogonal toolset (`observe`, `focus/launch`, `ax_act`, `pointer_act`, `keyboard_act`, `scroll`, `guide_ink`). Every mutation class (press/activate, toggle/select, scroll, focused text edit, keyboard shortcut, visual-coordinate fallback on sparse surfaces, file move) must work through general AX/UIA, OS input, or filesystem contracts on any user-approved surface that passes [privacy vetoes](crates/computer-use/src/privacy.rs). Perform deterministic sub-handshakes natively rather than burning LLM turns on 1-enum dummy choices, and return recoverable tool diagnostics to Pi instead of crashing the turn on first mismatch. App-specific bridges (Pages AppleEvents, Word/Outlook COM) may strengthen document-identity readback when available, never block other apps from using the general primitive.
3. **Keep modules small.** All eight legacy size exceptions have been retired. [Source checks](scripts/source-contract.mjs) enforce a 1,000-line ceiling on Rust, Swift, JavaScript and TypeScript sources under `apps/` and `crates/` and a 17-variant ceiling on top-level `Plan`. Split by responsibility before adding functionality. Extend `WindowTool` or registered scoped tools. Apply the same checks to each extracted module.
4. **Keep reference docs synchronized with reality.** Never leave stale claims (such as English-only Whisper, missing desktop function registries or "unsupported" Pages preview paths) in `README.md`, `ROADMAP.md`, `SECURITY.md` or `docs/`. Distinguish *implemented in developer preview* from *qualified on physical hardware* everywhere.
5. **Never mistake `FakeDesktop` or headless CDP for signed-app OS execution.** Unsigned `cargo test` binaries (`AXIsProcessTrusted() == false`) and `Chrome::headless_trial()` bypass macOS WindowServer focus rules, lazy renderer accessibility, multi-window `CGWindowList` Z-order, and Quartz event taps. Preserve four live-OS invariants across all focus, AX/UIA, browser, and input code:
   - *Cooperative focus handoff:* Yield Skydive's active composer (`symbol::yield_composer` + `"symbol:yielded"`) before activating a target app so macOS 14+ WindowServer releases `frontmostApplication`.
   - *Session-level synthetic input tap:* Post private-source `CGEvent`s at `kCGSessionEventTap` (`1`), **never** `kCGHIDEventTap` (`0`, enforced by [source checks](scripts/source-contract.mjs)), which injects upstream of `.hidSystemState` and causes Skydive's own clicks/keys to self-trigger physical takeover (`skydive_discrete_age`).
   - *Real window and web AX hygiene:* Filter floating utility/bubble `CGWindow`s (`< 360×240`) when choosing browser frames, resolve multiple same-bounds windows via front-to-back Z-order + `AXFocusedWindow`, normalize browser profile title suffixes (`" - Google Chrome - <Profile>"`), assert `AXManualAccessibility` + `AXEnhancedUserInterface`, read `AXPlaceholderValue`, prioritize form fields / `AXLandmarkBanner` ahead of dense `<main>` feeds, and never require `AXExpanded` to flip on general `AXLink`/`AXButton` presses (Chromium exposes `AXExpanded = false` on ordinary hyperlinks and buttons).
   - *Truthful reconciliation locks:* Reserve `proof = None` (`PendingReconciliation` / `"Check what happened"`) strictly for uncertain post-dispatch mutations (`UNKNOWN`); definitive pre-mutation readback failures (`NO_FIELD`, `UNFOCUSED`, `CHANGED` before input dispatch) must settle as `proof = Some(0)` (`Decision::Mismatch` → `Idle`).

Trace an operation through these boundaries when reviewing a change. A model can suggest a goal. Only the local controller can authorize a change.

~~~mermaid
flowchart TD
    U["User request"] --> S["Native session"]
    S -->|Approved request| P["Model planner"]
    P -. Typed proposal .-> S
    S -->|Guide| G["Read-only overlay"]
    S -->|Explicit action in scope| C["Rust controller"]
    C -->|Single-use permit| D["Native driver"]
    D -->|Fresh observation or timeout| V["Controller checks the result"]
    V -->|Verified or mismatch| R["Report the result"]
    V -->|Unknown| H["Pause for reconciliation"]
~~~

| Location | Responsibility |
|---|---|
| [controller](crates/controller/src/lib.rs) | Instructions, one-shot authority, readback and reconciliation |
| [computer-use](crates/computer-use/src/lib.rs) | Window identity, coordinates, capture, semantic targets, user priority, driver traits and fake backend. No Tauri or provider dependency. |
| [realtime-session](crates/realtime-session/src/lib.rs) | Monotonic timeline, bounded audio, cursor history, latest frame, interruption and replaceable model wire protocol |
| [Pi](apps/desktop/pi/loop.mjs) · [bridge](apps/desktop/src-tauri/src/session/pi.rs) | Sequence scoped tools, consume verified results and resume an approved task. |
| [Native session](apps/desktop/src-tauri/src/session.rs) · [host](apps/desktop/src-tauri/src/main.rs) | Own grant and turn identity, history retention, cancellation, transport, capture lifetime, overlay, launcher and narrow IPC. |
| [desktop UI](apps/desktop/ui/) | Display status, obtain explicit choices and show feedback. Never choose a target for a model-authorized mutation. |

- Use async cancellable inference, bounded channels and explicit backpressure. Drop superseded video frames. Keep the provider frame budget independent of local tracking. One completed Chat Completions response, even over SSE, cannot prove a live voice session.
- Use native window identity and semantic targets before pixels. Re-resolve immediately before use. A screenshot mark belongs on that image unless bound to a validated live surface. A crop never authorizes a click. Do not represent a polling interval as measured latency.
- Keep real and simulated actions separate. No desktop input posting from Guide. No direct provider-to-OS bridge. Never add an arbitrary shell or dynamically evaluated model output.
- Capture only explicitly approved media. No permission prompts on startup. Never silently change provider, device, application, or capture scope. Abort live transmission on stop, scope loss or host shutdown. No private API roots, credentials, recordings, user screenshots or raw provider errors in tracked files or diagnostic output.
- Apply least privilege to both Tauri `AppManifest` and window capabilities. Check the calling window in Rust. Keep keys native after entry. Secrets typed into a local configuration form briefly transit that form. Clear it, refuse redirects, never carry secrets to a new origin, and scrub inherited provider variables before workers start.
- Expose actual platform capabilities. A Windows fallback is not native parity. Measure visible output and external state. Report operating system, hardware and provider separately.

## 4. Verify before committing

Run the full list below from the repository root before **every commit**. See [setup](CONTRIBUTING.md#setup) for prerequisites. Verify both Cargo projects with `--locked`. Include the README, roadmap and affected docs in the same commit as any user-visible capability change.

Keep the README opening clear about our role as an independent, open-source alternative to ChatGPT’s Skydive. Follow it with an interaction someone can try. Explain the benefit before the implementation choice. Label the input method, platform and any sample data. Link claims to the [evidence log](docs/benchmarks.md) and keep proposed interactions clearly labeled. Confirm hosted macOS and Windows results before announcing cross-platform readiness. A queued or cancelled CI job supplies no product evidence.

~~~sh
npm test
cargo fmt --all --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
npm run test:desktop
node scripts/check-contract.mjs --staged
~~~

When changing launcher UI, focus handoff, AX traversal, browser actuation or input synthesis on a Mac with the signed preview installed (`npm run dev:mac`), also run `npm run test:interaction`, `npm run check:access:mac` and `npm run check:chrome-ax:mac` (which drives the signed bundle against a real non-headless Google Chrome window in an isolated `/tmp` profile without touching personal windows).

### Testing budget and scope

**There is no budget limit for testing.** The project owner has authorized paid Kie.ai testing with the configured account and synthetic text. No spending ceiling or cumulative request cap applies to that testing. Continue matched tests as needed to establish quality, failures and latency. Choose a reproducible sample count for each run and record all attempts, including incomplete requests. Report available usage and leave unreported costs unknown.

Keep hosted runs separate from offline CI. Each operator must authorize their own account and data scope. A testing budget never grants access to personal windows, files, accounts, microphones, production actions or publication. Preserve per-turn authority, interruption, timeouts, bounded concurrency and provider rate limits. Keep first attempts in the denominator and never retry a mutation to resolve uncertainty.

Require a reproducible negative control, a late-cancellation case, a target change and a missing-result case for any additional action class. Only promote a capability when the matching [release gate](ROADMAP.md) passes.

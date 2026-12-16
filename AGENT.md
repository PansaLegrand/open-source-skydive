# Engineering charter · Open Source Skydive

**Mission.** Build a cross-platform computer-use copilot that listens while it observes and acts in real applications. A person can correct the target mid-task, see the answer as a mark on their screen and take back control immediately. The native host owns authority regardless of which model supplies proposals.

This is the working contract for maintainers and coding agents. Read [the roadmap](ROADMAP.md), [the interaction contract](docs/product.md), [the Pages acceptance test](docs/first-task.md), [model decision](docs/model-selection.md), [reference research](docs/skydive-research.md), and [benchmark design](docs/osworld-and-modularity.md). Use the current implementation table in [README](README.md) for shipped behavior. Research describes possibilities. Only a measured result can close an acceptance gate.

## 1. Admission test for every change

Identify the utterance, what changes in the selected app, how the user can interrupt, and what independent observation will prove success. A change must advance a roadmap milestone, repair a regression, improve safety or make that evidence repeatable. Name the milestone and test in the change description.

- **M1 release gate** — one compact voice and text session, verified Pages document creation and a separate spoken correction and reversible operation in an external macOS app. Keep Windows compiling and test the shared contract on both systems from day one. A mock proves ordering only.
- **M2** — generalize to unrelated apps and demonstrate the complete Windows path on hardware.
- **M3** — compare correctness, latency, cost and reliability under matched workloads. Include real voices and independently scored tasks.
- **M4** — qualify local inference and an approachable, signed, recoverable installer.

When a test requires a person, a subjective judgment, a permission grant or unavailable hardware, record its exact TODO in ROADMAP.md. Commit completed work and continue the next independently testable outcome. Use a disposable scenario from the benchmark design or B09 when a decision needs evidence. Preserve all release thresholds. Defer new live SaaS connectors, app-specific plan variants, personal memory, recipe marketplaces, cosmetic practice features, unrelated provider integrations, extra platforms and robotics. Existing practice is a regression fixture. Keep application extensions outside the planner and controller even after the freeze. Do not use a connector or a human operator as proof of computer use.

### Current development priority

Follow the [next commits](ROADMAP.md#next-commits-in-order). Reproduce the exact user request `open a new doc in pages` before changing the router. For each change, name the B10 case or spoken correction it advances, what prior work stays untouched, the user-visible result, the refusal path and the independent check. Keep existing regression tests. Record any hardware or human dependency in the roadmap.

- One entry point for speech and text. Keep the microphone off on startup. Do not add a launcher alias for a compound goal, a new mode selector, a default window picker or a mandatory tutorial.
- One host owns scope and dispatch. Preserve the user's wording across a declined permission or an unavailable capability. An explicit local launch fallback earns no creation credit. Keep unsupported effects disabled.
- A compact launcher must change the actual native hit area. Stop, a real sharing indicator, keyboard access, target identity and reconciliation must survive the redesign. Test loss of focus during planning and correction before dispatch.
- Keep B09 and OSWorld in their assigned milestones. Prioritize passing the ordinary desktop journey over additional mock feature coverage. Keep the existing safety suite green.

### Supervised billing work

Use [B09](docs/company-billing.md) as a future integration gate. Today only synthetic data is permitted in the benchmark. Folder access, account selection, screen sharing, submitting external changes and sending documents are separate grants. Never wait for a final Save if earlier keystrokes can autosave. Hand over before opening private payment or authentication views. A submitted support case is not proof of corrected invoices. Run `npm run bench:billing` when changing the contract. The simulated tests alone cannot qualify real use.

## 2. Execution authority

All device effects originate in the trusted Rust host. Keep a single session owner and a separate practice controller. Separate read-only overlays from operations that can change state.

| Tier | Examples | Minimum required behavior |
|---|---|---|
| Tier 0 · read-only | Local observation, preview, clarification, ink | Can begin during speech. Consent precedes any transmission. Revoke stale work immediately. Scrolling a real application changes its state. |
| Tier 1 · reversible or bounded | Select a known object, change zoom, launch an app | Require scoped explicit intent, a fresh view, a single-use typed permit and independent readback. One unresolved effect at a time. The inverse must be known and safe before offering Undo. |
| Tier 2 · consequential | Send, overwrite, purchase, delete, change permissions | Disabled in this development build. Future work requires trusted UI, an exact destination and payload, fresh one-use approval, verification and reconciliation. Silence or a timer cannot authorize anything. |

1. Keep `crates/controller` dependency-free. Bind the operation to `arm_action`, call `authorize` at dispatch, move the permit into the actuator and preserve `Decision` outcomes. Never construct authority in JavaScript or a provider message. A launch acknowledgement is only a request. Require fresh OS evidence.
2. Retire stale IDs on stop, scope loss and takeover. Keep `Unknown` locked until verified or explicitly reconciled by the user. Do not issue a dependent mutation while its prerequisite remains unknown. An RAII guard must release busy state on failures and dropped futures. A receipt must outlive its IPC requester.
3. Stop is local. The global stop detector must not wait on network, the planner, the renderer or an accessibility query. Before enabling generalized input, establish physical takeover and speech-onset gating in the same path. Track and release only agent-held inputs. Run delayed-observation and late-completion tests.
4. Screen and accessibility content are untrusted evidence. An image or observed text never grants authority. Keep image-bearing proposals read-only. Require separately authorized intent for any future effect. A partial JSON fragment cannot authorize anything.

## 3. Architecture boundaries

| Location | Responsibility |
|---|---|
| [controller](crates/controller/src/lib.rs) | Instructions, one-shot authority, readback and reconciliation |
| [computer-use](crates/computer-use/src/lib.rs) | Window identity, coordinates, capture, semantic targets, user priority, driver traits and fake backend. No Tauri or provider dependency. |
| [realtime-session](crates/realtime-session/src/lib.rs) | Monotonic timeline, bounded audio, cursor history, latest frame, interruption and replaceable model wire protocol |
| [native host](apps/desktop/src-tauri/src/main.rs) | Session owner, transport, capture lifetime, overlay, launcher and narrow IPC |
| [desktop UI](apps/desktop/ui/) | Display status, obtain explicit choices and show feedback. Never choose a target for a model-authorized mutation. |

- Use async cancellable inference, bounded channels and explicit backpressure. Drop superseded video frames. Keep the provider frame budget independent of local tracking. One completed Chat Completions response, even over SSE, cannot prove a live voice session.
- Use native window identity and semantic targets before pixels. Re-resolve immediately before use. A screenshot mark belongs on that image unless bound to a validated live surface. A crop never authorizes a click. Do not represent a polling interval as measured latency.
- Keep real and simulated actions separate. No desktop input posting from Guide. No direct provider-to-OS bridge. Never add an arbitrary shell or dynamically evaluated model output.
- Capture only explicitly approved media. No permission prompts on startup. Never silently change provider, device, application, or capture scope. Abort live transmission on stop, scope loss or host shutdown. No private API roots, credentials, recordings, user screenshots or raw provider errors in tracked files or diagnostic output.
- Apply least privilege to both Tauri `AppManifest` and window capabilities. Check the calling window in Rust. Keep keys native after entry. Secrets typed into a local configuration form briefly transit that form. Clear it, refuse redirects, never carry secrets to a new origin, and scrub inherited provider variables before workers start.
- Expose actual platform capabilities. A Windows fallback is not native parity. Measure visible output and external state. Report operating system, hardware and provider separately.

## 4. Change and release gates

Run the entire verification list before every milestone commit. Include user-visible capability changes, corresponding README, ROADMAP and affected docs in the same commit. Ensure both lockfiles work with `--locked`. Confirm hosted macOS and Windows results before announcing cross-platform readiness. A queued or cancelled CI job supplies no product evidence.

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

Run paid probes separately, only with explicit credentials and consent. Require a reproducible negative control, a late-cancellation case, a target change and a missing-result case for any additional action class. Only promote a capability when the matching [release gate](ROADMAP.md) passes.

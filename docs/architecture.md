# Desktop architecture and decision record

See [AGENT.md](../AGENT.md) for the hard anti-drift rules governing this architecture.

## Mac access and rebuilds

[One native check](../crates/computer-use/src/macos_access.swift) covers the editor, focused controls, event timestamps and motion checks. macOS can grant event listening through Accessibility even without a separate Input Monitoring row. The fallback verifies keyboard access using an unscheduled listen-only tap. The priority Stop thread uses a local availability flag to avoid waiting on an Accessibility call. This flag cannot authorize an effect. The composer refreshes only the capability report on focus and rejects a response for an older turn.

[The managed preview](../scripts/mac-preview/manage.mjs) checks the certificate, bundle identifiers and both designated requirements before swapping the verified application pair. A changed signer stops installation. A local identity cannot establish public distribution trust.

## Shared agent execution

The [execution audit](agent-loop.md) maps the request, native checks, Pi tool-result protocol, supported continuations and remaining specialist contracts. The [desktop menu](../apps/desktop/pi/catalog.json) and [operation registry](../apps/desktop/pi/tools.json) describe available choices. The host retains actual targets and permits.

## Voice and screen · 0.7.3 preview

[Whisper](../apps/desktop/src-tauri/asr/src/whisper.rs) verifies and loads one immutable set of weights per process on first use. A cancelled or failed load does not populate the cache. Native access is serialized with cancellation checks. Each call creates an isolated state, detects the spoken language automatically and omits prompt history. Static vocabulary bias is restricted to a [negative-control experiment](benchmarks.md#voice-and-screen-review).

[Offline recognition](../apps/desktop/src-tauri/src/voice/offline.rs) keeps partials local and display-only. Final speech can pause or stop locally. The mic gesture authorizes a single fresh final for the displayed planner. The model interprets typed text and approved transcripts.

The [planner](../apps/desktop/src-tauri/src/agent.rs) receives structured observations and proposes typed operations. The [Pi loop](../apps/desktop/pi/loop.mjs) and [native inspection checks](../apps/desktop/src-tauri/src/agent/reasoning.rs) let the model request up to three distinct binary states, one at a time. Each round includes the original goal and all verified observations. It can end with an answer or a single reviewed change to the last inspected ID. Earlier conditions are rechecked after inference and immediately before authorization. Unavailable observations, stale generations, repeated inspection or target substitution end the turn. For images the host selects a read-only instruction set with answer, clarification, semantic guide and region guide outputs. The native validator independently blocks all effects. The answer can seed a new local text turn only through a separate user choice.

In optional speech review a separate consent choice lets a model interpret a final question using an explicitly selected window’s accessible controls. The host verifies the window before disclosure, excludes history and media, accepts only a text answer or one observed element, then checks the same window and control again before using a mark. No action review can be derived from this voice guide.

The [Live schedule](../apps/desktop/src-tauri/src/live.rs) holds idle images locally until speech. If multiple images are actually delivered before the provider turn ends, a rectangle without an attributable source is still rejected. Apple Speech treats an empty final and the documented [no-speech error](https://developer.apple.com/documentation/speech/sfspeechrecognitiontask/error) as a discarded utterance. Operational failures end capture.

## Local speech · 0.7.2 preview

[Activity detection](../crates/realtime-session/src/utterance.rs), [model integrity](../apps/desktop/src-tauri/asr/src/model.rs), [recognition](../apps/desktop/src-tauri/asr/src/whisper.rs) and the [bounded audio worker](../apps/desktop/src-tauri/src/voice/offline.rs) have separate tests. The native Mac tap and Windows WASAPI device supply mono signed 16 kHz blocks. The device owner can release capture independently of a slow window inspection. Capture never waits for model inference.

For [Mac audio delivery](../apps/desktop/src-tauri/src/voice/mac/delivery.rs), a single tap can emit many 20 ms blocks together. Start the delivery worker before the tap and allow up to 32 queued blocks for guarded local capture. At delivery, a block queued longer than 100 ms, an overrun or a disconnected receiver revokes the local speech lease. The queue limit bounds memory separately from the age check. The unguarded Live Guide queue retains its previous five-slot drop policy. The local composer can restore a turn-bound static failure reason without retaining any sound in the status message.

The local gate assigns a generation on onset. That generation follows a complete utterance through a single pending job slot, decoder cancellation callback and final delivery. Queue overflow, capture stalls, Stop, deadline or supersession revoke older results. The session owner accepts at most one final for the current onset. The native host validates the exact final before accepting a planning request. [Build and test instructions](offline-voice.md).

## Local document operations · 0.7.1 preview

The [copy workflow](../apps/desktop/src-tauri/src/session/copies.rs) receives validated title, body or replacement fields. Native pickers choose files. The provider cannot supply paths or save a file. The Office library accepts structured data and bytes.

The [Office reader](../apps/desktop/src-tauri/office/src/lib.rs) limits input, expanded parts, XML and match counts. It validates relationships and resolves the body or listed slides before projecting the eligible text runs. After replacement it parses the result again, compares logical text and checks package parts. A separate [storage adapter](../apps/desktop/src-tauri/src/session/copies/storage.rs) rechecks the original digest before writing, stages the data in the chosen folder and rechecks cancellation before publishing without replacement. A verified result requires reading the published bytes and checking the input again. A missing readback blocks further work until reconciliation.

### Checking a partial launch before publication

[Proposal feedback](../apps/desktop/src-tauri/src/agent/feedback.rs) reports a partial or unavailable capability to Pi. One re-evaluation may retain the same eligible proposal or choose from read-only alternatives in the original scope. An unavailable app, declined image or unsupported editor cannot induce a new automatic mutation. A failed model call never runs a local substitute.

## Compact desktop entry · 0.7 preview

The [native symbol](../apps/desktop/src-tauri/src/symbol.rs) uses an AppKit nonactivating panel on Mac and a separate Win32 no-activate window on Windows. The main Tauri window starts hidden, expands for editing or consent and can collapse without destroying the session. The host publishes short trusted activity labels. Stop has a dedicated receiver and does not require a provider reply. Idle leaves microphone and capture off and skips Escape polling. Explicit shortcuts use OS registration.

The [local listener](../apps/desktop/src-tauri/src/session/handsfree.rs) binds the final transcript to a generation. Text-only and read-only Guide omit history. The default voice path sends the final transcript, local date, platform and app inventory with no history or window. A compact mic gesture opens the composer bound to the original native turn. A stale gesture or restored transcript cannot authorize a request. Optional speech review is available in Settings. **Plan in** a selected window adds explicit scope, visible control and row labels, states and recent turns. No provisional speech or microphone audio enters these planner calls.

The [foreground hint](../apps/desktop/src-tauri/src/session/focus.rs) lives separately from the explicit shared window. It cannot become a provider input, a capture target or an action permit. A local window command can convert it into a single-use suggestion. The host binds confirmation to the command and generation, checks the composer and target, yields focus and verifies the returned window. Stop, intervening focus loss and scope changes invalidate the hint. The Mac host checks the key window identity and hides it in one AppKit operation. When it still owns activation it yields through the system hide behavior described in [Apple’s cooperative activation guide](https://developer.apple.com/documentation/appkit/passing-control-from-one-app-to-another-with-cooperative-activation). It never forces an external process to activate. Uncertain return fails closed. The regular semantic preview, input guard, controller and readback checks still apply.

The [document task](../apps/desktop/src-tauri/src/session/document.rs) consumes separate observations for planning, final validation and readback. It can settle an existing receipt after Stop without issuing the next operation. A late result or a bystander retires the continuation. Local requests and model proposals share the launch-only offer when no qualified adapter exists. The [Mac diagnostic](first-task.md#read-only-mac-inventory) is independent and can never supply a permit.

## Implemented boundary · 0.6.0-dev.0

The desktop is a host for three separate windows. The main window chooses a target and requests work. Practice can only use a simulation state. The overlay can listen and fetch the most recent read-only marks. [AppManifest](../apps/desktop/src-tauri/build.rs), [capability lists](../apps/desktop/src-tauri/capabilities/) and native checks work together. Listening does not imply permission to emit or launch. The custom command manifest matters because [Tauri permits registered commands by default](https://v2.tauri.app/security/capabilities/).

### Two-tier desktop loop

- A dedicated native poll checks Escape edges every 12 ms when supported. Two presses within one second invalidate the session, cancel the planner and end Live. The independent tracking task samples active semantic marks on a 60 ms schedule. Polling can miss brief input. Neither period is a latency guarantee.
- The host refreshes the selected scope and validates typed proposals. It drops a cancelled Tokio task and rejects late results. A chat response can yield a validated read-only preview before completion. Only a final validated proposal can request a reviewed launch.
- Optional macOS Live requires a separate, explicit grant. The microphone bridge emits 20 ms mono PCM blocks. The host polls one selected window for in-memory snapshots, coalesces frames and limits delivery to one image per second. The speech detector is an energy threshold. There is no playback, full AEC, automatic selection or input posting in Live.
- Native target identity includes process ID and window ID. If refresh fails, stop the request. A static attachment clears selection. An attached image with a current window must match a locally captured frame. Do not infer coordinates of another application from an arbitrary upload.
- On a semantic guide, the visible target is resolved again before display. The tracker hides an unfocused mark and retires invalidated elements. Uploaded images stay on their preview. The one-request visual fallback downsamples the window to at most 1280 pixels on the long edge. The host checks focus, window identity, geometry, disclosure and overlapping controls after inference. It compares a 16 × 16 luminance grid over the predicted box with a new local capture, using the Live change threshold. The display timer starts after inference. Only the signature and coordinates survive for tracking. Similar-looking replacements can escape visual detection, so the estimate grants no action. Live marks are approximate, short-lived, read-only and gated by recent frame and focus. The optional [frame change monitor](../crates/computer-use/src/changes.rs) coalesces local SCStream or Windows Graphics Capture events for Follow steps. Hosted guidance still takes separate scoped snapshots. Accurate live pixel tracking remains open.

### Module ownership

| Module | Current responsibility |
|---|---|
| [computer-use](../crates/computer-use/src/driver.rs) | DisplaySurface, SemanticSurface, UserPriorityMonitor, OverlaySurface and permit-only InputActuator. Deterministic fake with scope and stale-view checks. |
| [macOS](../crates/computer-use/src/macos.rs) · [capture bridge](../crates/computer-use/src/macos_capture.swift) | CoreGraphics listing, scoped AX and bounded ScreenCaptureKit screenshots with no temporary JPEG. |
| [Windows](../crates/computer-use/src/windows.rs) | Win32 enumeration, DWM physical bounds, UI Automation discovery (`Button`, `Hyperlink`, `MenuItem`, `SplitButton`, `TabItem`, `ScrollBar`), `IUIAutomationInvokePattern`/`ExpandCollapsePattern` activation, Per-Monitor V2 `SendInput` keyboard/Unicode/click/right-click/drag actuators with UIA hit-test vetoes and synthetic-tick tracking, cursor, Escape state and a bounded resize driver. The experimental [PrintWindow driver](../crates/computer-use/src/windows/capture.rs) renders one HWND to a bounded in-memory bitmap. Linux uses an unsupported fallback. |
| [realtime-session](../crates/realtime-session/src/lib.rs) | Monotonic timestamps, bounded audio and cursor history, latest-frame policy, interruption generation and provider wire interface. |
| [planner](../apps/desktop/src-tauri/src/agent.rs) · [stream parser](../apps/desktop/src-tauri/src/agent/chat.rs) | Chat Completions and [Responses](../apps/desktop/src-tauri/src/agent/responses.rs) proposals. The host sends selected metadata and recent turns on explicit submission. No authority from a transport fragment. |
| [Live](../apps/desktop/src-tauri/src/listening.rs) · [transport](../apps/desktop/src-tauri/src/live.rs) | Device and network lifetime, typed read-only provider events, bounded audio queue and newest-frame delivery. The connection task owns its own rate limiter. |
| [session](../apps/desktop/src-tauri/src/session.rs) · [overlay](../apps/desktop/src-tauri/src/overlay.rs) | Scope, recent turns, separate priority and tracking tasks, display lifecycle and decision authority. |

### Native editor authority

[Session state](../apps/desktop/src-tauri/src/session/owners.rs) groups the selected target, turn execution, voice lifecycle and reviews under one owner. [Proposal handling](../apps/desktop/src-tauri/src/session/proposal.rs) and [post-proposal consent](../apps/desktop/src-tauri/src/session/consent.rs) check one-request media and editor scope across both typed and final spoken requests. A live image can support a read-only guide. An editor change must carry an independently observed draft ID on a focused editable AX or UI Automation field that passes [credential vetoes](../crates/computer-use/src/privacy.rs); Pages, TextEdit, Word and Notepad add document-identity checks. The [buffer driver](../crates/computer-use/src/buffer.rs) binds text, selection, document and window to that ID, verifies the full plain-text result and prepares an expiring inverse. [Menu and disclosure presses](../crates/computer-use/src/press.rs) use role-based eligibility with consequential-label vetoes and a readable collapsed state. The OS adapter must independently observe expansion after a single press. A label such as New or Blank alone cannot authorize creation.

### Scoped functions and walkthroughs

The desktop [function schemas](../apps/desktop/src-tauri/src/agent/registry/desktop.rs) come from the locally verified Pi menu. Both protocols use one complete call and strict native arguments. The native function adapter converts the proposal into the existing typed plan and retains the actual target and permissions. The isolated browser and desktop scopes share the native registration contract. Their executors and grants stay separate. Both desktop protocols stream completed function calls. Validated read-only arguments can update the preview before the terminal event. The old structured-text path is available to comparison tests.

[Follow steps](../apps/desktop/src-tauri/src/session/pi/walk.rs) binds a short-lived grant to an existing semantic guide. The host uses input timestamps and two stable semantic observations. The [group reader](../crates/computer-use/src/group.rs) proves a child belongs to the original parent before and after reading it. Windows uses the owner chain and GUI menu owner. Mac checks Accessibility parentage, sheets and the active menu. The grant admits read-only guide updates. No child becomes the selected mutation target. It rechecks the window after inference. If controls change during planning, a structured mismatch can request one refreshed guide within the same four-request budget. A mismatch after a write never triggers automatic replay.

### Windows Guide

The [UI Automation worker](../crates/computer-use/src/windows/uia.rs) uses a single COM multithreaded apartment and one waiting slot. It starts from the selected window handle. It checks identity, owner, frame and title before and after enumeration. A slow or expired query cannot keep a caller waiting beyond its 500 ms receive budget. An unresponsive COM call can still occupy the worker. New requests fail closed while the slot is full.

Inspect at most 512 nodes through fourteen levels and expose up to 128 controls. Read a name only after checking process, role, geometry, visibility and password status. Descend through document containers, projecting windowless web-document (`UIA_Document`) and browser-omnibox `Edit`/`ComboBox` fields via `Name`, `AriaProperties` `placeholder` or `HelpText` (never reading `ValuePattern::CurrentValue`) while skipping `HWND`-backed Win32 `EDIT`/`RichEdit` controls, password fields and unknown subtrees. Static text requires the separate local preview. Native tab and scroll actuators read state through SelectionItem and RangeValue patterns on a separate apartment. Identity includes parent path, label, owner and native control identifiers. A changed identity retires the mark. The Controls indicator can initially appear unavailable while COM starts. The selected window result is authoritative for that observation.

### Windows resize

The [native Windows driver](../crates/computer-use/src/windows/resize.rs) accepts only a width change of 80 physical pixels on an eligible foreground window. It verifies visible bounds, outer bounds, DPI, monitor and the foreground process before dispatch. It checks the input tick and cancellation generation immediately before one asynchronous size request. It never moves, raises or activates the window. Two consistent observations of the requested geometry are needed to verify the change. An uncertain result stays locked pending reconciliation.

### Local control review

The [native review](../apps/desktop/src-tauri/src/session/assist/review.rs) binds one observed control to its ID, role, label, bounds, window and current state for 30 seconds. The host supplies the review text. Changing the control or its binary state invalidates the review.

On macOS, **Try sample** opens the exact paired Reports bundle through the one-use launch controller. It inspects the new window locally and prepares a command. No settings change until the user submits one. A digest in the signed launcher binds the sample executable to this build. Binary control actuation (`AXCheckBox`, `AXRadioButton`, `AXTab`, `AXTabButton`, `AXDisclosureTriangle`) uses general semantic role checks plus token-aware consequential-label vetoes across any standard application window—never a fixture-specific control allowlist. Incomplete scans and duplicate labels block writes. A fresh query must find the same live element with the expected new state. A delayed or missing readback keeps the result uncertain.

### Same-window sequences

A [window task](../apps/desktop/src-tauri/src/session/window_task.rs) keeps the original request and date. A submitted task authorizes routine operations in the selected window. The host uses one-use permits for each step. Only a verified intermediate result can carry the goal forward. Unknown results, loss of scope, interruption or user input during replanning stop the sequence.

The host grants 30 seconds to start the next planning turn, checks the original process, handle, title and permissions, then observes the current controls. It supplies structured receipts and fresh IDs. It rejects cross-app launches, file moves and Undo inside a window continuation, while permitting iterative multi-step adjustments (such as repeated width steps, control toggles or verified consecutive scrolling on the same bar) within the ten-operation budget. Each step consumes a fresh permit. A terminal `window_action` retains the previous takeover check without granting a further turn. The host checks every step automatically against the granted scope. Stop and corrections retire the remaining work without reversing verified changes.

### Reviewed source answers

After one explicit grant the [source reader](../apps/desktop/src-tauri/src/agent/source.rs) exposes only Pi’s read-only `answer` function. It binds the original question, connection and local task date to a bounded snapshot. A manual preview uses the date of preview. The source request excludes the ordinary desktop context and history. The model returns passage IDs, an assessment of sufficiency and, optionally, structured calculations. The native host resolves one to six distinct IDs to verbatim passages. Its [arithmetic](../apps/desktop/src-tauri/src/agent/source/math.rs) accepts quoted numeric tokens or previous results, evaluates at most six operations with up to twelve inputs apiece, and substitutes the computed values in plain text. Supported calculations include sums, differences, products, quotients, percentage change, share of a total and elapsed minutes on one day. Exact decimal arithmetic rejects zero denominators, overflow and results that would require rounding beyond four decimal places. No executable expression is accepted.

The host discards invalid references, ambiguous operands and stale replies. When the model reports insufficient information, the explanation has no draft destination. The review UI shows quotations and equations separately. Only the stored answer can enter a fresh local draft review. These checks cannot establish that the excerpt was complete, every claim follows from it or every relevant row was selected.

### Local Assist

Only the launcher can invoke [start_assist](../apps/desktop/src-tauri/src/session/assist.rs). [Native policy](../apps/desktop/src-tauri/src/session/routine.rs) identifies routine operations after full validation. The renderer passes a turn ID, never a sequence permission or operation arguments. Guide conversion and fixed shortcuts remain separate user requests. The host checks focus, identity, preconditions and physical input before dispatch and verifies the result.

A row guide can leave a [short-lived reference](../apps/desktop/src-tauri/src/session/assist/reference.rs). The model resolves a description or correction against the current observation. Rust checks the selected element ID, exact unique row, list membership, window, position and local file identity. Row order can change between guide and selection, but a different file cannot inherit a prior reference. Recheck again at dispatch.

Stop, new speech and loss of audio integrity invalidate pending work. Stop retires the native session before hiding the overlay. During an OS call, reconciliation stays locked until the issuer returns. A stopped turn can settle its receipt without reviving the old command. Missing proof requires inspection. [Reproduction and limits](local-assist.md).

### Launcher

A direct `open_app` proposal can run after the normal native checks. For an explicit app-first request, `open_for_task` can start automatically when Pi is holding the same request and the session is current. The host must match the original one-use task within 30 seconds. The [launch worker](../apps/desktop/src-tauri/src/session/launch.rs) rechecks the original request, planner, selection and turn. An accepted launch retains the original task in the [native continuation](../apps/desktop/src-tauri/src/session/continuation.rs). A verified receipt may identify a single focused window. The title is shown locally for approval. **Continue with labels** consumes that review, checks the same process, window, application and title and runs a read-only model turn. When the controls change within that same scope, the host discards the previous result and asks once more with fresh observations. Both calls suppress partial previews. No failed provider call or mutation is retried. It cannot relaunch, inspect a binary state or write. Unknown launch outcomes remain locked. Simple launches and Pages launch-only fallbacks never arm this continuation.

**Run window steps** consumes the same one-use launch review with an explicit action grant. Only that choice resumes Pi with the progress menu. The native host rechecks the window, control identity, physical input and focus before the next effect. Focus has its own permit. The same-window loop offers a final focused edit for a separate review and refuses direct edits, further launches and unrelated operations.

A direct public search begins with a bounded `request_search_scope` proposal. The [native session](../apps/desktop/src-tauri/src/session/search.rs) validates a public DNS hostname and non-sensitive query without verbatim prompt-substring matching, binding them to one initial turn. The launcher returns only its ID. A resumed goal cannot request another search. The [browser adapter](../apps/desktop/src-tauri/src/session/search/conversation.rs) exposes each new observation to the same [tool loop](../apps/desktop/src-tauri/src/session/pi/tools.rs) as editor and launch work. Only the requested operation on the current target can be performed. A lost or invalid decision stops the task.

The [normal-profile Mac Chrome driver](../crates/computer-use/src/browser/search/normal.rs) launches or focuses the user's ordinary Google Chrome via LaunchServices (`/usr/bin/open -a "Google Chrome"`, never `--incognito` or a throwaway profile) after yielding Skydive's active composer (`symbol::yield_composer`) under macOS 14+ Cooperative Window Activation. It asserts `AXManualAccessibility` and `AXEnhancedUserInterface` on the browser process, traverses `<header role="banner">` and form controls ahead of dense `<main>` feeds (`AXPlaceholderValue` included), filters small floating Chrome utility `CGWindow`s (`< 360×240`), dispatches private-source clicks and keystrokes at `kCGSessionEventTap` (`1`, downstream of `.hidSystemState` so synthetic input never self-triggers physical takeover), and attaches the verified results window to `Session` for follow-up actions. Definitive pre-input readback failures (`NO_FIELD`, `UNFOCUSED`, `CHANGED`) settle as `Decision::Mismatch` (`Idle`), reserving `PendingReconciliation` strictly for uncertain post-dispatch outcomes (`UNKNOWN`). The separate [headless CDP trial driver](../crates/computer-use/src/browser/search/chrome.rs) remains available for offline CI (`Chrome::headless_trial()`), while [`npm run check:chrome-ax:mac`](../scripts/mac-preview/verify-chrome-ax.mjs) verifies the real signed-app Cocoa AX + `kCGSessionEventTap` stack against an isolated `/tmp` Chrome profile.

An exact match and an explicitly reviewed launch both arm an operation in the controller. The worker consumes a non-cloneable permit, calls the platform launcher and independently reads the frontmost bundle path and visible owner PID on macOS. Windows checks for a new or focused visible matching application window. A successful OS launch request without matching evidence leaves the controller in reconciliation. Aliases, background-only apps and identical process names can limit what a name match proves. This checks application visibility only. It never proves a document opened or an edit occurred.


### Invariants in `crates/controller`

| Operation | Precondition | Outcome |
|---|---|---|
| `arm` | New increasing ID and no unresolved proposal | Capture view, requested mode and expected result |
| `cancel_through` | Any local ID | Raise watermark, retire unissued proposals through that ID |
| `dispatch` | Active ID, Act mode, identical view, no issued effect | Permit exactly one mutation |
| `observe` | Issued ID, same window and target, newer revision, concrete value | `Verified` or `Mismatch` consumes the proposal |
| `observe` without proof | Missing, wrong or old observation | Returns `Unknown` and locks out new mutations until reconciled |
| `acknowledge_reconciled` | Explicit human confirmation matching pending ID | Releases an `Unknown` reconciliation lock |

`Guide` has no write permit. A late cancel from an older instruction cannot cancel a newer one. Interrupting after dispatch never claims rollback; the host reconciles it. Full `Decision::as_str()` variants propagate across IPC instead of collapsing to booleans.

## Target process model

~~~mermaid
flowchart LR
    UI[Local shell] --> C[Native session controller]
    V[Global Esc×2, speech onset & physical input] --> C
    A[Window adapter] --> O[Scoped observations]
    O --> C
    C --> R[Filtered context]
    R --> P[Async streaming planner]
    P -->|Typed proposal| C
    C -->|Approved step| A
    C --> I[Click-through overlay]
    C --> M[Local memory]
    A -->|Independent result| C
~~~

**Trusted host.** Own device grants, native observations, hotkeys, microphone lifecycle, physical input priority, pending commitments, abort handles, and final dispatch. Slow inference, OCR, network I/O, and disk I/O never hold the session mutex.

**Shell.** Keep the control surface and overlay dependency-light. Never return stored provider keys to JavaScript. Clear the local settings form after entry. Enforce Tauri v2 per-window capabilities and Rust window-label checks. Approval controls belong to the host.

**Planner.** Keep the planner behind an async, cancellable interface with bounded multi-turn history. Inputs are scoped observations, user goal, and verified progress. Outputs are strictly typed proposals validated against live observed element IDs and image-safety rules.

**Model worker.** A future local model worker (M4) should be independently restartable over stdio/named pipe with bounded queues, budgets, and cancellation. A failed local load must never silently switch to a cloud service.

## Five module boundaries

Use the [engineering charter](../AGENT.md#five-boundaries-for-every-change) when extending these modules. The following table distinguishes current checks from work that still needs evidence.

| Boundary | What the checkout enforces | Remaining work |
|---|---|---|
| [Permit kernel](../crates/controller/src/lib.rs) | Dependency-free, safe `no_std` Rust. Every typed operation must implement `ActionPolicy`. Only bounded operations in Act mode can be armed. Authorization rechecks the tier before issuing a non-cloneable permit. Guide cannot issue an effect. | Keep consequential operations disabled. Before enabling any, prove that edits, retargeting, Stop and replay invalidate the exact approval. |
| [Drivers](../crates/computer-use/src/driver.rs) | Desktop and FakeBackend implement display, semantic and priority interfaces. Native and fake actuators consume permits. Ambiguous windows fail closed. Windows PrintWindow capture, UIA tab/scroll/focused-field drivers and Shell-backed File Explorer identity compile and pass unit checks. | [FakeDesktop](../crates/computer-use/src/fake.rs) covers all six semantic operations and scoped JPEG fixtures. Display scaling, streaming capture and real app behavior still need hardware tests. Browser list receipts currently have their own adapter. Qualify real Mac and Windows hardware behavior separately. |
| [Pi](../apps/desktop/pi/loop.mjs) and [native bridge](../apps/desktop/src-tauri/src/session/pi.rs) | One worker can span verified window steps and an approved app transition. Both isolated browser tools and ordinary [desktop functions](../apps/desktop/src-tauri/src/agent/registry/desktop.rs) bind strict function calls through the shared [registration contract](../apps/desktop/src-tauri/src/agent/registry.rs) (`schema + tier + executor`). Rust checks the session and receipts. | Consolidate top-level `Plan` variants into reusable scoped tools without expanding grants. Keep app extensions outside the kernel. |
| [Provider transport](../apps/desktop/src-tauri/src/agent/tool_stream.rs) | Streamed function-call decoders on both Responses and Chat handle fragmented SSE, inert keepalives and sealed terminal envelopes. [OS credential storage](../apps/desktop/src-tauri/src/vault.rs) and the SHA-256-pinned [offline worker](../apps/desktop/src-tauri/src/session/local.rs) live outside the planner prompt path. | Split remaining domain validation out of wire decoders and qualify clean-machine local weights and provider traits. |
| [Media](../crates/realtime-session/src/utterance.rs) and [voice](../apps/desktop/src-tauri/src/voice/local.rs) | Local input normalizes to CommandEvent with multilingual Whisper auto-detection. Onset interrupts, local TTS replies cut off on acoustic onset, partial text stays local and approved final speech shares the typed proposal and consent path. | The optional Live guide is a separate read-only path. Cloud ASR, full AEC and physical `<150 ms` cross-app speech timing remain open. |

`npm run check:contract` uses [Cargo metadata](../scripts/boundaries.mjs) for both workspaces, including renamed, optional and target-specific direct dependencies. Review the allowed dependency roles alongside a justified module change. The check does not inspect transitive libraries or establish hardware behavior. The [release runner](../benchmarks/release/README.md) also checks named behavioral tests for stale permits, worker interruption, provider completion and speech corrections.

## Decisions

### Current module ownership

The [launcher](../apps/desktop/ui/launcher.js) owns the active session view. [Voice](../apps/desktop/ui/voice-ui.js), [consent](../apps/desktop/ui/consent-cards.js), [settings](../apps/desktop/ui/settings-panel.js) and [sources](../apps/desktop/ui/sources-panel.js) each own their controls. The native smoke switch gates the test module.

Rust separates [prompt construction](../apps/desktop/src-tauri/src/agent/prompt.rs) from [proposal validation](../apps/desktop/src-tauri/src/agent/validate.rs). [Inference](../apps/desktop/src-tauri/src/session/proposal/infer.rs) runs outside the session lock. [Publication](../apps/desktop/src-tauri/src/session/proposal/publish.rs) rechecks the active turn and consumes its worker slot once. The [Mac dispatcher](../crates/computer-use/src/macos/actions.rs) consumes a permit before routing to a private [action module](../crates/computer-use/src/macos/actions/).

### Named window handoff

For a standalone width change, the provider must return a nullable app field. Rust validates explicit names against the installed catalog. Multi-step tasks cannot change windows. A new scope goes through [local review](../apps/desktop/src-tauri/src/session/consent.rs) and [identity checks](../apps/desktop/src-tauri/src/session/proposal/resize.rs). A reviewed change binds a window and process, title, app, frame, 30-second lifetime and the original request. Input monitoring starts at approval before asynchronous inspection.

The [focus driver](../crates/computer-use/src/focus.rs) requires one eligible destination. Only the native host holds the permit. Cooperative activation uses an existing process on Mac or the validated foreground-window API on Windows. A missing or uncertain receipt stays locked. The [host](../apps/desktop/src-tauri/src/session/assist/activation.rs) checks two foreground samples and obtains a separate permit for the later resize. No planner response can request an unreviewed focus transfer. The device behavior is still unqualified.

### ADR 01 · Own the controller, reuse agent loops

**Decision.** Embed [Pi Agent Core](https://github.com/earendil-works/pi/tree/main/packages/agent) for general model turns, tool scheduling and tool-result follow-ups. Keep one native Rust owner of the human request, sharing grants, provider settings, OS observations, effect authorization and verified receipts. Maintain the existing Kie Responses profile and Chat Completions adapter. Pi AI supplies the local message and validation utilities. A provider change requires separate evidence.

The [worker](../apps/desktop/pi/loop.mjs) retains Pi’s conversation across a typed decision, reviewed capabilities and a return to the outstanding goal. The [scope protocol](../apps/desktop/src-tauri/src/session/pi/goal.rs) binds the next turn to the worker ticket, original words, settings and verified results. The [tool runtime](../apps/desktop/pi/functions.mjs) carries ordered receipt IDs. Neither credentials nor action permits enter Pi.

**Interruption.** In the [two-tool experiment](benchmarks.md#b01--sequential-interruption), Pi steering alone allowed the second tool in all 25 runs. Both an abort and a separate generation check suppressed it in all 25 runs. On Stop, revoke the native turn immediately, abort inference and terminate that worker. Treat any later tool result as stale. The controller reconciles dispatched operations independently.

**Decision catalog.** The [Pi policy](../apps/desktop/pi/decisions.mjs) selects packaged decision names from the granted scope and the current transcript. The host checks that each choice is supported, reconstructs instructions from the same immutable catalog and validates the provider response. The worker echoes the terminal decision by name. It cannot replace the held arguments. Speech sharing options, images, verified effects and control reads each constrain the available decisions. The two provider transports use this same contract.

**Current boundary.** Each normal `propose` request, including approved speech, images and read-only launch follow-ups, uses [the single-use bridge](../apps/desktop/src-tauri/src/session/pi.rs). Pi schedules the next model request and supplies the ordered results of the tools it executed. The host validates the transcript against native observations and assembles the provider prompt locally. The old Rust inspection loop is only compiled for tests and debug comparisons. Pi has no fallback to that loop. For a compound task `await_launch` holds the original Pi worker across dispatch and the new window disclosure. The host resumes the one-use channel only after the exact goal and receipt match. With the labels-only grant, Pi switches to read-only guidance and requests `reobserve_window` after each proposal. If the host reports changed controls, Pi discards the proposal and requests one new inference using the fresh observation. The host independently enforces the same scope, single retry and stable result. A lost response or a different window stops the request. Cross-request history and disclosure remain native. Live streaming, practice and standalone model probes are separate paths.

**Native function calls.** Both the [scoped browser path](../apps/desktop/src-tauri/src/session/pi/report.rs) ([functions.json](../apps/desktop/pi/functions.json)) and ordinary [desktop planning functions](../apps/desktop/src-tauri/src/agent/registry/desktop.rs) use the shared [native registration contract](../apps/desktop/src-tauri/src/agent/registry.rs). Each entry binds a strict function schema to a named native executor and tier. Host bindings ([browser](../apps/desktop/src-tauri/src/session/pi/registry.rs) and [desktop](../apps/desktop/src-tauri/src/agent/registry/desktop.rs)) reject duplicate names, unknown executors, unsupported tiers and incompatible arguments. Only the schema is advertised. The model cannot name an executor or provide its risk level. Offer and argument binding recheck the current scope. The controller independently classifies the concrete operation before issuing a permit. The [streamed function decoder](../apps/desktop/src-tauri/src/agent/tool_stream.rs) and [wire adapter](../apps/desktop/src-tauri/src/agent/functions.rs) accept exactly one complete offered function across Responses and Chat Completions. In the developer report task, Pi runs browser tools directly with the provider’s call ID across up to four calls; in interactive desktop turns, Pi sequences control inspections and verified window steps while Rust holds effect payloads and consent cards.

**Evaluation.** The [Mac comparison and live results](benchmarks.md#pi-provider-benchmark) support keeping Pi for the reusable loop. The native reference has lower scheduling overhead. Live Kie reliability and Windows performance remain open. Use the [standalone harness](../benchmarks/pi/README.md) to distinguish worker, transport and model behavior.

**Migration.** The [scripted comparison](benchmarks.md#pi-desktop-comparison) covers the first worker integration. For an intermediate window action, Pi calls `await_verified_step` with no effect arguments. Rust attaches its one-use reply channel to the native task before preview. The launcher forwards completion only for an unchanged request. The host consumes the verified receipt, checks scope and physical input again, and passes a new turn and receipt ID to that waiting worker. Pi drops old control results from the next inference request and supplies the verified receipt ID. Rust compares it with its own record and assembles verified progress from native data. Missing workers, timeouts, Stop or unknown outcomes cannot start another model call. See the [resumption test](benchmarks.md#pi-and-verified-window-steps). Keep the existing native checks for identity, readback, interruption, disclosure and budgets throughout. Track [remaining work](../ROADMAP.md#next-commits-in-order). A scripted test cannot establish live provider or device parity.

### ADR 02 · Codex is optional

Use [Codex App Server](https://learn.chatgpt.com/docs/app-server) over stdio as a possible post-M4 specialist for project-scoped programming tasks. Users explicitly connect their own installation and authentication. An external agent cannot approve or post desktop events.

### ADR 03 · Resolve a control before using pixels

1. Prefer a trusted app command with a stable object ID and a readback operation.
2. Use an explicitly invoked browser integration for semantic document elements.
3. Use OS accessibility elements (`AXUIElement` / UIA) and supported actions where available.
4. Locate missing elements with OCR or a vision model on a scoped window crop.
5. If confidence, identity, or freshness is insufficient, switch to a numbered `clarify` question.

Re-resolve before acting. A screen coordinate is valid only for its scope, display transform, revision, and freshness budget.

### ADR 04 · Defer SaaS API connectors to post-M4 extensions

The v0.2.1 preview prototyped a hardcoded Notion REST integration inside `agent.rs` and `workflow.rs`. In `0.3.0-dev` we retired hardcoded SaaS connectors from the core runtime. Building bespoke cloud REST adapters before M1–M3 pulls the architecture away from real-time desktop computer use toward a narrow form-filler. App-specific APIs and MCP servers belong in post-M4 behind declared permissions and versioned schemas.

### ADR 05 · One request across speech and text

**Target for 0.7–0.9.** This is a migration plan. The [0.7 preview](#compact-desktop-entry--07-preview) builds on the [0.6 boundary](#implemented-boundary--060-dev0). See [the product brief](product.md) for interaction rules and [B10](first-task.md) for acceptance.

**One native session owns the request.** It records a task ID, turn generation, the intended outcome, candidate app, authorized scope and provider, granted data classes, the current operation if any and the last verified observation. A correction replaces a generation and retires unissued authority. Retain only the context needed to resume or settle a receipt. A task can span apps and still have only one active authorized surface at a time.

| Area | Current boundary | Migration and regression check |
|---|---|---|
| [Launcher UI](../apps/desktop/ui/launcher.js) and [app lookup](../apps/desktop/src-tauri/src/launcher.rs) | Typed requests go to the planner. OS lookup takes exact installed names. | Test compound requests with typed fixtures and live synthetic planning. |
| [Native host](../apps/desktop/src-tauri/src/main.rs) and [window configuration](../apps/desktop/src-tauri/tauri.conf.json) | A 560 × 295 main window expands to 560 × 640. The minimum size and focus behavior persist if only CSS changes. | Size the actual native window and input region. Show the idle symbol without activation. Save foreground identity on invocation before the text field takes focus. Collapse must preserve the session. Destroy and quit must revoke it. Keep the existing trusted origin and narrow capabilities or update both manifest and tests together. |
| [Session](../apps/desktop/src-tauri/src/session.rs), [speech](../apps/desktop/src-tauri/src/voice/local.rs) and [Live](../apps/desktop/src-tauri/src/listening.rs) | `begin_turn` excludes overlapping Live and Assist workers. They have separate lifetimes, settings and authorization. | Keep mutual exclusion. Introduce an explicit transition under the same session owner. Cancel and drain a superseded stream before changing recipients or granting a new effect. Preserve the task and confirmed scope. Retire late partials, tool messages and frame revisions. A provider's guide object never acquires a permit. |
| [Planner](../apps/desktop/src-tauri/src/agent.rs) and [controller](../crates/controller/src/lib.rs) | Today a guide can lead to an explicit, identity-bound review in a paired sample. | Route an authorized final goal to a bounded proposed step. The host independently resolves, classifies, checks, previews, authorizes and verifies it. Use the existing one-shot review for model-suggested handoffs. A direct, stable local instruction may suffice for a qualified low-risk change. A new question, partial utterance or stale review cannot do so. |
| [Desktop driver](../crates/computer-use/src/driver.rs) and [actions](../crates/computer-use/src/semantic.rs) | Launch establishes app visibility; [editor](../crates/computer-use/src/editor.rs), [blank](../crates/computer-use/src/blank.rs) and [buffer](../crates/computer-use/src/buffer.rs) drivers consume separate permits for new drafts and range-checked text edits. | Observe before and after every supported action. Keep app-specific identity rules optional inside platform adapters while general AX/UIA primitives serve ordinary apps. Return structured evidence for the original operation, including any independently identified new surface. Only after settlement may the session bind the next permitted target. Keep the controller's same-source receipt rule. |
| [Visual guidance](../apps/desktop/src-tauri/src/overlay.rs) and [media timeline](../crates/realtime-session/src/lib.rs) | Ink is read-only. The current application controls the active input and sharing path. | Separate persistent local Stop and transient focusable reviews from click-through ink. Bind each mark to a scope and generation. Remove stale marks before replanning. Keep local tracking and upload budgets independent. |

**Route by capability.** Start with verified local operations. Where language understanding is needed, ask a configured model only for structured intent or the next step with the smallest approved context. Share the same validation and execution path with speech. Never degrade an unavailable local route to paid or remote processing on its own. Select providers using the [matched trial protocol](model-selection.md). Keep credentials and base URLs in native configuration.

**Focus is part of correctness.** Capture the named app or previous foreground identity once the user invokes the assistant. Inspect only after an appropriate grant. If the composer alone took focus, dismiss it and recheck the original surface. Restore focus only for the requested app when the platform permits and the user has not taken over. If another app became active, pause and ask. Never use focus recovery to counter user input. When a system prompt returns, verify the entire scope again.

**Test the migration incrementally.** Keep the old entry points behind a development switch until the new surface passes equivalent launch, guide, Stop, unknown-result, isolation and Undo checks. The normal build should expose one entry. Preserve old tests for worker behavior and add a separate first-run test for the new surface. An invisible WebView still occupying the old panel's area fails. Remove the old UI when feature coverage is verified. Do not delete controller guards to simplify presentation.

## Native adapters roadmap (M1–M3)

| Contract | macOS | Windows |
|---|---|---|
| Window listing & capture | `CoreGraphics` + bounded ScreenCaptureKit snapshots and opt-in `SCStream` change notifications | `User32` `EnumWindows`, experimental `PrintWindow` snapshots and opt-in Windows Graphics Capture change notifications (pending device qualification) |
| Semantic target | `AXUIElement` tree walk, role-based expansion, row/tab/scroll and focused field edits (next: `AXObserver` push events) | UI Automation worker plus `SelectionItem`, `RangeValue`, `TextPattern`/`ValuePattern` field edits and Shell-verified Explorer selection (pending device qualification) |
| Drawing | Nonactivating click-through capture-excluded Tauri overlay | Same cross-platform Tauri overlay with per-monitor DPI validation |
| User priority | Global `Esc×2` state polling (next: `CGEventTap` + mouse takeover) | Global `VK_ESCAPE` polling (next: low-level hooks + focus/session events) |
| Release | Signed and notarized app with privacy plist descriptions | Signed installer and WebView2 prerequisite check |

## Event and failure protocol

~~~text
Observation   window, revision, local timestamp, cursor, semantic elements
Intent        instruction, mode, allowed scope, abort handle
Mark          window, optional element_id, revision, label, bounds, badge
Proposal      instruction, view, target, typed plan
Receipt       instruction, action, Decision (Verified / Mismatch / Unknown / Refresh / Cancelled)
~~~

| Failure | Host response |
|---|---|
| Stop or global `Esc×2` while planner runs | Abort Tokio task immediately, cancel unissued proposal, clear live overlay |
| Target window closes or element disappears | Tracker invalidates stale semantic marks on the next successful check |
| Async IPC future dropped during `apply_proposal` | RAII `IssuingGuard` clears `issuing` lock; `Controller` preserves state |
| Unknown mutation outcome | Lock `Controller` in `PendingReconciliation` until human explicitly reconciles |
| API host origin changes in Settings | Never carry stored API key across a different host origin |
| Image attached to request | Forbid `OpenApp` (and any future write proposal) to block visual prompt injection |

### Continuous composition trial

The [acceptance matrix](continuous-work.md) exercises a bounded, interruptible task without adding a desktop plan variant. The normal desktop launcher has no route to these test tools. The [interactive panel](../benchmarks/presentation/interactive/index.mjs) can send an instruction, stop, request an export of the current revision or close. Its renderer cannot supply slide contents, tool arguments, filenames or operating system handles for an effect.

The test worker offers [typed composition functions](../apps/desktop/src-tauri/src/agent/composition.rs) through the existing model transport. Pi holds an opaque ticket. The [composition engine](../apps/desktop/src-tauri/src/session/composition/mod.rs) alone assigns IDs, computes the candidate draft, checks geometry and issues operations. Each appended page consumes one permit and produces a new revision. Readback compares the serialized result, including the unpublished queue and bystanders. Undo verifies the inverse against the current snapshot. The worker invalidates stopped turns while an inference is still pending. The current goal, published pages, pending count, palette, selected page and up to eight recent verified edits provide context. Large drafts retain full detail on the selected page, shorten other pages to headings and drop older history as necessary. The model does not receive unpublished page details or application observations.

The [publication path](../apps/desktop/src-tauri/src/session/studio/publish.rs) writes only a completed revision to a new local folder. It rereads the bytes. The benchmark separately parses the package and compares chart caches with their worksheets. The Mac-only adapter receives only a generated test source, approved point changes and host-bound identity. It cannot reopen user presentations. A one-time local save must precede editing. The readback checks the selected slide and title placeholder, not just matching words. The isolated test process retains neither a durable project log nor the authority to resume a session after restart.

# Desktop architecture and decision record

## Implemented boundary

The Rust workspace contains one dependency-free controller. The Tauri 2 desktop host consumes it via a path dependency. The main WebView hosts a compact typed launcher. A second WebView hosts the optional sample editor. The local grammar recognizes format changes, explanation, ink selection, undo and stop. No remote assets, model process or Node runtime are needed for local launches and practice. The [0.2.1 planner](agent-preview.md) uses a separately configured API for proposed actions and static visual guidance. The optional Notion integration has a separate credential and a fixed destination.

### Launcher

[launcher.js](../apps/desktop/ui/launcher.js) submits one explicit name lookup through the main window. [launcher.rs](../apps/desktop/src-tauri/src/launcher.rs) checks the verb and name grammar, looks for a unique installed app and requests activation. It has no planner or agent tool binding. The OS owns focus and may refuse activation. The only success claim is that the request was issued. The practice window has no launch authority. Smoke mode parses and simulates launch requests without opening any external application.

### Connected tasks

The connected path stores a typed proposal in Rust. Editing the instruction, disconnecting, stopping or requesting a new plan retires the old proposal. A consumable action is bound to the proposal ID and kind. The host obtains the payload from its own pending proposal. It never accepts a model-provided command line, destination URL or pre-approved write. A confirmed file save or private page creation finishes with independent readback. The IPC boundary assumes the integrity of the bundled launcher. This is distinct from the practice controller and does not yet provide crash-safe reconciliation.

### Practice editor

~~~text
User gesture or typed phrase
  → practice.js changes the current instruction
  → guide marks local DOM elements or schedules an edit
  → Tauri IPC requests a single-use ID and arms the current view
  → dispatch checks the view again
  → the sample editor performs one change
  → UI reads the rendered menu or ratio
  → Rust matches the receipt with the pending action
~~~

Open [the controller](../crates/controller/src/lib.rs), [the native commands](../apps/desktop/src-tauri/src/main.rs) and [the editor](../apps/desktop/ui/practice.js) together. The example illustrates a protocol. The WebView currently supplies its own view IDs and evidence. This makes the editor suitable for practice only. Real computer control must derive identity and evidence from a trusted native adapter.

### Invariants in the current crate

| Operation | Precondition | Outcome |
|---|---|---|
| arm | New increasing ID and no unresolved proposal | Capture view, requested mode and expected result |
| cancel_through | Any local ID | Raise watermark, retire unissued proposals through that ID |
| dispatch | Active ID, Act mode, identical view, no issued effect | Permit exactly one mutation |
| observe | Issued ID, same window and target, newer revision, concrete value | Match or mismatch consumes the proposal |
| observe without proof | Missing, wrong or old observation | Hold for reconciliation, no duplicate dispatch |

Guide has no write permit. A late cancel from an older instruction cannot cancel a newer one. Interrupting after dispatch does not assert that the effect was rolled back. A host must still reconcile it. The current API uses numeric IDs and opaque values. Preserve the ordering guarantee when replacing these with richer types.

## Target process model

~~~mermaid
flowchart LR
    UI[Local shell] --> C[Native session controller]
    V[Speech onset and physical input] --> C
    A[Window adapter] --> O[Scoped observations]
    O --> C
    C --> R[Filtered context]
    R --> P[Planner worker]
    P -->|Typed proposal| C
    C -->|Approved step| A
    C --> I[Ink renderer]
    C --> M[Local memory]
    A -->|Independent result| C
~~~

**Trusted host.** Own device grants, native observations, hotkeys, microphone lifecycle, physical input priority, pending commitments and final dispatch. A single serialized state owner per session orders effects. Slow inference, OCR, requests and disk I/O run elsewhere. Only one controller may post to a given device at once.

**Shell.** Keep the practice UI dependency-light. Move to TypeScript and component-based settings when the main experience needs a model manager, preferences or memory inspection. Tauri uses different system webviews across platforms. Test both [WKWebView and WebView2](https://v2.tauri.app/concept/process-model/). Never put provider credentials in JavaScript. Restrict [Tauri permissions](https://v2.tauri.app/security/capabilities/) and web origins per window. Approval controls belong to the host.

**Planner.** Place the planner behind a small asynchronous interface. Its inputs are scoped observations, a user goal, granted tool descriptions, verified progress and context the user permits. Outputs include text, mark proposals, action proposals, questions and completion claims. Every event carries the originating instruction ID. A worker result cannot reauthorize a revoked step.

**Model worker.** A local model worker should be independently restartable. Use bounded queues, per-task budgets, health reporting, cancellation and capability negotiation. A failed local load must not automatically switch to a cloud service. Do not open a network listener to support an in-process client. A named pipe or stdio transport is sufficient for a packaged worker.

## Decisions

### ADR 01 · Own the controller, reuse agent loops

Use [Pi Agent Core](https://github.com/earendil-works/pi/tree/main/packages/agent) as the first reasoning integration candidate. Its MIT-licensed general loop can stream events, handle tool results and support custom providers. The repository pins it in the **benchmark only**. Its default parallel scheduling is inappropriate for dependent UI effects. Keep reads parallel only when their scope and lifetime match. Serialize mutations at the native boundary.

The scripted benchmark demonstrates that steering alone arrives too late to stop an already scheduled batch. On new speech the host revokes outstanding authority synchronously, requests planner cancellation, and waits for clarification. On a new intent use a fresh version. Keep model planning and user authorization separate even with a single provider.

Evaluate Pi in a bundled first-party web worker with a narrow host messaging API and no secrets. Differentiate browser-bundle compatibility from real provider compatibility. Compare against a minimal Rust-only planner on cold start, binary size, provider coverage, tool correctness, interruption and peak memory. Keep Pi if it wins on integration value without compromising latency or platform coverage.

### ADR 02 · Codex is optional

Use [Codex App Server](https://learn.chatgpt.com/docs/app-server) over stdio as a possible specialist for project-scoped programming tasks. Pin the protocol version, declare the client, negotiate capabilities, surface approvals and propagate both steer and interrupt. Treat experimental tool APIs as optional. Users explicitly connect their own installation and authentication. No borrowed sessions, implicit account discovery or assumed subscription access.

Specialist tasks receive a bounded request, explicit files and a deadline. Convert progress into the same event stream. An external agent cannot approve or post desktop events. Closing the specialist does not erase the host's record of outstanding effects. The desktop app must start without Codex.

### ADR 03 · Resolve a control before using pixels

1. Prefer a trusted app command with a stable object ID and a readback operation.
2. Use an explicitly invoked browser integration for semantic document elements.
3. Use OS accessibility elements and supported actions where available.
4. Locate missing elements with OCR or a visual model on a filtered crop.
5. If confidence, identity or freshness is insufficient, switch to a numbered question or preview.

Use pointer history at speech time to interpret “this” and “that.” Re-resolve before posting. A screen coordinate is valid only for the corresponding scope, display transform, revision and short freshness budget. A moved button must be located again. A different object appearing at the same coordinates is a different target.

## Native adapters planned for the first release

| Contract | macOS | Windows |
|---|---|---|
| Window capture | [ScreenCaptureKit](https://developer.apple.com/documentation/screencapturekit/) with scoped filters | [Windows Graphics Capture](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture) with window picker |
| Semantic target | [AXUIElement](https://developer.apple.com/documentation/applicationservices/axuielement) and notifications | [UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/entry-uiauto-win32) element patterns and events |
| Drawing | Swift bridge to nonactivating AppKit panels | Nonactivating transparent Win32 surface with per-monitor DPI handling |
| User priority | Global stop, input and capture revocation notifications | Registered stop shortcut, focus and session changes, integrity boundaries |
| Release | Signed and notarized app | Signed installer and WebView2 prerequisite check |

Use a capability report per surface. A missing readback makes verified execution unavailable. A protected surface must produce an explicit unavailable state. Never request elevation merely to continue automation. Run fixture tests with scaling, secondary monitors, moved windows, transient menus, focus changes, minimized windows and sleep/resume before enabling real inputs.

## Proposed event and failure protocol

~~~text
Observation   session, surface, revision, local timestamp, transform, selection, elements
Intent        instruction, requested outcome, mode, allowed scope, deadline
Mark          object, revision, primitive, wording, style, expiry condition
Proposal      instruction, view, object, operation, effect class, expected state
Approval      proposal digest, scope, payload digest, expiry, one-use nonce
Receipt       instruction, action, status, evidence revision, before and after, inverse
~~~

Transport sequence numbers must be distinct from wall-clock time. Deduplicate action IDs. Reject stale observations before queueing. Drop superseded video frames before spending inference time. A dedicated cancellation path takes precedence over accumulated frame and model messages.

| Failure | Host response |
|---|---|
| Speech while a model call streams | Pause dispatch, mute output, invalidate old proposals, cancel inference where possible |
| Physical takeover during a drag | Release only synthetic held input, stop posting and ask before continuing |
| Worker crash or network timeout | Keep Stop alive, reconcile pending action, reconnect without retrying it |
| Unknown result | Reobserve or ask. Never infer failure from missing evidence. |
| Changed destination during confirmation | Cancel approval and show the revised operation |
| Capture permission withdrawn | End capture and discard queued frames, pending marks and affected actions |
| Crash after issuing a mutation | Reconcile from the current state before offering resume or undo |

A real adapter will need a durable, minimal action journal for recoverable operations. The demo keeps state in memory and cannot guarantee crash recovery. See [memory rules](memory-and-trust.md).

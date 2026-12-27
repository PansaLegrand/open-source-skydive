# How the desktop agent works

**The user gives Skydive a goal. Pi keeps that goal alive while the model decides what to do with each result.** The native host owns each permission, observes the device and determines whether the requested change happened. A progress description is an intention. A successful device check is evidence.

## What the audit found

| Decision | Former behavior | Current owner |
|---|---|---|
| Interpreting a request | The desktop planner could answer, but the voice renderer also accepted obsolete launch, file and permission routes. | [Voice intake](../apps/desktop/ui/voice-ui.js) submits a current final through the same proposal entry as typing. Local Stop and invalid input remain local. |
| Incomplete proposals | A second planner request specifically favored a public search after a partial handoff. Two branches composed replacement answers in the native router. | [Native feedback](../apps/desktop/src-tauri/src/agent/feedback.rs) describes what was unavailable. [Pi](../apps/desktop/pi/loop.mjs) can ask once for a revised proposal. Only the unchanged eligible proposal or an in-scope read-only alternative can survive. |
| Acting in a window | The planner had to predict the final step before seeing its result. | An eligible window change yields a receipt and a fresh observation. The model decides whether more work is necessary. Undo, changes of target and the action limit have independent guards. |
| Browser and editor work | Browser operation scheduling had a separate worker. The editor host chose the next operation in code. | A [shared catalog](../apps/desktop/pi/tools.json), [typed bindings](../apps/desktop/src-tauri/src/agent/toolbox.rs) and [one tool loop](../apps/desktop/src-tauri/src/session/pi/tools.rs) serve scoped resources. The available operations depend on fresh device evidence. |
| Resuming after a result | Returning one success string ended the request. | [Goal resumption](../apps/desktop/src-tauri/src/session/pi/goal.rs) returns verified launch, editor and public search receipts to the same Pi worker. The model sees the outstanding request and the eligible desktop tools together. |
| Communicating with the user | Some failures were phrased as if an assistant had decided to decline. | The model writes the answer and scoped activity labels. Trusted local controls display permission scope, errors and verification status separately. Activity labels never authorize actions. |

## What crosses a boundary

~~~mermaid
sequenceDiagram
  participant U as User
  participant P as Pi Agent Core
  participant H as Native host
  participant M as Model
  participant D as Device
  U->>P: Request or approved final speech
  loop While work remains and the grant is current
    P->>H: Request a decision with receipt IDs
    H->>M: Goal, permitted observations, available tools
    M-->>H: One structured proposal
    H-->>P: Validated call or feedback
    opt New scope needed
      H->>U: Review specific target and disclosure
      U-->>H: Accept or cancel
    end
    opt Authorized device change
      P->>H: Invoke the held proposal
      H->>D: Check target, consume one permit
      D-->>H: Independent readback
      H-->>P: Verified receipt or stop
    end
  end
  P-->>U: Answer or next decision
~~~

An initial request to create an unsaved document carries the approved editor and optional requested or drafted non-sensitive text. Activation can reveal a startup panel, an already-created blank, an editor ready for New or a missing grant. The [adapter](../apps/desktop/src-tauri/src/session/document/device.rs) currently exposes state-dependent operations for four registered editors; the active architectural migration replaces these 1-option resource state machines with general OS focus, shortcut/button press, and buffer primitives inside one unified ReAct loop.

The [browser adapter](../apps/desktop/src-tauri/src/session/search/conversation.rs) currently drives one signed-out search session on any valid public domain without verbatim prompt-substring checks. Only the approved query and a matching search form can be submitted in that scoped path. General browser and application interaction will converge onto unified AX + visual-grounding primitives rather than site- or browser-specific tables.

The [worker bridge](../apps/desktop/src-tauri/src/session/pi.rs) binds an outstanding call to a native turn, ticket and sequence number. Each completion has to echo the right invocation and ordered receipts. On return to the desktop, the host binds the exact original words, connection, deadline and completed scopes. The next decision can answer, draft or propose another reviewed capability. It cannot inherit a new window, image, direct launch or duplicate the same completed resource. A changed request replaces the pending task. Stop is immediate and an unknown outcome stays locked.

## What still needs de-siloing for coding-agent generalization

The safety kernel, single-use permits, and physical takeover guards are in place, while the following legacy silos are slated for unification into one self-correcting ReAct loop ([roadmap](../ROADMAP.md#next-commits-in-order)):

- **Recoverable tool feedback, `StreamGuard`, offline observation decider, 3-strike circuit breaker & mid-inference `replan_watch`.** `agent/stream_guard.rs` deduplicates replayed SSE sequence frames and reconnect offsets while rejecting divergent retries and validating `batch` sub-steps mid-stream; `session/decide.rs` flags unchanged post-action UI digests and newly opened transient layers (`dialog`/`sheet`/`popover`/`menu`), while `session/assist.rs` pauses remaining `batch` steps whenever an unexpected modal dialog appears mid-batch; Pi tool results carry verified recoverable native diagnostics (`failed: true`, resetting on verified progress and halting via a 3-strike consecutive failure circuit breaker across `functions.mjs`, `loop.mjs`, `pi/tools.rs`, and `window_task.rs`); `window_task` tracks navigation and same-PID spawned document window continuity plus distinct-tool pre-dispatch recovery (`advance_recoverable`); `proposal/infer.rs` watches for mid-inference top-layer modal/sheet/popover emergence (`replan_watch`) so stale pre-modal LLM streams abort early and replan once on the updated window; `agent.rs` retries transient malformed provider tool JSON once before any side effect runs; `session/app_notes.rs` injects owner-only secret-filtered per-app style preferences strictly when that exact app is in scope without touching controller or safety gates; `resume_goal` preserves active resource windows so one `runDesktopTurn` worker spans local workspace tools (`read_folder`, `export_excel`) and subsequent in-window primitives without restarting; and deterministic single-option `Editor`/`Search` sub-handshakes execute natively under separate single-use permits ([unified worker qualification](benchmarks.md#developer-preview-073-dev14)).
- **Tier-0 observation & active Retina `zoom_region` inside the action loop.** `Profile::VisualTask` unifies approved live window screenshots with permit-checked in-window actions and offers up to two active `zoom_region` calls (`<= 640 px`, up to `4×` bilinear Retina crop of the unmarked window JPEG paired with a 3-level live `AXUIElementCopyElementAtPosition` point-AX chain in full-window `0..1000` coordinates), while uploaded images and voice-only `Profile::Vision` / `Profile::Source` turns remain strictly read-only.
- **Orthogonal OS actuators.** Binary controls (checkboxes, radio buttons, tabs, disclosure triangles), deep web/app AX discovery (`AXEnhancedUserInterface` + `AXWebArea` + privacy-filtered non-secret `AXValue` readback) and Windows web/omnibox UIA `Edit`/`ComboBox` discovery, general `AXLink`/`AXButton`/`AXToolbarButton`/`AXMenuItem` activation, permit-checked keyboard chords (`PressKey`), Unicode `TypeText`, normalized `ClickPoint`/`RightClickPoint`/`DragPoint`, arbitrary-app document/note creation (`open_app` → `press` / `cmd+n`/`ctrl+n` → `focus_field` → `type_text`), rich-web non-trapping `local_offer`, persistent post-search/post-launch active-window context, and iterative same-window steps now work across general applications without fixture allowlists or single-touch element bans. Physical macOS and Windows device qualification remains open.
- **Chaining file and draft utilities.** Turn-bound `read_folder` and `export_excel` compose directly with attached-window actions via `resume_goal`; legacy interactive file-picker utilities still terminate in local review cards.
- **Rolling history compression & single-use permit budgets.** Artificial hard step caps have been replaced with structured 20-entry rolling history compression (`Session::history`, `window_task::Task`, and `pi::tools::drive`, up to 12 chained resource scopes per turn), keeping every mutation gated by a single-use `Controller` permit, immediate Stop, and physical takeover preemption.

## Extending the agent

Register a small operation with clear inputs and a risk classification. Implement its native observation, identity check, one-use permit and independent readback. Expose the operation only in states that support it. Describe the capability and its limitations in the tool schema. Keep any sample utterance, site, sequence or expected output in tests. Demonstrate at least two different choices for the same user goal as the observations change. Test a substituted target, a late Stop, missing evidence and a revised request. See [the evaluation record](benchmarks.md#developer-preview-073-dev10).

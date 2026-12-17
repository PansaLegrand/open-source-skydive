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

An initial request to create an unsaved document carries the approved editor and optional text. Activation can reveal a startup panel, an already-created blank, an editor ready for New or a missing grant. The [adapter](../apps/desktop/src-tauri/src/session/document/device.rs) exposes only the operations those observations support. For an already verified blank, New is unavailable. A text operation requires an approved body and the same verified blank. The typed content remains bound in Rust. A model cannot replace the payload through a tool argument.

The [browser adapter](../apps/desktop/src-tauri/src/session/search/conversation.rs) exposes the controls of one signed-out search session. The shared agent can request another observation, focus a field, fill it directly or stop. Only the approved query and a matching search form can be submitted. A verified search establishes that a result page appeared. It conveys no knowledge of the contents or quality of those results.

The [worker bridge](../apps/desktop/src-tauri/src/session/pi.rs) binds an outstanding call to a native turn, ticket and sequence number. Each completion has to echo the right invocation and ordered receipts. On return to the desktop, the host binds the exact original words, connection, deadline and completed scopes. The next decision can answer, draft or propose another reviewed capability. It cannot inherit a new window, image, direct launch or duplicate the same completed resource. A changed request replaces the pending task. Stop is immediate and an unknown outcome stays locked.

## What still has a specialized contract

The same agent can choose among a finite set of tools. The following boundaries are deliberate and visible.

- Native AX, UIA, editor and browser adapters determine eligibility and verify their own effects. They cannot invent a task or assistant answer.
- One-shot image and excerpt grants remain read-only. The source reader validates quotations and arithmetic against the reviewed excerpt.
- Local pickers and explicit destination buttons own file and folder selection. File moves, saved Office copies and unsent mail drafts still end with local receipts. The agent cannot yet freely chain those utilities into arbitrary further changes.
- Practice, isolated report demos and simulated document transitions are test surfaces. They provide no fallback behavior for ordinary user requests.
- Requests remain bounded to ten operations in an approved window and eight calls to device tools per reviewed resource, with up to four resource scopes. These limits prevent runaway effects. They do not guarantee that every combination is supported.

## Extending the agent

Register a small operation with clear inputs and a risk classification. Implement its native observation, identity check, one-use permit and independent readback. Expose the operation only in states that support it. Describe the capability and its limitations in the tool schema. Keep any sample utterance, site, sequence or expected output in tests. Demonstrate at least two different choices for the same user goal as the observations change. Test a substituted target, a late Stop, missing evidence and a revised request. See [the evaluation record](benchmarks.md#developer-preview-073-dev10).

# Open Source Skydive · One place to ask

**Product decision · 16 December 2026 · proposed for the next builds.** The [preview user guide](local-assist.md) describes the app people can run today. This document defines the experience to build. The [roadmap](../ROADMAP.md) sets its delivery order and the [first task](first-task.md) defines proof.

![Compact interaction at the top of the desktop](assets/compact-session.svg)

## The promise

You keep working in your app. A small symbol at the top of the screen gives you one place to ask for help. Speak or type. Skydive points at the relevant control, explains a choice or performs a supported step. You can interrupt in the middle of a sentence. When an action finishes, you can see what changed in your own app.

**Design for the request “open a new doc in pages”.** The 0.6 panel asks someone to understand application launching, a window picker, several ways to interact, permissions and provider configuration before they know what will happen. In the target experience, the only thing they need to supply is the goal.

**Direct searches.** “Search sport on YouTube” starts one signed-out search for those words. “How do I search on YouTube?” asks for guidance. Make the destination visible, let the user interrupt and ask only for missing information or sensitive access.

**One voice request.** With a configured planner, starting the mic is the submit gesture for the next complete utterance. Show what the planner receives before speaking. “How do I open the browser?” gets an answer. “Open the browser.” requests one verified launch. Keep speech review available in Settings for narrower disclosure or a particular window. Never submit a hidden or restored transcript.

## Scope of the current preview

Live assistance is the primary path. Offer local hints as speech develops. Only a stable final command can request a permit. A read-only model guide can use approved labels from one selected window. Saved document copies are a separate opt-in utility. A successful copy never substitutes for an unsaved edit in the working app. The [screen and voice benchmark](benchmarks.md#voice-and-screen-review) records which parts remain simulated.

## The first minute

1. **Open the app.** One original Skydive symbol appears near the top center of the active display. It does not take focus. On first use only, a dismissible hint says “Click to type · Tap the mic to talk”. Idle means no microphone, capture, provider connection for the task, continuous window inspection or global key sampling by the assistant. An explicitly registered shortcut may wake it.
2. **Ask.** A click or keyboard shortcut opens one text field with a microphone and a small menu. A single microphone click or shortcut starts a hands-free session. First use requests audio access only after that gesture. Hold-to-talk may be an optional preference.
3. **See what Skydive understood.** “Opening Pages” appears only when a launch is authorized and actually in progress. The working app stays visible. The user never has to pick an execution mode. A short question appears only if the next choice changes the outcome, target, cost or permission.
4. **Correct or stop.** “Wait” freezes pending work. “Actually, show me how” continues in guidance. Stop ends the task and sharing. A control that has already been pressed may still take effect. Skydive checks the result before it offers another operation.
5. **Return to work.** Once the new document is verified, show “Your blank document is ready.” Leave the insertion point in Pages. End task media, briefly show the result and return to the symbol. The last result can be reopened locally without restarting capture.

The mouse-free path must work from the first invocation. The fully typed path must work without a microphone, API key or a lesson about AI models. The first release can support a bounded set of verified tasks. Describe unsupported work honestly in the same field.

## The desktop surface

These dimensions are starting points to test in logical points on Mac and device-independent pixels on Windows. The drawing shows enlarged crops of the desktop.

| State | Visible surface | Behavior |
|---|---|---|
| Ready | One 36–40 unit symbol in a 44 unit hit area. A tray or menu-bar command can restore it. | The hit region matches the small visible control. Everything around it stays clickable. Keep the original app focused. |
| Typing | A single line up to 420 units wide, microphone and overflow menu. | Enter submits. Escape closes an unsent draft. Typing during an active task pauses pending changes. Keep the draft when a permission or provider fails. |
| Starting voice | “Starting microphone” and Stop. | Do not show “Listening” until actual capture begins. Denial returns to typing. |
| Listening | Symbol, “Listening”, live local or remote indicator, microphone mute and Stop. | A single tap starts the bounded session. Keep the actual microphone state visible throughout, including between utterances. |
| Working | One short verb, the target app and Stop. Show any active audio, screen sharing and remote destination. | Update from host events. No countdown to approval. Allow an additional line for safety information instead of clipping it. |
| Guiding | One anchored stroke and a concise label over the work. Stop remains interactive outside the drawing. | Re-resolve the control as it moves. Clear marks on scope loss or stale evidence. Use numbered choices for ambiguity. |
| Needs a decision | One question and the affected app, with concrete choices. | Pause dispatch. Offer safe cancellation. Use a larger trusted review only for a payload that needs reading. |
| Checking or uncertain | “Checking Pages” or “I can’t tell whether a document opened.” | Inspect with read-only operations. Hold dependent changes until reconciled. Never silently repeat the creation. |
| Finished or stopped | A short outcome and Undo only for a verified safe inverse. | No automatic document closing. Return to idle only when actual teardown finishes. Keep unresolved work available without resuming it. |

**While active, Stop wins.** A single click on Stop or the supported global double Escape retires authority locally. Make the Stop target keyboard reachable and screen-reader named. Mute ends microphone capture. Collapse hides the composer while active indicators and Stop stay visible. Neither operation alone ends the task. Quit explicitly stops and tears down the session. Never reopen a previous recording or resume a pending write at startup.

**Replace a pending plan by voice.** During text or speech planning the microphone stops the old request before starting a fresh utterance. A missing Stop response, an unresolved action, typing or Escape during the handoff prevents startup. Keep the composer open for the new transcript and apply the same sharing settings. If access is denied, leave the old text editable. An attached image or an action already being issued is outside this shortcut.

### Placement and accessibility

- Use the safe area below the menu bar and camera cutout. A person can move the symbol to a top corner or hide it while idle. Preserve a discoverable keyboard and tray fallback. Avoid covering the target, other system controls and full-screen work.
- Record the foreground app before a focusable text field opens. Prefer a nonactivating voice surface. Treat the assistant's own windows and OS permission sheets as ineligible targets. Never switch to a bystander app because it gained focus during planning.
- Keep ink click-through. Draw one high-contrast pencil circle, underline or arrow. Put the instruction beside the target. Clear it when the user completes the step. An ungrounded screenshot can be annotated in a private preview only.
- Support keyboard-only use, VoiceOver, Narrator, large text, high contrast and reduced motion. Do not encode microphone state, errors or approval solely with color. Speak short answers only when requested or enabled. Barge-in stops playback and freezes new dispatch.
- Provide a compact status alternative in the menu bar or tray if an overlay cannot be presented safely. If the user cannot see or reach Stop, pause automation and end sharing before hiding the surface.

## Where the current controls go

| Current control | Proposed behavior |
|---|---|
| Local launcher, Run, Assist and Live | One request field and a voice gesture. Pi asks the configured model to choose from supported capabilities. Native checks constrain each operation. A microphone gesture never implicitly selects a cloud service. |
| Target window and refresh | Use an explicitly named app or the previously active surface as a candidate. Show the target when acting or sharing. Ask only when unclear. Keep “Change target” available on demand. |
| Try sample and Practice | Optional **Help → Try a task** and **Help → Practice**. Label the external sample and internal simulation distinctly. Neither is required on first launch. |
| Controls, Capture and Esc×2 badges | Move capability checks into Settings → Diagnostics. Show a short actionable message at the point of failure. Keep an accessible Stop control while active. |
| Capture window and Static image | A request-specific attachment or sharing action with preview, scope and destination. Clear it on scope change. |
| Color swatches | A visual preference or “Use pink ink”. Do not make color a prerequisite for guidance. |
| Provider, key, model, endpoint, logs | Settings → Advanced. Keep the open-source, user-configurable provider contract. Native secrets stay outside the composer and task history. |
| Review in Assist, Run once, separate Undo buttons | Explicit routine task requests proceed automatically with a visible preview and Stop. Converting a read-only guide into an action requires separate user intent. Reserve final confirmation for consequential commitments. |

## Permissions in context

Ship a usable local default independent of any ChatGPT installation. Ask at the first operation that genuinely needs access. Keep the user's request available during setup. Returning from a prompt never dispatches a stale action. Recheck state and offer **Continue** if an effect is pending.

| When | Ask for | If declined or unavailable |
|---|---|---|
| Type or open a known installed app | No microphone, screen capture or model setup. | Explain missing or ambiguous apps. Keep the original task. |
| First speech request | Microphone and recognition permission only where the active local engine needs it. Check model availability first. | Offer typing immediately. Offer a verified local language pack when supported. |
| First task that inspects or controls another app | Explain Accessibility for that task. Recheck event-listening capability after the grant and on relaunch. | Keep typed, read-only help available. Ask separately for Input Monitoring only if the actual listening check still fails and takeover requires it. Never bypass the stop gate. |
| Pixels are genuinely needed | Explain screen capture and identify the single surface. | Continue semantically if possible, or offer a user-supplied preview. |
| First remote use or any change of recipient or data class | Name the service, cost implications and the particular audio, text, control labels or images to be sent. | Stay local or stop that part. No background upload, paid fallback or automatic account use. |

Apple's [developer guidance on event access](https://developer.apple.com/forums/thread/828052?page=1) explains why a separate permission entry may be unnecessary. Check actual availability on each supported OS and signing configuration. The 0.7 sample checks Accessibility first and rechecks event access before presenting another permission request.

## Three conversations to qualify

**Teach.** “Where do I change the format?” Mark the real control. When the person opens the menu, move the mark to the relevant item. The question authorizes guidance only.

**Delegate.** “Can you do it?” Resolve the previously guided object and the intended change again. Ask for the exact choice when multiple effects are plausible. Use the existing native review for supported changes. Keep unqualified controls read-only. A successful click alone proves nothing about the resulting state.

**Correct.** “Find the second report.” After a reorder, “Wait, the blue one.” Retire the earlier target, identify the new row and clarify a collision. Only “Select it” grants selection. Continue by voice or text without resetting the conversation. If the original effect may have completed, inspect it before accepting a conflicting edit.

## Scope and evidence

The [Pages trial](first-task.md) and the [spoken correction trial](../ROADMAP.md) test different capabilities. The first external pilot records whether a first-time user can invoke Skydive, describe what is shared, find Stop and verify a change without a walkthrough. Record misinterpretations and unsuccessful attempts alongside successes.

Use the compact placement and interruptibility described in [OpenAI's Mac guide](https://help.openai.com/en/articles/20001745-using-skydive-on-your-mac) as design references. The symbol and interaction design here are independent. Do not assume access to another product's models, permissions or accounts. Compare other implementations on matched tasks, hardware and setup.

The first release excludes unattended purchases, background sharing without a request, broad always-on recording, arbitrary shell execution, agent-controlled permission changes and physical robotics. Long-running supervised work remains a [future acceptance case](company-billing.md).

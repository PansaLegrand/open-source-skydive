# Launcher interaction tests

Run `npm run test:interaction` from the checkout after installing npm dependencies and Chrome. Release checks include these cases with `npm run bench:release -- --browser`.

Register each test in [cases.mjs](cases.mjs) and use its name in [launcher.test.mjs](launcher.test.mjs). Release scoring requires exactly one receipt per registered case. The offline release tests check for missing, extra or duplicate names.

Playwright loads the production launcher HTML, CSS and JavaScript in a fresh Chrome context per case. It types, presses Enter and Escape, clicks and double-clicks actual controls and waits for observable UI or IPC events. Tests delay model replies and inject completion, permission and speech events at specific points. No real microphone, external site, provider, OS prompt or desktop mutation is used. An IPC log counts requests and action starts independently from displayed status. Any unexpected command fails the case.

| User behavior | What must hold |
|---|---|
| Ask about the selected page and share the excerpt once | Show supporting quotes as plain text in a keyboard-accessible disclosure. Keep page instructions and markup inert. A separate destination choice sends only the turn and destination to native review. |
| Ask for information absent from the excerpt | Leave the request editable and withhold all draft options. A new request requires a fresh review. |
| Edit a request or press Stop during a second read | Clear all source text. Neither detached destination controls nor late answers can restore it or create a draft. |
| Preview a window, paired tab or local resource | Disclose the excerpt, request and local task date before sharing and during planning. Display local calculations separately from quotes. Keep markup inert, reject malformed calculation details and retire them on Stop. |
| Hold Enter while a typed request is pending | One proposal. Keyboard Stop retires it. A late answer cannot reopen the review or steal focus from another control. |
| Press Enter again on an unchanged Pages request at review | Keep the existing choice. Cancel returns to the draft. Only a new explicit approval can continue an edited request. |
| Open Settings by keyboard without a microphone or model | Keep a visible focus ring in forced colors. Escape clears the key form. Connecting through simulated IPC returns to the unsent draft. |
| Read a long proposed edit in a 360 × 320 viewport | Tab to the text, scroll to the last line with End, inspect the named decision and cancel with Escape. Keep Stop visible above the payload. |
| Type `open a new doc in pages` against cold and warm simulated inventories | One review and one native creation request. A repeated click cannot create a second draft. Preserve both warm documents. |
| Find the second report and correct to Blue after the list reverses | Show Beige in row two and Blue in row four without selecting either. Stop the first selection preview. A late completion must leave the fresh preview intact. |
| Request a wider TextEdit window from Finder, then Undo | The host offers one local window change. Approve the named target without picking a window or supplying its ID. Preview the resize, then restore the original frame and preserve text. |
| Cancel or edit a window review, change the target process, or Stop during approval | No resize can start from a detached approval button, stale window or late reply. Reject automatic actions that still specify an unbound app. Test typing and simulated final speech. |
| Choose a window whose process changed, then lose a fresh scope during planning | Clear the old window. Ignore delayed actions and leave the request editable. |
| Return to a verified new draft | A typed or final speech request offers the reviewed editor and clears the completed request. Choosing it requires no extra model call. |
| Choose a numbered guide | Only the current turn and index return to the host. No second planner request or action. |
| Choose an expired or unbound option | Preserve the original request and withhold action. |
| Select and remove the previous window | Retain the draft with no planner call or dispatch. |
| Reuse a stale window hint | Reject the changed window without transferring the draft. |
| Request a window action without access | Explain the relevant grant and allow cancellation without a prompt. |
| Resume after opening a new app | Keep the original Pi worker and withhold the read-only model turn until a verified result and disclosure choice. |
| Let launch results reorder during the first model call | The real Pi worker discards the stale guide, requests a second read and publishes only the stable answer. |
| Resume a Pi conversation | The same worker ticket carries the verified receipt into a new native turn. |
| Retire a Pi worker during a control read | Ignore the old result. A new worker can finish a separate task. |
| Press Escape during planning | Keep the request editable. A delayed answer cannot open a review. |
| Decline Accessibility | Keep the draft. No planner or sample launch. |
| Decline a different fallback goal | No action or follow-up. |
| Ask for one action | One automatic start, no follow-up. |
| Ask for two changes | Automatic second start only after verified readback. |
| Double-click submit | No duplicate request and no action after Stop. |
| Ask to open an app | One launch and no confirmation dialog. |
| A question or compound task yields a proposed launch | Require the host’s review flag and a single **Open** choice bound to the unchanged request. Reject automatic, stale and repeated clicks. Sharing the opened window requires a separate decision. |
| Ask for guidance | No execution request. |
| Missing native dispatch eligibility | No action even with a valid-looking proposal. |
| Stop before the first action settles | A stale completion cannot continue. |
| Replace Blue with Green during replanning | Only the corrected request may dispatch even when Blue arrives last. |
| Revoke permission during preview | Retire the task and ignore late completion. |
| Receive an unknown result | Lock entry until explicit reconciliation. Never resubmit the effect. |
| Click the mic during typed planning | Retire the old proposal. Only the replacement can reach execution. |
| Interrupt a spoken plan | Review the new transcript locally. Cancel without another planner call. |
| Press Escape while waiting for Stop | Ignore a late response. No microphone start. |
| Edit while waiting for Stop | Preserve the new typed draft. No microphone start. |
| Lose the Stop response | No automatic retry or microphone request. |
| Deny microphone access | Keep the old draft editable and accept a typed correction. |
| Start the mic in the open composer | Stay open. Show readiness, sustained silence, low input, detected speech and local transcription. Submit the final transcript once. Activity events alone cannot send text. |
| Reopen a hidden transcript | Keep it local. A fresh visible final can still run. |
| Lose a failure notification while the composer is hidden | Restore the current terminal reason on reopening. A stale event cannot replace a fresh listener or draft, and the mic stays disabled during teardown. |
| Discover an unresolved result during the switch | Keep reconciliation visible. No microphone request. |
| Compare “Open the browser.” with “How do I open the browser?” | One launch or one displayed answer, no intermediate choice and no window attached. |
| Change connection, interrupt planning or hide the request | Suppress stale work and preserve the replacement request. |
| Plan in the previous app with optional speech review | Share the token only for the named choice. Dispatch the corrected row once. |
| Change or expire the suggested window | Preserve the transcript without sending the task. |
| Share only text or the app list | Exclude the previous window from the request. |
| Ask for two spoken guides, then type “Select it” | Preserve the second guide turn when editing. Only the third proposal can start a selection. |
| Choose Plan here until Stop | A later final utterance uses the approved window. Ending sharing prevents a late action. |
| Change the window, planner or grant | A new speech review appears before any further planner call. |
| Correct a spoken request before sharing | Only the corrected transcript crosses the text-only boundary. |
| Refuse transcript sharing and press Enter | Never silently send the transcript as a typed request. |
| Press Escape at the second preview | Preserve the first verified result and discard the second proposal. |
| Edit a message draft | Even command-like content stays in the editor. No second disclosure, launch or send. |
| Request an unsupported critical action | Show the limitation. No device action or permission request. |

Native Rust tests independently cover the real controller, including scope changes, missing receipts and Stop after dispatch. A separate opt-in Kie probe checks a resize, a changed row ID, and a correction from selection to guidance using synthetic controls.

## Manual hardware trial

Use disposable Reports data. Ask for a resize followed by selection. Verify the starting width and selected row independently. Repeat from a reset baseline for each interruption.

1. Deny access and check that the draft survives. Regrant access yourself only when ready.
2. Ask only for a resize and check width, unchanged selection and the absence of further planner calls.
3. Ask for both steps, then move the pointer during preview. Check the actual width and selection before continuing.
4. After a verified resize, interrupt the next preview. Check that width changed just once and selection stayed unchanged.
5. Repeat with a spoken correction and a different foreground window. Check the independent fixture log for stale actions and record the exact phase of each intervention.

With the composer open, interrupt a pending request using the microphone. Wait for Listening and ask for a different row by name. Repeat with access denied and by pressing Escape immediately after the mic click. Verify the microphone indicator, independent row log and surviving draft. Record whether the planner reply arrived before or after the interruption.

The [release gate](../../ROADMAP.md#remaining-exit-gates) requires actual microphone, focus and takeover evidence. Browser interaction results cannot close it.

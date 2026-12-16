# Launcher interaction tests

Run `npm run test:interaction` from the checkout after installing npm dependencies and Chrome. Release checks include these cases with `npm run bench:release -- --browser`.

Playwright loads the production launcher HTML, CSS and JavaScript in a fresh Chrome context per case. It types, presses Enter and Escape, clicks and double-clicks actual controls and waits for observable UI or IPC events. Tests delay model replies and inject completion, permission and speech events at specific points. No real microphone, external site, provider, OS prompt or desktop mutation is used. An IPC log counts requests and approvals independently from displayed status. Any unexpected command fails the case.

| User behavior | What must hold |
|---|---|
| Press Escape during planning | Keep the request editable. A delayed answer cannot open a review. |
| Decline Accessibility | Keep the draft. No planner or sample launch. |
| Cancel the first review | No action or follow-up. |
| Choose Run only | One approval, no subsequent disclosure. |
| Double-click Run and plan next | One first action. A second change needs a separate approval. |
| Stop before the first action settles | A stale completion cannot continue. |
| Replace Blue with Green during replanning | Only the corrected review may dispatch even when Blue arrives last. |
| Revoke permission after approval | Retire the task and ignore late completion. |
| Receive an unknown result | Lock entry until explicit reconciliation. Never resubmit the effect. |
| Correct a spoken request before sharing | Only the corrected transcript crosses the text-only boundary. |
| Refuse transcript sharing and press Enter | Never silently send the transcript as a typed request. |
| Press Escape at the second review | Preserve the first verified result and discard the second proposal. |

Native Rust tests independently cover the real controller, including scope changes, missing receipts and Stop after dispatch. A separate opt-in Kie probe checks a resize, a changed row ID, and a correction from selection to guidance using synthetic controls.

## Manual hardware trial

Use disposable Reports data. Ask for a resize followed by selection. Verify the starting width and selected row independently. Repeat from a reset baseline for each interruption.

1. Deny access and check that the draft survives. Regrant access yourself only when ready.
2. Choose **Run only** and check width, unchanged selection and the absence of further planner calls.
3. Choose **Run and plan next**, then move the pointer during preview. Check the actual width and selection before continuing.
4. After a verified resize, interrupt the next review. Check that width changed just once and selection stayed unchanged.
5. Repeat with a spoken correction and a different foreground window. Check the independent fixture log for stale actions and record the exact phase of each intervention.

The [release gate](../../ROADMAP.md#remaining-exit-gates) requires actual microphone, focus and takeover evidence. Browser interaction results cannot close it.

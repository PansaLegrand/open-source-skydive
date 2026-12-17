# Try Local Assist

**Model-first preview.** Connect a model for natural requests. Use the main microphone to ask a question or request an action. Fixed resize and undo buttons remain local.

## Working through a request

Describe the whole goal. The model can take more than one step and receives verified outcomes before deciding what to do next. Expand **Activity** to see proposed actions for the current task. A progress label is not proof of success. Check the final answer and any native warning about an uncertain effect. Use Stop to interrupt. New objectives can require another explicit grant. [Current limits](agent-loop.md#what-still-has-a-specialized-contract)

## Start with the symbol

Click the symbol at the top of the screen to type. Try `open Calculator` or `open a new doc in pages`. On Mac, a typed Pages request can offer one blank unsaved document for review. A direct spoken blank request can start when access is available. [Document access](#document-access-on-mac) explains how to resolve a blocked request.

In a [voice build](offline-voice.md), click the microphone in the field. On a Mac, hover to reveal the microphone or try Command Shift Space when available. One press requests up to 90 seconds of hands-free local speech. The composer opens for voice. Speak as soon as you see **Listening**. Pause briefly. The configured model gets the final words and app inventory and can answer or act. There is no need to hold the key. The bundled Whisper model works independently of Apple’s installed languages. Stop ends work. Mute ends capture. Collapse hides only the composer.

Open **…** to change target manually, access Settings or use **Help & examples**. Choose **Practice** for the isolated editor. Choose **Try a task** on a Mac to start the signed companion. **Window actions** exposes the existing detailed controls. **Voice & screen sharing** is a separate hosted read-only guide. No hosted account or API key is needed for the local sample.

For a spoken resize, say “make it wider” and pause. The native host checks the target and previews the change automatically. Enable **Review speech before sending** in Settings and choose **Plan in** the selected window if you want to share its labels and recent turns.

A question like “How do I open Pages?” should display an answer immediately after planning. To request a visual guide, first enable speech review and select the intended window under **…**. Review the extra data listed before choosing **Guide with labels**. The optional **Share text only** action excludes the app inventory. Neither choice sends images or audio.

## Document access on Mac

Open **… → Ink & diagnostics** to see which checks are on. **Controls** shows Accessibility. **Global stop** reports whether Skydive can detect interrupts. Returning from System Settings refreshes both. Grant Accessibility first and use **Recheck access**. Input Monitoring is a fallback if Global stop remains off. Under **System Settings → Privacy & Security**, check the copy of Open Source Skydive you are running. Page capture is unnecessary for creating a blank document.

When a document request needs access, choose the relevant **Review** button. macOS controls whether permission is granted. Pages may also require **Review Pages Automation** once Pages is running. If a file picker is open, dismiss it before trying again. **Recheck and create** checks the stored request locally and proceeds only when ready. The check itself runs locally. If ready, subsequent steps can use additional calls to the same model. The review expires after one minute. If you need to restart the app or the review expires, make a fresh request after checking the editor.

**Open Pages only** authorizes a smaller goal when offered. **Cancel** leaves your request editable. If creation may have been issued, inspect the editor before reconciling. The permission flow never retries an uncertain creation.

## Opening an app for part of a task

A direct request like “Open Calculator” can launch the app. If the planner proposes opening an app as one step of a larger request, Skydive shows the original task and a choice to open the app or cancel. Choosing Open permits that launch once. The host still checks the resulting window. **Continue with labels** requests a separate read-only follow-up. **Run window steps** lets the planner use supported controls in the verified window, with a new check after each change. A text edit still gets a separate review. Choose **Stop here** to finish after launch.

For a direct public search on Mac, say or type “search sport in youtube” with a connected planner. Expect **Search www.youtube.com?** and **sport**. A proposal to open an app alone cannot run a search. If Global stop is unavailable, first recheck access for the signed preview. Review Input Monitoring only if needed. After a required restart or expired request, ask again. Check the hostname and exact search words before **Search once**. Chrome must be installed in Applications. Input Monitoring lets you take over. The agent chooses individual steps in a new signed-out window, using up to eight more calls to the configured model. It receives control states and verified action names. After clicking **Search once**, leave the pointer and keyboard idle. Keyboard users can focus the button and release Enter or Space. Typing, scrolling or moving the pointer during the search interrupts it. Close the separate Chrome instance after use. If a prompt blocks the search, finish privately or cancel. Check an uncertain result before asking again.

An interruption during confirmation means no website request was sent. If Chrome has opened, check the separate window before retrying. No failed or uncertain submission is retried automatically. [Search interruption test](benchmarks.md#developer-preview-073-dev13).

During review, holding Enter or submitting the unchanged request cannot start another launch or creation. Tab to the review to scroll long content, then choose an action. Escape or Stop retires pending work. If a change may already have happened, inspect it before reconciling.

## Try the previous window

For tasks that need labels, use **Use labels from** beside the original window title in the composer. No need to open the window list first. Inspect the sharing line before submitting. **Remove window** clears the target while keeping your draft. The button appears for up to 30 seconds. If the window changes or the launcher loses focus, reopen the symbol from the intended app. **More** still lets you select a specific window.

With access available, focus a disposable resizable window. Click the symbol and ask for a wider window. The host checks focus after hiding the composer. Move the pointer during the visible preview to cancel. A different foreground window blocks the action.

This path is experimental. A suggestion expires 30 seconds after invocation. A typed follow-up to a completed row guide can reuse the original window within that time. Clicking a numbered option does not reset the timer. If you switch apps, move the window or open system settings, start again from the intended window. Skydive never forces an unrelated app to the front. When no unique target is available, use the manual picker in **…**. On Mac, review Accessibility first. A separate Input Monitoring request appears only if global Stop is still unavailable. Reviewing permission does not run the command.

## Resize a named window

For a disposable test, keep a single resizable editor window visible. Select another app in Skydive. Type “Make the TextEdit window wider” on Mac or “Make the Notepad window wider” on Windows. The model must identify the named app. If the review shows a different app or title, cancel.

**Use this window** changes the selected scope locally. Approval does not send a new image, new labels or another model request. Future requests in the window may share its labels under the usual disclosure. An ambiguous target, a changed identity, a private window or input during verification blocks the handoff. The app must already be running. If the OS refuses, choose the target manually or stop.

When focus must change, the host previews it, uses a single permit and verifies foreground identity before previewing a separate 80-point or 80-pixel width change. Stop remains available. Unknown focus blocks resizing. A separate “Undo” can restore a verified width while the same frame still matches. It leaves the editor in front. Both platforms still need [physical checks](../ROADMAP.md#todos-for-human-and-hardware-review).

## Windows resize

Select a disposable resizable window. Use **Window actions** and type `wider`, `narrower` or `undo resize`, or choose the corresponding button. Return to the selected window within 20 seconds, then hold still. Confirm that the visible width changes by 80 physical pixels. The driver checks both window frames and the selected foreground app. It will refuse a changed window or a new input during the preview.

Use an ordinary per-monitor DPI-aware window with its title bar visible and room on one monitor. Avoid maximized, fullscreen, always-on-top, popup, layered, owned or elevated windows and active drags or menus. After an uncertain result, inspect the actual window before acknowledging it. Never assume an uncertain change failed. Windows Guide is read-only and separate.

## Windows File Explorer

The experimental driver supports a single identifiable File Explorer view on a local fixed disk. Try a small folder containing only disposable files, such as the Skydive Reports folder from `npm run bench:workspace -- --manual`. Choose the window and ask “Find the second report.” Correct it to “The blue one.” Check that the highlight moves and the file selection stays unchanged. If numbered choices appear, a click resolves the guide locally. Ask “Select it” separately and check the highlighted name in Explorer. The driver uses selection only. Explorer can display a preview.

The driver requires a unique Shell folder view, a visible UI Automation item with matching display name, and verification of the same file on disk. A preview expires if its target moves. The driver checks the resulting selection in both interfaces. Lists over 128 items, ambiguous tabs, multiple selections, visible subdirectories, links, cloud placeholders and unsupported layouts can block the operation. [Hardware acceptance remains open](../ROADMAP.md#remaining-exit-gates).

## Mac first action

Keep **Open Source Skydive.app** and **Skydive Reports.app** together in the same folder. Use the pair from the same build. Configure a model first. You can type each request.

1. Open **Open Source Skydive**, click its symbol, then choose **… → Help & examples → Try a task**. After a local permission check this opens Reports and selects its window in Local Assist. If another window is selected, first choose the launcher-only entry in the target list.
2. If **Sample setup** appears, choose **Request Accessibility** first, then **Check again**. Only request Input Monitoring if the event-listening check still fails. Review each Mac prompt. If you decide to allow access, enable this copy of **Open Source Skydive** under **System Settings → Privacy & Security** in the requested list, then click **Check again**. Quit and reopen the app if macOS requests it. For a permission-free test, choose **Open Practice**, **Show me portrait**, **Actually, square** and **Do it for me**. Practice changes only the built-in sample editor.
3. Ask “Check Show details and turn it on if it is off.” Choose **Ask model**. Switch to Reports if needed and hold still. Watch for a preview and one verified change only when the checkbox starts off.
4. Look for the checked box and “Row 1 of 4” at the bottom. Return to Assist. **Undo resize** should refuse this operation and leave the checkbox on. **Undo toggle or resize** should restore the checkbox when you switch back to Reports.
5. Run `Switch to Compact`, then `Switch to Comfortable`, returning to Reports after each command. Check the row spacing. The two display modes are selected explicitly.
6. Optional negative test in this synthetic app only. Try `Toggle Share publicly`. Assist must refuse it and leave that checkbox off. The sample has no sharing code.

If the launcher says the sample is unavailable, close older copies and keep the two matching apps together. A focus timeout is safe to retry after checking the window. If the app asks for reconciliation, inspect the actual control first. Never repeat an uncertain toggle blindly.

## Review an optional Guide suggestion

With a configured text planner and the matching sample selected, ask where Show details is. A final Guide that identifies an eligible control can offer **Review in Assist**. Review shows an exact command and the proposed state change. Only **Run once** can request the operation. The native review expires after 30 seconds. Discarding it, moving the target, changing state or switching windows invalidates it. Image proposals and Live cannot supply control actions.

Other apps remain eligible for window width changes, supported Finder and File Explorer row selection, experimental native tab selection, bounded vertical scrollbar steps, role-based menu/disclosure expansion (with consequential-label vetoes) and reviewed edits on focused non-credential AX/UIA text fields. Arbitrary binary checkbox toggles remain restricted to the signed sample until independent effect readback is qualified, and links or consequential buttons remain blocked.

In Finder use List view (Command-2) and make the folder the front window. A section heading does not count as a file. If you have four synthetic files named Amber Report.txt, Blue Report.txt, Green Report.txt and Red Report.txt in that order, `show me the second report` should identify Blue Report.txt. Only `select Blue Report.txt` or a separate explicit selection request should change the selection. In TextEdit try **Wider +80** and **Undo resize** on a disposable document. If Assist reports a focus timeout, bring the correct window to the front and repeat the request. It will never choose a different window for you.

**Stop** in the launcher, Escape with the panel focused, or double Escape globally when monitoring is available interrupt the session. Moving the pointer or typing during the action preview cancels the pending effect. Stop cannot recall a write already sent to another app. Check its state before reconciling any uncertain outcome. The host does not retry the write.

## Correct the target

In the sample app, start with Amber selected. Use the following commands one at a time in Assist, returning to Reports after each request. Let each guide finish.

1. **Find the second report** resolves Green in the initial order.
2. Press **Reorder** in Reports. **Wait, the blue one** asks the model to identify the corrected row in the new observation. Verify the highlight. Clarify ambiguity before requesting a selection.
3. **Select it** requests the last guided name once. It resolves the location again and displays the preview before making any change. You can use an exact command such as **Select Blue Report** instead.

With speech review enabled, use **Plan in** the selected window for one spoken turn or **Plan here until Stop** to reuse that choice while the composer stays visible. The latter shares future final transcripts and the same window context automatically. **End voice sharing** stops the active task and revokes the choice. You can type the last request directly over the corrected transcript. The next selection must match the refreshed guide. If the item changed, ask for a new guide first. Stop clears the reference. [Conversation test](benchmarks.md#following-a-corrected-guide).

For Finder the matched row must refer to a local item with accessible metadata. The host compares its local URL and file identity without opening its contents. Remote locations, symbolic links and unavailable metadata are refused. The reference expires 30 seconds after resolving the guide. It requires the same window, process, title and set of visible names. Reordering those names is allowed. A changed list, ambiguous match, Stop, unrelated command or an already used reference requires a fresh request. A plain “wait” pauses voice input handling until the next command. The model interprets “Wait, the blue one” as a correction. Only approve a selection when you intend to act.

For a read-only tracking check on an interactive Mac, run `npm run bench:m1:tracking`. A temporary Reports window takes focus and reorders itself once, then closes. Leave it in front during the test. The independent log checks the guide rectangle before and after the move and verifies that Amber stayed selected. The regular Reports app does not reorder itself. [Results and limits](benchmarks.md#tracking-a-reordered-report).

## Optional local speech

The voice build checks the Whisper model before starting microphone capture. A model-free Mac build checks for a supported local English recognizer instead. If neither is available, type the request or install the [voice build](offline-voice.md).

With speech review enabled, choose **Plan in** the named window to share the current transcript, app list, selected window context and recent turns. Watch the preview and stop if the target is wrong. Start the microphone again for a follow-up. Audio remains local. Use the physical Stop controls during planning or action review.

## Reproduce the independent test

On a Mac with Xcode and the [build prerequisites](../README.md#build-from-source), run these commands from the repository root. No provider configuration is needed.

~~~sh
npm run test:desktop
sh scripts/package-mac.sh --apps-only
mkdir -p .local
"dist/Skydive Reports.app/Contents/MacOS/skydive-reports" > .local/task.jsonl
~~~

While the fixture runs, open the packaged app in `dist`. For the scored run, press **Reorder** once in Reports, select **Blue Report** through Assist, widen once, then undo. Return focus using the app switcher or the static subtitle. Do not select a row by hand. Close the fixture window to flush the final record. Then run the verifier.

~~~sh
node scripts/m1-fixture/verify.mjs .local/task.jsonl
~~~

Use a new fixture process and fresh log for each trial. Refresh the picker after restarting the target. For the stop trial, submit `wider` and immediately press Escape before switching to the window. Confirm Stop in the launcher, switch to Reports, wait beyond the preview and close it. For a movement calibration, press **Move ×100** once, wait for the button to re-enable and close. Pass `stop` or `movement` after the corresponding filename to the verifier.

The verifier checks the external state sequence. It cannot establish who changed the app, when ink was visible or whether the microphone was working. Pair it with an observed run and a host trace. Launch the Mac executable with `SKY_ASSIST_TRACE=1` to print elapsed milliseconds, turn number and phases only. These times start at the first trace event. The fixture uses system uptime. Do not subtract timestamps between the two. Keep logs local. See [benchmark results](benchmarks.md#native-assist-trial).

For a separate control trace, run the same Reports executable with stdout redirected to `.local/controls.jsonl`. Open the paired launcher, choose the already running Reports window and follow steps 3–6 above. Close Reports. Run `node scripts/m1-fixture/verify.mjs .local/controls.jsonl controls` to check the exact four display changes, unchanged selection and width, restored density and inactive decoy. This is an external state check. It cannot identify which person or app caused an effect.

## Page excerpts and guided steps

Type a question before choosing **… → Preview page text** on the selected window. The local preview can include up to 2,600 characters of static document text. It may omit paragraphs or show items out of order. Check the excerpt before choosing **Share excerpt once**. Editing the question or changing the window retires this choice. The explicit sharing step includes the local task date when available. If you submit a request first, **Share page text once** allows a fresh read of that window instead of a local preview.

Try a disposable page with “October shipped 800 units” and “November shipped 920 units” on separate lines. Ask “How much did shipments change in units and percent?” Expect an increase of 120 units or 15%. Expand the quotes to check the monthly values and any local calculations. Tab reaches the evidence before the draft choices. If the planner reports missing inputs, the explanation has no draft buttons. Check for missing rows or the wrong data even when quotes are present. Choose **Review as Word draft**, check the title and body, then choose **Save document** and a local folder. Only the answer goes into the body. An excerpt grants no control or file authority.

For a semantic guide, **Follow steps** offers a separate two-minute grant for up to four read-only updates. Bring the selected window forward, then use a tap, click or keyboard activation. The host rechecks ownership of the foreground surface and requires two matching observations of the new controls. The host may request a refreshed guide if those controls change during inference. An unrelated window, unproven ownership, inaccessible controls or unavailable input timing stops progress. Use Stop to end sharing.

Tab selection requires a native tab group on Mac or a UI Automation selection container on Windows. Each vertical scroll needs a visible supported scroll bar and moves by at most one tenth of its range. A longer request may continue in the same direction if the host verifies movement and the next position matches. The task allows ten operations total, including a requested selection. Stop leaves completed scrolls in place. An inconclusive readback requires reconciliation. The paired Reports controls retain their signed-app checks.

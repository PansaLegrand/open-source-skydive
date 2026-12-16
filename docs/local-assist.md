# Try Local Assist

**Model-first preview.** Connect a model for natural requests. Use the main microphone and choose **Plan task with app list** to review a spoken action. The older direct speech, provisional hints and scoped command microphone below describe historical trials. Fixed action buttons remain local.

## Start with the symbol

Click the symbol at the top of the screen to type. Try `open Calculator` or `open a new doc in pages`. An unsaved Pages document is still unsupported. A separate request can create a [saved Word document](document-copies.md). Choosing **Open Pages only** consents to launch the app alone. **Cancel** keeps the draft.

In a [voice build](offline-voice.md), click the microphone in the field. On a Mac, hover to reveal the microphone or try Command Shift Space when available. One press requests up to 90 seconds of hands-free local speech. There is no need to hold the key. The bundled Whisper model works independently of Apple’s installed languages. Stop ends work. Mute ends capture. Collapse hides only the composer.

Open **…** to change target manually, access Settings or use **Help & examples**. Choose **Practice** for the isolated editor. Choose **Try a task** on a Mac to start the signed companion. **Window actions** exposes the existing detailed controls. **Voice & screen sharing** is a separate hosted read-only guide. No hosted account or API key is needed for the local sample.

With the field collapsed and permissions granted, focus an ordinary disposable editor. Let the window settle before speaking. Say “make it wider”, “narrower” or “undo resize”. A stable, unambiguous foreground target may proceed after the preview without clicking Use. A change of focus, a new utterance or physical input interrupts the pending step. A missing title, an unverified target or a typed request can still require **Use**. A file save always has a separate review.

For a question like “Why is format unavailable?”, click the symbol to review the words. **Share text only** asks the configured planner for a text answer. To request a visual guide, first select the intended window under **…**. Review the extra data listed before choosing **Guide with labels**. No image or audio is sent by either button. Cancel sends nothing.

## Try the previous window

With window access already available, focus a disposable, resizable window. Click the symbol, type `wider` and check the suggested app. **Cancel** keeps the draft. **Use** dismisses the field for this one local operation. Leave the pointer and keyboard alone. Skydive checks whether focus returned, shows the preview and checks the width after the operation. Click the symbol again for the result. To reverse a verified resize, invoke the symbol from the same window and type `undo resize`.

This path is experimental. A suggestion expires 30 seconds after invocation. If you switch apps, move the window or open system settings, start again from the intended window. Skydive never forces an unrelated app to the front. When no unique target is available, use the manual picker in **…**. On Mac, review Accessibility first. A separate Input Monitoring request appears only if global Stop is still unavailable. Reviewing permission does not run the command.

## Windows resize

Select a disposable resizable window. Use **Window actions** and type `wider`, `narrower` or `undo resize`, or choose the corresponding button. Return to the selected window within 20 seconds, then hold still. Confirm that the visible width changes by 80 physical pixels. The driver checks both window frames and the selected foreground app. It will refuse a changed window or a new input during the preview.

Use an ordinary per-monitor DPI-aware window with its title bar visible and room on one monitor. Avoid maximized, fullscreen, always-on-top, popup, layered, owned or elevated windows and active drags or menus. After an uncertain result, inspect the actual window before acknowledging it. Never assume an uncertain change failed. Windows Guide is read-only and separate. Windows Assist has no speech or row selection yet.

## Mac first action

Keep **Open Source Skydive.app** and **Skydive Reports.app** together in the same folder. Use the pair from the same build. No terminal, provider configuration or microphone is needed for the manual test.

1. Open **Open Source Skydive**, click its symbol, then choose **… → Help & examples → Try a task**. After a local permission check this opens Reports and selects its window in Local Assist. If another window is selected, first choose the launcher-only entry in the target list.
2. If **Sample setup** appears, choose **Request Accessibility** first, then **Check again**. Only request Input Monitoring if the event-listening check still fails. Review each Mac prompt. If you decide to allow access, enable this copy of **Open Source Skydive** under **System Settings → Privacy & Security** in the requested list, then click **Check again**. Quit and reopen the app if macOS requests it. For a permission-free test, choose **Open Practice**, **Show me portrait**, **Actually, square** and **Do it for me**. Practice changes only the built-in sample editor.
3. In **Local command**, use `Toggle Show details`. The sample fills it for you. Click **Run once**, switch to Reports within 20 seconds and stop moving the pointer. Click a blank part of the title bar to focus Reports if needed. Avoid clicking a checkbox yourself.
4. Look for the checked box and “Row 1 of 4” at the bottom. Return to Assist. **Undo resize** should refuse this operation and leave the checkbox on. **Undo toggle or resize** should restore the checkbox when you switch back to Reports.
5. Run `Switch to Compact`, then `Switch to Comfortable`, returning to Reports after each command. Check the row spacing. The two display modes are selected explicitly.
6. Optional negative test in this synthetic app only. Try `Toggle Share publicly`. Assist must refuse it and leave that checkbox off. The sample has no sharing code.

If the launcher says the sample is unavailable, close older copies and keep the two matching apps together. A focus timeout is safe to retry after checking the window. If the app asks for reconciliation, inspect the actual control first. Never repeat an uncertain toggle blindly.

## Review an optional Guide suggestion

With a configured text planner and the matching sample selected, ask where Show details is. A final Guide that identifies an eligible control can offer **Review in Assist**. Review shows an exact command and the proposed state change. Only **Run once** can request the operation. The native review expires after 30 seconds. Discarding it, moving the target, changing state or switching windows invalidates it. Image proposals and Live cannot supply control actions.

Other apps remain eligible for the existing window width operation and supported Finder row selection. The host does not press arbitrary checkboxes, tabs, radio buttons, disclosure triangles, links or menu items. It checks the companion's binary, process, window and exact control again before each press.

In Finder use List view (Command-2) and make the folder the front window. A section heading does not count as a file. If you have four synthetic files named Amber Report.txt, Blue Report.txt, Green Report.txt and Red Report.txt in that order, `show me the second report` should identify Blue Report.txt. Only `select Blue Report.txt` or a separate explicit selection request should change the selection. In TextEdit try **Wider +80** and **Undo resize** on a disposable document. If Assist reports a focus timeout, bring the correct window to the front and repeat the request. It will never choose a different window for you.

**Stop** in the launcher, Escape with the panel focused, or double Escape globally when monitoring is available interrupt the session. Moving the pointer or typing during the action preview cancels the pending effect. Stop cannot recall a write already sent to another app. Check its state before reconciling any uncertain outcome. The host does not retry the write.

## Correct the target

In the sample app, start with Amber selected. Use the following commands one at a time in Assist, returning to Reports after each request. Let each guide finish.

1. **Find the second report** resolves Green in the initial order.
2. Press **Reorder** in Reports. **Wait, the blue one** looks for the whole word “blue” among the current visible names. This is read-only. Two matches require an exact name.
3. **Select it** requests the last guided name once. It resolves the location again and displays the preview before making any change. You can use an exact command such as **Select Blue Report** instead.

For Finder the matched row must refer to a local item with accessible metadata. The host compares its local URL and file identity without opening its contents. Remote locations, symbolic links and unavailable metadata are refused. The reference expires 30 seconds after resolving the guide. It requires the same window, process, title and set of visible names. Reordering those names is allowed. A changed list, ambiguous match, Stop, unrelated command or an already used reference requires a fresh request. A plain “wait” pauses voice input handling until the next command. “Wait, the blue one” is a narrowly recognized read-only correction.

## Optional local speech

The voice build checks the Whisper model before starting microphone capture. A model-free Mac build checks for a supported local English recognizer instead. If neither is available, type the request or install the [voice build](offline-voice.md).

Choose **Start local voice** only in a quiet space, with a harmless target in view. This allows English commands for up to 90 seconds. The packaged app requests Microphone permission. Only Apple Speech needs Speech Recognition access. An unavailable local English recognizer ends the attempt. No fallback to a network recognizer or planner is allowed. Switch to the target before speaking. Leave a brief silence between commands.

| Say | Expected behavior |
|---|---|
| “Show me the second report” | Briefly mark the second visible row without selecting it. |
| “Wait” followed by a new sentence, “Select Blue Report” | Interrupt the pending command, then resolve the named row from the current list. |
| “Wider” or “Narrower” | Preview and request one 80-point width change. |
| “Toggle Show details” | Toggle the approved checkbox in Skydive Reports. |
| “Switch to Compact” or “Switch to Comfortable” | Set report row density in the paired sample. |
| “Undo” or “Undo resize” | Restore the last verified resize or toggle (`Undo resize` restores resizes only) if the target is unchanged. |
| “Stop” | End local voice. Use the physical stop controls if speech fails. |

Recognition can mishear commands or background speech. There is no speaker authentication. Partials are display-only. An adaptive noise-floor energy detector (`AdaptiveVad`) interrupts on new speech while settling steady room hum. Unmatched phrases, unfocused windows, or recent input prompt for clarification instead of ending the listening session, while target changes, permission loss, and unknown outcomes still stop immediately. The app uses final phrases from a restricted grammar. It understands one recent guided name. It cannot operate across windows, click arbitrary push buttons, type into documents or complete a billing task. End voice before switching to private work. No live microphone result is claimed in this preview.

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

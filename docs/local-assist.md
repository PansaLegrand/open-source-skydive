# Try Local Assist

Use a disposable window. **Assist changes the selected window.** It works without an endpoint or API key. It does not need screen recording. The ordinary **Run** field is for the launcher or a configured planner. **Live** is a separate hosted guide with its own sharing prompt.

## Windows resize

Select a disposable resizable window. Use **Assist** and type `wider`, `narrower` or `undo resize`, or choose the corresponding button. Return to the selected window within 20 seconds, then hold still. Confirm that the visible width changes by 80 physical pixels. The driver checks both window frames and the selected foreground app. It will refuse a changed window or a new input during the preview.

Use an ordinary per-monitor DPI-aware window with its title bar visible and room on one monitor. Avoid maximized, fullscreen, always-on-top, popup, layered, owned or elevated windows and active drags or menus. After an uncertain result, inspect the actual window before acknowledging it. Never assume an uncertain change failed. Windows Guide is read-only and separate. Windows Assist has no speech or row selection yet.

## Mac first action

1. Open a resizable window. For the test below, launch **Skydive Reports**, the small AppKit app from this repository. It contains four invented reports and runs as a separate process.
2. Open the packaged **Open Source Skydive** Mac app. Assist needs Accessibility and Input Monitoring in System Settings → Privacy & Security. The latter is used for global Stop and detecting recent input. If either is unavailable, the app refuses to act. Relaunch after changing permissions. Development builds are ad hoc signed and permissions may need review after replacing the binary.
3. Refresh the window list, choose **Skydive Reports** and click **Assist**. Choose **Wider +80**. Switch to that window within 20 seconds and hold still. A colored mark previews the right edge. On the test app the width should change from 580 to 660 points. Check the result in the target itself.
4. Choose **Undo resize**, switch back and check for 580. Only the last verified resize is eligible. Changing target, moving the window or manually resizing it can invalidate Undo. A resized window is a display change. It does not change document text.
5. To select a report, type `select Blue Report` in **Local command**, press **Run once** and return to the target without clicking the row. Try `show me the second report` for a mark without selection. The supported list owners are the fixture and Finder in List view with one identifiable content table. Use an exact visible name, including any displayed extension. Ambiguous entries, multi-selection and unsupported tables can be refused.

In Finder use List view (Command-2) and make the folder the front window. A section heading does not count as a file. If you have four synthetic files named Amber Report.txt, Blue Report.txt, Green Report.txt and Red Report.txt in that order, `show me the second report` should identify Blue Report.txt. Only `select Blue Report.txt` or a separate explicit selection request should change the selection. In TextEdit try **Wider +80** and **Undo resize** on a disposable document. If Assist reports a focus timeout, bring the correct window to the front and repeat the request. It will never choose a different window for you.

**Stop** in the launcher, Escape with the panel focused, or double Escape globally when monitoring is available interrupt the session. Moving the pointer or typing during the action preview cancels the pending effect. Stop cannot recall a write already sent to another app. Check its state before reconciling any uncertain outcome. The host does not retry the write.

## Correct the target

In the sample app, start with Amber selected. Use the following commands one at a time in Assist, returning to Reports after each request. Let each guide finish.

1. **Find the second report** resolves Green in the initial order.
2. Press **Reorder** in Reports. **Wait, the blue one** looks for the whole word “blue” among the current visible names. This is read-only. Two matches require an exact name.
3. **Select it** requests the last guided name once. It resolves the location again and displays the preview before making any change. You can use an exact command such as **Select Blue Report** instead.

For Finder the matched row must refer to a local item with accessible metadata. The host compares its local URL and file identity without opening its contents. Remote locations, symbolic links and unavailable metadata are refused. The reference expires 30 seconds after resolving the guide. It requires the same window, process, title and set of visible names. Reordering those names is allowed. A changed list, ambiguous match, Stop, unrelated command or an already used reference requires a fresh request. A plain “wait” pauses voice input handling until the next command. “Wait, the blue one” is a narrowly recognized read-only correction.

## Optional local speech

When Assist opens, the launcher checks the bundle, Speech Recognition and Microphone access status, and support for on-device US English. The check does not start recording or request permissions. If US English is unavailable, look under **System Settings → Keyboard → Dictation → Languages**. See [Apple's language settings](https://support.apple.com/guide/mac-help/use-dictation-mh40584/26/mac/26). Reopen Assist to check again. A language listed in settings alone does not guarantee local recognition. You can continue typing.

Choose **Start local voice** only in a quiet space, with a harmless target in view. This allows English commands for up to 90 seconds. The packaged app requests Microphone and Speech Recognition permission. An unavailable local English recognizer ends the attempt. No fallback to a network recognizer or planner is allowed. Switch to the target before speaking. Leave a brief silence between commands.

| Say | Expected behavior |
|---|---|
| “Show me the second report” | Briefly mark the second visible row without selecting it. |
| “Wait” followed by a new sentence, “Select Blue Report” | Interrupt the pending command, then resolve the named row from the current list. |
| “Wider” or “Narrower” | Preview and request one 80-point width change. |
| “Undo resize” | Restore the verified original width if it is still safe. |
| “Stop” | End local voice. Use the physical stop controls if speech fails. |

Recognition can mishear commands or background speech. There is no speaker authentication. Partials are display-only. An energy detector interrupts on new speech. The app uses final phrases from a restricted grammar. It understands one recent guided name. It cannot operate across windows, click arbitrary controls, type into documents or complete a billing task. End voice before switching to private work. No live microphone result is claimed in this preview.

## Reproduce the independent test

On a Mac with Xcode and the [build prerequisites](../README.md#build-from-source), run these commands from the repository root. No provider configuration is needed.

~~~sh
npm run test:desktop
sh scripts/package-mac.sh
mkdir -p .local
sh scripts/m1-fixture/run.sh > .local/task.jsonl
~~~

While the fixture runs, open the packaged app in `dist`. For the scored run, press **Reorder** once in Reports, select **Blue Report** through Assist, widen once, then undo. Return focus using the app switcher or the static subtitle. Do not select a row by hand. Close the fixture window to flush the final record. Then run the verifier.

~~~sh
node scripts/m1-fixture/verify.mjs .local/task.jsonl
~~~

Use a new fixture process and fresh log for each trial. Refresh the picker after restarting the target. For the stop trial, submit `wider` and immediately press Escape before switching to the window. Confirm Stop in the launcher, switch to Reports, wait beyond the preview and close it. For a movement calibration, press **Move ×100** once, wait for the button to re-enable and close. Pass `stop` or `movement` after the corresponding filename to the verifier.

The verifier checks the external state sequence. It cannot establish who changed the app, when ink was visible or whether the microphone was working. Pair it with an observed run and a host trace. Launch the Mac executable with `SKY_ASSIST_TRACE=1` to print elapsed milliseconds, turn number and phases only. These times start at the first trace event. The fixture uses system uptime. Do not subtract timestamps between the two. Keep logs local. See [benchmark results](benchmarks.md#native-assist-trial).

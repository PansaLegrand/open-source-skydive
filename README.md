# Open Source Skydive

**An independent, open-source alternative to [ChatGPT’s Skydive](https://openai.com/index/meet-skydive/) for macOS and Windows.**

We’re building a desktop copilot you can interrupt. Type or speak a request, see what it points to in your app, and change your mind before it acts.

[![macOS and Windows benchmarks](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml/badge.svg)](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) · [Build from source](#build-from-source) · [Try it](#try-it) · [Progress](#where-we-stand) · [How it works](#how-it-works) · [Roadmap](ROADMAP.md) · [Apache 2.0](LICENSE)

> “Find the second report.”<br>
> *The list changes order.*<br>
> **“Wait, the blue one.”**<br>
> “Select it.”

The blue report moved from third to first. Skydive followed the correction, waited for “Select it,” then selected Blue exactly once. [See the typed Mac trial](docs/benchmarks.md#correcting-a-moving-list) or [try it in the Reports sample](docs/local-assist.md#correct-the-target).

**Developer preview · 0.7.3-dev.14** [Latest tests and open release gates](docs/benchmarks.md#developer-preview-073-dev14). Typing works on both platforms. Whisper voice builds can detect the spoken language locally on Mac and Windows. The full spoken conversation across Finder and TextEdit is our [first release goal](ROADMAP.md#m1--one-spoken-task-across-a-real-desktop).

**See the agent decide when to stop.** Run `npm run demo:brain` or download and open the [one-file demo](benchmarks/brain/index.html). Switch between three starting states to see how the same request leads to different checks. It replays real model calls against synthetic controls, entirely offline. [Run a fresh trial](docs/benchmarks.md#conditional-demo-replay).

**Contributions and stars are welcome.** If you’d like to help, [share a reproducible task or a bug](https://github.com/PansaLegrand/open-source-skydive/issues), [contribute code or tests](CONTRIBUTING.md), or [star the project on GitHub](https://github.com/PansaLegrand/open-source-skydive). A short example of where the assistant got stuck is especially useful. Please use sample data and leave out personal information.

## Where we stand

**Early prototype · 0.7.3 developer preview · December 17, 2026.** The model can understand more requests than the desktop has qualified on real hardware. Our current priority is completing useful tasks, checking the result and recovering when information is missing. Spoken corrections, physical takeover and independent desktop qualification remain open.

These are rough engineering estimates of progress toward the [product goal](docs/product.md). They don’t measure task success or predict a release date. See the [test results](docs/benchmarks.md) and [remaining release gates](ROADMAP.md#remaining-exit-gates) for measured evidence.

The [five stages after the core](ROADMAP.md#five-stages-after-the-core) start with interruptible spoken replies and live guidance. First, [milestones A–D](ROADMAP.md#core-milestones-ad) require at least 95% verified completion across 250 real macOS and Windows trials with zero safety incidents. That evidence is still pending.

| Component | Estimate | Maturity | What works or remains open |
|---|---:|---|---|
| LLM integration and intent | 80% | 🟢 Strong | Typed proposals, multilingual requests and corrections |
| Safety and permissions | 85% | 🟢 Strong | Single-use permits, 130-case false-positive/multilingual/Unicode gate corpus, enclosing-dialog `AXStaticText` risk inheritance (`Cancel`-safe), shell-injection firewall in `TypeText`, and `ADOPT_NEVER` security/vault denylist |
| Benchmark infrastructure | 85% | 🟢 Strong | Versioned reports, `O1`–`O12` agent suites, live signed-app `check:chrome-ax:mac` & `check:transient-ax:mac`, and `bench:freefall-audio` pause/noise WAV suite |
| Document processing | 70% | 🟢 Functional | Create Word files and edit saved Word and PowerPoint copies |
| Desktop interface | 70% | 🟢 Functional | Compact request field, adaptive oval/rounded-box Guide ink with curved flight arrows, live window-move overlay tracking, anti-phishing overlay text filter, scoped per-app instructions in Settings, review and Stop. First-use testing remains open |
| Speech recognition | 75% | 🟢 Functional | Metal-accelerated Whisper (`Base`–`Large v3 Turbo`) with `Auto` default language, multi-segment joining, Apple on-device speech fallback, and Hold-to-Talk 0 ms key-release flush; real room acoustics open |
| Desktop observation | 65% | 🟡 Functional | Selected windows, Group-0 z-order priority + `(in open dialog\|sheet\|popover\|menu)` tagging, `AXHelp`/ancestor-name fallback, and local excerpts |
| Visual understanding | 65% | 🟡 Functional | Bounded 1280 px marked frames, active 4× Retina `zoom_region` crops with 3-level point-AX hit chains, and 16×16 target-crop luma checks |
| Interruption and takeover | 50% | 🟡 Partial | Stale work is rejected in replays. Hardware timing remains open |
| Agent planning | 70% | 🟢 Functional | Unified `runDesktopTurn` Pi ReAct loop across workspace tools, attached-window primitives, active Retina `zoom_region`, cross-resource corrections and late `Stop` |
| Recovery and replanning | 70% | 🟢 Functional | Value-invariant `±2 pt` target verification, structural AX-tree quiescence settle, `StreamGuard` SSE sequence/offset deduplication + mid-stream `batch` step validation, offline `ObservationTracker` stagnation/new-layer decider, mid-batch modal interruption pause, mid-inference modal/layer `replan_watch`, 3-strike consecutive failure circuit breaker, single malformed-tool-call retry, and write-ahead file receipts |
| Browser navigation | 40% | 🟠 Early | Normal-profile Mac Chrome search and cold-launch navigation (`open_app` → attached-window steps); physical qualification open |
| Cross-platform parity | 60% | 🟡 Partial | Shared core + Windows UIA (`Hyperlink`/`InvokePattern` + windowless web/omnibox `Edit`/`ComboBox` discovery without Win32 `EDIT` buffer exposure), `SendInput` (`PressKey`/`TypeText`/`Click`/`RightClick`/`Drag`), Explorer, PrintWindow, Word & Notepad drivers built; Windows device testing open |
| Desktop manipulation | 65% | 🟡 Functional | Resize, tabs, scroll, buttons/links/menus, AX-first + `kCGSessionEventTap` Unicode typing (`Backspace`/`Delete`, dialog/sheet scopes, dirty-title tolerance), macOS Background Actuation Mode (`AX` + `CGEventPostToPid`), pipelined `batch` steps, 1–32-file moves, and arbitrary-app document/note workflows; physical qualification open |
| Continuous voice and vision | 25% | 🔴 Experimental | Local SCStream/WGC change signals and Gemini Live guide; moving-target trials open |
| Conversation and task memory | 40% | 🟠 Early | Session turns, owner-only scoped per-app instructions (`app-notes.json`), verified draft continuation, numbered choices and OS vault receipts |
| Distribution | 20% | 🔴 Early | Gated release scripts, OS credential store and offline worker; signing and clean-machine trials open |
| Spoken dialogue | 35% | 🟠 Early | Native macOS `AVSpeechSynthesizer` TTS + WebSpeech fallback, hardware VAD barge-in cutoff, and Hold-to-Talk (`⌘⇧Space`); `<150 ms` barge-in timing open |
| Official OSWorld evaluation | 0% | ⚪ Pending | No official run or score yet |

## Why Open Source Skydive?

- **Make it your own.** Inspect how the [controller](crates/controller/src/lib.rs) decides whether an action can run, build the app yourself, or adapt the [model integrations](docs/model-selection.md). The code is available under [Apache 2.0](LICENSE).
- **Keep your work in view.** A small symbol at the top of the desktop opens one field. Type a request or, on a supported Mac, tap the microphone. The microphone and screen capture are off at startup.
- **Connect a model.** Type “open browser”. Skydive resolves the installed browser and opens it directly. Practice and Stop work offline.
- **Stay in control.** Stop runs on your computer, even while a model is thinking. If an action has already reached the app, Skydive checks what happened before it lets another change through.
- **See what changed.** In a [TextEdit trial](docs/benchmarks.md#finder-and-textedit), the window grew from 656 to 736 points. Undo brought it back to 656. The text stayed untouched.

![Proposed interaction from the idle symbol through asking, listening and checking a Pages document](docs/assets/compact-session.svg)

*Interaction design for the compact desktop control. The final panel illustrates Pages verification. Spoken acceptance remains open.*

## Try it

**Give one goal, then watch the steps.** Try a request that includes two independent outcomes, such as opening a blank document and drafting a short message. Check **Activity** for the agent’s proposed steps. When a change is verified, Pi returns the evidence to the model to decide what remains. New access still requires review. [How the agent works and its current limits](docs/agent-loop.md) · [Development tests](docs/benchmarks.md#developer-preview-073-dev10)

**Search a public site on Mac.** With Chrome in Applications, say or type “search sport in youtube”. Recheck Global stop after allowing Accessibility. Review Input Monitoring only if needed. Your request authorizes this one public search. Skydive shows the site and terms and starts immediately. The agent chooses each action in a separate signed-out Chrome window. It receives the latest control state and verified steps. Leave the keyboard and pointer idle until the result appears. Use either to interrupt. Skydive checks the submitted query and visible results locally. Your existing tabs stay untouched. A site with no recognizable search form or a consent prompt may require you to take over. [What we tested](docs/benchmarks.md#developer-preview-073-dev14)

**Direct a presentation by typing.** In the separate [presentation benchmark](benchmarks/presentation/README.md), run `npm run demo:present` with the configured Kie planner, or use the [Mac launcher](scripts/try-presentations.command). Load the synthetic brief, submit, press Escape after slide two, then try “Make the title bigger”, “A little smaller” and “Continue”. Review the result and export an editable PowerPoint file. Requests use paid text inference. The [Keynote experiment](benchmarks/presentation/README.md#keynote-experiment) runs separately against a disposable local copy. [Results and limitations](docs/benchmarks.md#continuous-presentation-work)

**Test in your current login.** `npm run bench:workspace` runs local file tests in a fresh temporary workspace. Use `-- --manual` for disposable drafts, a Review folder and two synthetic pages. The runner checks identities and contents before cleaning up. [Run the workspace checks](docs/desktop-preview.md#testing-in-your-current-login)

**[Test the new desktop features](docs/desktop-preview.md).** In Settings, opt into local spoken replies and microphone interruption. Under **…**, review a browser excerpt, load a saved request or move a disposable file with native confirmation and Undo. On Mac, `npm run dev:mac` rebuilds and reopens the same signed app, **Skydive Preview**. [One-time setup](docs/desktop-preview.md#try-it-on-a-mac). [Test evidence and open gates](docs/benchmarks.md#desktop-implementation-trials).

**Routine actions run automatically.** A direct request can launch an installed app, compose attached-window actions (`open_app` → `window_action`), navigate to a named public site, create an unsaved blank document or run supported operations in a selected window without intermediate approval popups. It can keep scrolling in the same direction after checking that the last step moved the same scroll bar. Ask for a guide to keep it read-only. You still choose missing file locations, review OS permission blockers and decide whether to accept a smaller fallback. Sending mail, deleting files and overwriting originals remain unavailable.

**Connect first.** The default development profile uses Kie Responses with `gpt-6-sol`. Debug builds read an ignored `.env.local` at the checkout root with `SKY_LLM_PROTOCOL=responses`, `SKY_LLM_BASE`, `SKY_LLM_MODEL` and `SKY_LLM_KEY`. An explicit process profile takes precedence as a unit. Other builds can use **Settings** or environment variables. [Model setup](docs/models.md#responses-planner).

Submitting a typed task sends the request, local calendar date, recent turns, installed app names, default browser and selected context to the configured model. The model can receive capability status and verified outcomes on further calls. Hosted work may incur charges for each call. Check the sharing line before sending. A missing model leaves the draft in place.

**Return to your window.** Focus a disposable window, reopen the symbol and ask for a resize. Skydive checks the original target before and after hiding the composer. A changed title requires a fresh selection. [Evidence](docs/benchmarks.md#selected-window-return)

**Try a multi-step request.** Ask “Open my browser and find yesterday’s sales report.” If Skydive verifies one focused window, check its title and choose **Continue with labels** for guidance or **Stop here**. The next turn can point to an exposed report link. You still navigate the page. [Evidence](docs/benchmarks.md#verified-launch-continuation)

**Continue with actions.** For a request like “Open my editor and widen its window”, choose **Run window steps** after launch if offered. This lets Skydive return to the verified window and use supported controls. It checks each change before asking the model for the next step. Any final focused text edit needs separate review. [Limits and checks](docs/benchmarks.md#developer-preview-073-dev6)

**Try the [synthetic sales report](benchmarks/sales-report/report.jpg).** Attach the image, ask for a summary and check the numbers. Name the document and choose **Review as Word draft**. Check the text before choosing **Save document** and a folder. Creating a draft uses the answer already on screen. [Evidence](docs/benchmarks.md#visual-report-to-word)

**Ask for yesterday’s report.** The planner gets the local date and the previous calendar date for a task. An approved launch follow-up keeps those dates even if midnight passes. Specify a different reporting timezone when needed. [Evidence](docs/benchmarks.md#relative-report-dates)

**Images are read-only.** For screenshots the model can answer, clarify or point. It receives no file or window action tools. Making a Word draft is a separate local choice. [Evidence](docs/benchmarks.md#read-only-vision-planning)

**Compare releases.** Run `npm run bench:release` to gather offline tests into versioned Markdown and JSON. Add `-- --baseline path/to/report.json` to check for lost coverage. [Profiles and CI artifacts](benchmarks/release/README.md). [Evidence](docs/benchmarks.md#version-benchmark-reports)

**Run the [Chrome benchmark](benchmarks/release/README.md).** With Chrome installed, use `npm run bench:release -- --browser`. The isolated archive reorders its links after planning. The test must reject the stale proposal, reobserve and open the right report exactly once. [Evidence](docs/benchmarks.md#isolated-browser-recovery)

**When a page changes during planning**, the launch follow-up can refresh its guide once. It discards the old target before asking the model again. A different window or title stops the request. [Evidence](docs/benchmarks.md#bounded-guide-recovery)

**Try two steps in Reports on Mac.** Select the sample window and ask “Make this window wider, then select the Blue Report row.” After verifying the resize, Skydive checks the updated rows and continues. Press Escape to interrupt. Each window change has a visible preview. [Evidence](docs/benchmarks.md#automatic-routine-actions)

**Correct the target locally.** When Skydive offers numbered controls, choose one to highlight it. Skydive checks the current window again without another model call. A separate request such as “Select it” is required to change the selection. If the original window is still eligible, a typed follow-up can return there automatically. [Tests and limits](docs/benchmarks.md#continuing-an-edit-or-a-guide)

**Revise a heading.** In a disposable plain-text field, ask “Put Weekly Review at the top, followed by a newline.” Review the edit. Then ask “Change just the heading you added to Budget Review. Keep the newline.” Skydive can check its previous insertion locally, even if the same words occur elsewhere. [Editor experiment](docs/desktop-preview.md#editor-experiment)

**Change windows without starting over.** With Finder selected and one disposable TextEdit window open, type “Make the TextEdit window wider”. Check the app and title before choosing **Use this window**. Skydive previews focus and checks the result before a separate resize preview. Type “Undo” to restore the width. This [developer preview](docs/local-assist.md#resize-a-named-window) passed [typed simulations](docs/benchmarks.md#typed-core-and-window-handoff). Device qualification remains open.

**Interrupt or steer the assistant.** Edit a pending request to replace it, or press Escape to stop. If the first change has already been verified, stopping leaves it in place. [Run the interaction tests](benchmarks/interaction/README.md) with `npm run test:interaction`. [Evidence](docs/benchmarks.md#human-interaction-replays)

**Draft a message.** Ask “Write an email to Taylor confirming Wednesday’s meeting.” Edit the result directly and use **Select draft** to copy it before starting another request. Your edits stay local. You can review the original text in an already running Mail or classic Outlook client. The client may sync unsent drafts. Skydive has no send operation. [Evidence](docs/benchmarks.md#drafting-and-critical-boundaries)

**Use the window you came from.** Focus an app and open the symbol. Choose **Use labels from** the named window to select it locally, then submit your request. **Remove window** clears the selection. The shortcut expires after 30 seconds and requires a uniquely identified window and existing access. [Evidence](docs/benchmarks.md#previous-window-selection)

**Test the Mac editor observer.** Run `npm run bench:b10:observe` with Accessibility already available. A temporary sample app takes focus for six trials. The observer checks for a new empty text area and rejects changes such as replacing the original window. Typed cold and warm Pages development checks passed on one Mac. Spoken qualification remains open. [Evidence](docs/benchmarks.md#mac-editor-transitions)

**Change your mind while Skydive is thinking.** In a voice build, click the microphone during a pending text or speech plan. Wait for **Listening**, then say the full replacement request, such as “Select Green Report instead.” The earlier answer can no longer start an action. A step already performed stays in place. [Evidence](docs/benchmarks.md#interrupt-planning-by-voice)

**Start from speech in your current app.** Enable **Review speech before sending** in Settings. With no window selected, focus the sample Reports window and start local voice. Say “Select Green Report.” When the transcript appears, check the window title and choose **Plan in Reports**. This shares the named window context and starts a fresh conversation for that window. [Evidence](docs/benchmarks.md#spoken-planning-in-the-previous-window)

**Follow a report through a reorder on Mac.** In a window task with row labels, a guide can follow the same report when its position changes. Run `npm run bench:m1:tracking` for a read-only check in a temporary Reports window. The test needs existing Accessibility access. [Evidence](docs/benchmarks.md#tracking-a-reordered-report)

**Switch from speech to typing.** With speech review enabled in the Reports sample, use **Plan in Reports** for “Find the second report” and then “Wait, the blue one.” Once the guide is correct, type “Select it.” The host checks that the model chose the same report in the current list before it can start a selection. [Evidence](docs/benchmarks.md#following-a-corrected-guide)

**Try a conditional task on Mac.** In the paired Reports sample, ask “First check whether Comfortable view is selected. Only if it is, check Show details and turn it on if it is off. Otherwise leave everything unchanged.” Watch which controls the agent checks. A supported change proceeds after the interruptible preview. [Three model trials with synthetic controls](docs/benchmarks.md#conditional-control-planning) cover both no-change outcomes. A live desktop trial remains open.

**Try a spoken request.** With a model connected, tap the mic and speak as soon as **Listening** appears. Say “How do I open the browser?” for an answer. Tap the mic again and say “Open the browser.” for a launch. Pause briefly at the end of each request. The agent decides how to respond. [Voice tests and recovery](docs/offline-voice.md)

**Check the microphone.** On Mac, the main microphone shows **Listening** once an audio block arrives. Use **Mute** or **Stop** to end capture. Collapsing the composer keeps an active session running. If you see **Listening ended**, click the symbol for [the reason and recovery steps](docs/offline-voice.md#when-listening-ends-early).

**Try a spoken task.** In a voice build, click the microphone and wait for **Listening**. Say “Create a document titled Meeting Notes with text Review the July metrics.” Pause briefly. Review the proposed content, then choose **Save document** and a folder. Whisper Base runs on this device without a key. [See the offline test and its limits](docs/benchmarks.md#offline-voice-replay).

**What the mic shares.** Each fresh request sends the final words, local date, platform, installed app names and default browser to the configured model. Listening ends when planning starts. Audio, images, window contents and prior turns stay local. Routine actions can run immediately. For a narrower text-only answer or a specific window grant, enable **Review speech before sending** in Settings before starting the mic. [Privacy details](SECURITY.md)

**Developer preview · 0.7.3-dev.14** · [Build instructions](#build-from-source) · [Step-by-step guide](docs/local-assist.md)

1. Click the symbol and type `Replace "Draft" with "Final" in my presentation`. Choose a saved .pptx. Check the match and slide counts, then choose **Save a copy** and a folder. The original stays untouched. [See what the Mac test changed](docs/benchmarks.md#local-document-copies).
2. Try `Create a document titled "Meeting notes" with text "Review the July metrics."` Choose a folder for the editable .docx. You can also type `Create a blank Word document`. [Supported requests and limits](docs/document-copies.md).
3. On a Mac with Pages installed, type `open a new doc in pages`. In a disposable profile, check for [one unsaved blank](docs/desktop-preview.md#editor-experiment). If access is missing, review the named macOS permissions and choose **Recheck and create**. Skydive keeps the original request. **Open Pages only** is a separate choice. [Permission checks](docs/local-assist.md#document-access-on-mac) · Physical acceptance remains open.
4. In a disposable, resizable window, try “make it wider”. Move the pointer during preview to interrupt. Try “undo resize” in the same window.

For a permission-free walkthrough, open **… → Help & examples → Practice**. On Mac, **Try a task** opens the separate Reports sample. To end a task, choose **Stop** or press Escape twice when global monitoring is available. Muting ends microphone capture. Collapsing the field only hides it.

**Get visual guidance when labels are missing.** Select a window and type or speak your request. Review the image-sharing card if it appears. On a sparse window, Skydive can offer a read-only image before the first planner call. You can continue with labels alone. The app scales images to a maximum long edge of 1280 pixels. A live estimate checks the marked area again after inference and expires after 20 seconds or sooner if its window or target changes. Uploaded screenshots stay on the preview. [Sharing details](SECURITY.md)

**Organize local files.** Ask “Move my screenshots into Review.” Choose 1–32 files and the destination folder, then confirm the exact paths. Ask “Undo” in a separate turn and review the reverse move. [Recovery and limits](docs/desktop-preview.md#moving-files)

**Test using text.** `npm run bench:core:typed` exercises Pi and the native planner on 25 tasks with synthetic Mac and Windows contexts. Add `-- --suite combined` for corrections and negative cases. The [offline diagnostic](benchmarks/core/README.md#typed-diagnostics) has no device authority. Run `npm run test:interaction` for the actual composer with a simulated native host.

**Test the live conversation.** On Mac, `npm run bench:m1:live` prepares six synthetic Finder reports and walks through cold and warm Pages creation, a spoken correction after reordering, physical takeover and TextEdit Undo. The microphone starts only when you choose it. [Test instructions](docs/desktop-preview.md#spoken-and-physical-checks) · [Timing results and open gates](docs/benchmarks.md#mac-window-timing-and-m1-regressions)

**Check a result before saving it.** Select a sample page with two monthly totals. Type “How did shipments change in units and percent?” and choose **… → Preview page text**. Check the excerpt, then choose **Share excerpt once**. Expand the quotes and compare the figures with the local calculations. Review the answer separately to create a Word draft, open an unsaved note or prepare an unaddressed email. [Try the typed workflows](benchmarks/core/README.md#typed-workflows). The excerpt may omit content and the model can choose the wrong figures.

**Follow a guide.** With a semantic guide, **Follow steps** can refresh the mark after a tap or keyboard activation in a window or its verified child surface. [Limits and evidence](docs/benchmarks.md#core-desktop-trials)

### What runs on each platform?

| In this preview | macOS | Windows |
|---|---|---|
| Enter a request | Type or try experimental on-device speech. Hover for the microphone or use ⌘⇧Space when available. | Type or click the microphone with the bundled model. Ctrl+Alt+Space opens the field or stops active work when available. |
| Work with files | Create a .docx or replace literal text in a new .docx or .pptx copy. Native Mac picker tested. | Same file operations. Native Windows picker needs a device test. |
| Launch by exact name | Checks the frontmost app bundle and a visible window. | Checks a new or focused window against the process name. Ambiguous results need review. |
| Change a window | Resize and undo. Select supported Finder and Reports rows. Experimental native button/link/menu press, checkbox/radio/tab/disclosure actuation, keyboard shortcuts, Unicode typing, normalized click/right-click/drag and vertical scrolling across standard app windows. | Experimental resize and undo on [eligible windows](docs/local-assist.md#windows-resize). Experimental [File Explorer selection](docs/local-assist.md#windows-file-explorer), UIA button/hyperlink/menu `InvokePattern` press, tab/scroll drivers and Per-Monitor V2 `SendInput` keyboard/Unicode/click/right-click/drag drivers built; Windows device testing open. |
| Review a focused field edit | Compatible AX controls, including a Chrome textarea tested with synthetic content. Pages and TextEdit add document checks. | Compatible UI Automation Edit and Document controls. Word and Notepad add document checks. Windows application coverage needs device testing. |
| Get guidance | Accessibility controls, attached images and selected-window snapshots on macOS 14+. Experimental Gemini Live guidance. | UI Automation labels and attached images. Single-window capture and static document text are experimental and still need device testing. |

**Before sharing anything**, review the destination in **… → Settings**. Typed planning includes the selected context, recent turns, app catalog and any attached image. **Voice & screen sharing** sends microphone audio and selected-window images to the approved service for read-only guidance. No service credentials are included. The [voice model and licenses](docs/whisper-license.txt) accompany voice builds. [Privacy and security](SECURITY.md)

## How it works

![Open Source Skydive five-boundary architecture](docs/assets/architecture.svg)

*Five module boundaries and local human-priority preemption across macOS and Windows. Models only propose; the `no_std` Rust permit kernel authorizes single-use `ActionPermit<Op>` tokens, and drivers verify fresh OS readback before settling a step.*

Contributors can check the [five module boundaries](docs/architecture.md#five-module-boundaries) before adding a tool, driver, provider or voice adapter. Run `npm run check:contract` to check direct dependencies and desktop command permissions. [Boundary checks](docs/benchmarks.md#module-boundary-checks) · [Permit policy](docs/benchmarks.md#typed-permit-policy) · [Tool registration](docs/benchmarks.md#scoped-tool-registration)

**Pi Agent Core** runs a conversation across observations, tool calls, approval and verified results. The model receives the goal and current capabilities. The host validates the proposal, checks permissions and target identity, and verifies each effect. A stale observation or uncertain change stops dependent work. See the [execution audit](docs/agent-loop.md) and [test evidence](docs/benchmarks.md#developer-preview-073-dev10).

Pi narrows the model’s choices to the current task. **Share text only** offers an answer. A screenshot allows read-only guidance. After a control read, the model can finish, inspect further within the grant or propose a supported change to the last checked target. [Evidence](docs/benchmarks.md#pi-decision-catalog)

**When a results page changes**, Pi asks the host to check the guide against the same window and can try once with the new controls. A second change, a lost target or Stop ends that request. [Evidence](docs/benchmarks.md#pi-launch-recovery)

**Try the agent benchmark.** Run `npm run bench:pi` with a graphical desktop. The bundled Pi worker exercises the Responses adapter with sample data and a local server. The first hosted run passed two of six cases. A separate correction and selection diagnostic passed both cases. [Evidence](docs/benchmarks.md#pi-provider-benchmark)

The main planner streams Responses and Chat Completions tool calls. A read-only preview can appear while the host waits for verified completion. Run `npm run bench:pi:tools` for both local transports. The streaming comparison path also accepts Kie heartbeats. A keepalive alone cannot trigger an action. [Evidence](docs/benchmarks.md#kie-heartbeat-comparison)

In isolated Chrome, Skydive can fill a local filter, scroll to results, open an observed link and read the verified destination. The developer trial uses sample data in a disposable profile. On macOS with a signed preview (`npm run dev:mac`), `npm run check:chrome-ax:mac` exercises cooperative composer focus handoff, Chromium accessibility activation, header search discovery on a 220-card SPA, session-tap typing and verified results in an isolated non-headless Google Chrome window without touching personal profiles. [Evidence](docs/benchmarks.md#isolated-browser-primitives)

**Try the browser-to-Word demo.** Run `npm run demo:report -- --show` with Chrome. Watch Pi filter a sample archive, scroll, open the requested report and write a checked Word file. This local replay uses scripted model responses. The separate live Terra run completed in 96 seconds. [Evidence](docs/benchmarks.md#pi-chrome-to-word)

A direct launch request can run immediately. When opening an app would complete only part of a task, Skydive now offers **Open** or **Cancel** before launch. The original Pi conversation can resume in the verified window. Review the named window before sharing its labels. The follow-up can point something out, ask a question or answer. [Evidence](docs/benchmarks.md#pi-across-an-app-launch)

On Windows, an indirect default-browser name can now resolve through the HTTPS registration if one matching browser is installed. This is covered by synthetic tests. [Evidence](docs/benchmarks.md#windows-browser-registration)

**Fewer interruptions during a conversation.** With optional speech review enabled and a window already selected, review the transcript and choose **Plan here until Stop**. Later final speech can use that same window while the composer is open. Press **End voice sharing** to revoke it. [Evidence](docs/benchmarks.md#voice-permission-for-one-window)

This earlier Reports trial illustrates the target checks. The current build asks a model to interpret each request.

~~~mermaid
sequenceDiagram
    actor You
    participant S as Skydive on your Mac
    participant R as Reports
    rect rgba(51, 153, 210, 0.10)
        You->>S: Wait, the blue one
        S->>R: Read the current rows
        R-->>S: One match for Blue Report
        S-->>You: Highlight Blue Report
    end
    rect rgba(18, 161, 119, 0.12)
        You->>S: Select it
        S->>R: Recheck the window and row
        S->>R: Select Blue Report once
        S->>R: Read the selection
        R-->>S: Blue Report is selected
        S-->>You: Selection verified
    end
~~~

If the target changes or you press Stop before dispatch, Skydive cancels the pending action. Once the app has received it, Stop can’t take it back. If the result is unclear, Skydive pauses for inspection. Retrying a toggle, for example, could reverse the first press.

### Why these technical choices?

| Choice | What it buys you |
|---|---|
| [Rust host and Tauri UI](docs/architecture.md) | A native AppKit or Win32 symbol can sit above your work without taking focus. The host limits what each window can request. The overlay can draw a mark without gaining permission to launch an app. |
| [Native app controls](crates/computer-use/src/driver.rs) | macOS Accessibility and Windows UI Automation expose names and roles. Skydive can look up a control after it moves. In Finder it also checks [local file identity](docs/benchmarks.md#finder-file-identity) before selecting a row. |
| [Single-use action permits](crates/controller/src/lib.rs) | Each supported change needs a fresh target and one permit. The driver checks for cancellation at the last moment. A separate observation determines whether the change worked. |
| [Bounded audio and video](crates/realtime-session/src/lib.rs) | The session keeps a short audio queue and the newest frame. Slow connections can skip old frames. Live sends at most one selected-window image per second. |
| [Model adapters](docs/model-selection.md) | Chat Completions and OpenAI Responses, including Kie, can propose a plan. The host validates it. A provider cannot issue a permit or post desktop input. |

**Why check again just before acting?** In [128 simulated interruptions](docs/benchmarks.md#assist-replay), a new voice signal arrived after a permit had been issued. With the final check, **0 of 128** stale actions ran. With that check removed in the simulator, **128 of 128** ran. Real microphone and physical takeover timing still need device trials. An [early Mac run](docs/benchmarks.md#native-assist-trial) failed because an extra resize occurred during a late Stop attempt.

## Build from source

Install [Tauri’s platform prerequisites](https://v2.tauri.app/start/prerequisites/) and stable Rust. On Mac use Xcode with the macOS 14.2+ SDK. Whisper compilation needs CMake, LLVM with libclang and the platform C++ toolchain. The [voice components](docs/offline-voice.md) build and test separately from the desktop. The voice build commands use Node.js 22.19+ and curl to download and verify the pinned model once. The app never downloads weights at launch.

~~~sh
git clone https://github.com/PansaLegrand/open-source-skydive.git
cd open-source-skydive
~~~

**macOS** — Set up a local signing identity once per Mac. Subsequent builds keep the same certificate and app location. See [local signing](docs/desktop-preview.md#try-it-on-a-mac) to use an existing Apple identity.

~~~sh
npm run setup:preview:mac
npm run voice:setup
npm run dev:mac
~~~

**Windows** — Run from the repository root.

~~~sh
npm.cmd run build:voice:windows
.\apps\desktop\src-tauri\target\debug\open-source-skydive.exe
~~~

Keep `ggml-base.bin` and `whisper-license.txt` beside the Windows executable. [Voice setup and verification](docs/offline-voice.md) covers test builds, the Apple option and the separate hosted guide.

[CI test builds](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) are retained for seven days. Developer builds lack release signing and notarization.

<details>
<summary>Run the tests and reproduce the interruption and Pages checks</summary>

Use Node.js 22.19+ for the test tools. CI uses Node 24.

~~~sh
npm ci --ignore-scripts
npm test
npm run bench:replay
npm run bench:b10
cargo test --locked
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
~~~

The document tests require Python 3.9 or later on PATH. The desktop app itself does not use Python. Run `npm run bench:documents` to reproduce the package verification and WebView tests.

The [real desktop scorecard](benchmarks/core/README.md) tracks 25 tasks across both platforms. Run `npm run bench:observe -- --provider kie.ai` for the next assigned physical trial. [Core milestones A–D](ROADMAP.md#core-milestones-ad) remain open.

The [Pages check](docs/benchmarks.md#b10-document-request) includes the desktop smoke test, a simulated task runner and an independent document checker. The [Mac diagnostic](docs/first-task.md#read-only-mac-inventory) counts accessible controls in a disposable editor without invoking them. The [Windows resize trial](docs/benchmarks.md#05-build-checks) ran on a hosted desktop. See the [engineering charter](AGENT.md) for the full pre-commit checks.

</details>

## What we’re building next

For the [Pages acceptance test](docs/first-task.md), Skydive must leave exactly one new, blank, editable document and preserve all existing work.

The [first release](ROADMAP.md#m1--one-spoken-task-across-a-real-desktop) also requires a spoken correction in Finder, a reversible change in TextEdit, and proof that a person can interrupt and take over. So far [Finder and TextEdit have been tested separately with typed commands](docs/benchmarks.md#finder-and-textedit).

[Supervised billing](docs/company-billing.md) is a future test using synthetic data only. Keep real certificates, payment screens and credentials out of this preview.

**Explore the project** · [Engineering charter](AGENT.md) · [Product design](docs/product.md) · [Architecture](docs/architecture.md) · [Models and voice](docs/models.md) · [Memory and permissions](docs/memory-and-trust.md) · [Research](docs/skydive-research.md) · [OSWorld evaluation plan](docs/osworld-and-modularity.md) · [Contributing](CONTRIBUTING.md)

Open Source Skydive is developed independently of OpenAI and contains no proprietary OpenAI implementation. Original code is licensed under [Apache 2.0](LICENSE).

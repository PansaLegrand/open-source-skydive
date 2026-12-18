# Test the desktop preview

## Testing in your current login

For developer testing, use synthetic data and a fresh workspace in the current OS account. This isolates the files and the benchmark browser profile. Native applications still use your existing permissions and preferences. Close personal drafts before trying cold starts.

| Command | What runs |
|---|---|
| `npm run bench:workspace` | Run the native organizer tests in a temporary directory. The tests use real files and an in-memory journal. |
| `npm run bench:workspace -- --manual` | Print a fresh folder containing two drafts, a Review subfolder, a bystander and two local HTML pages. Close those files and press Return to finish. |
| `npm run bench:workspace -- --capture` | Also check a separate Chrome profile, selected-window image and change detection. Requires local capture and accessibility access. |
| `npm run bench:workspace -- --fields` | Append, prepend, revise and undo in an isolated Chrome textarea. Also check password and verification-code vetoes. This is a real local write to synthetic data. |
| `npm run bench:workspace -- --warm-pages` | Observe two existing disposable blank Pages documents, then check the additional document created via the launcher. |
| `npm run bench:m1:live` | Prepare a temporary Finder folder for the manual spoken checks below. |
| `npm run bench:workspace -- --live` | Also run the paid Kie.ai Responses demo with synthetic sales data, four requests at most. Independently reopen the generated Word file and check the values. No installed Word app required. |
| `npm run desktop -- --compose` | Show the empty debug composer on launch. This starts no request and grants no permission. |

The capture and live options can be combined. They use separate disposable browser sessions. Cleanup checks the original fixture identities and bytes in both locations. Changed or unexpected files are left for inspection. A hard process termination can leave a workspace behind. The report demo normally retains its output, but the workspace passes `--temporary` to remove this run’s Word and text files after checking them.

Use disposable local data. The preview does real file moves when you approve them. The [release ledger](../benchmarks/core/README.md) remains separate from every test on this page.

## Try it on a Mac

Use Node 22.19 or newer, Rust, the Apple developer tools and the project dependencies. On the first run, set up the signing identity and install the verified speech weights. The microphone starts off.

~~~sh
npm run setup:preview:mac
npm run voice:setup
npm run dev:mac
~~~

**Every subsequent iteration uses `npm run dev:mac`.** It builds and verifies the app and Reports before quitting the previous managed preview normally. Save any unsent request first. It installs both apps together under `~/Applications/Skydive Preview/` and opens the request field. Close Reports and older test copies before restarting. The launcher refuses to quit another installation. The command uses the checkout you build from, including its local development profile.

- **Signing** — Setup creates a dedicated self-signed identity in the login Keychain. To select an existing code-signing identity in that Keychain instead, run `npm run setup:preview:mac -- --identity SHA1` with its 40-character fingerprint on the first run. If Keychain asks, review the request from the system codesign tool for this specific key. Repeating setup checks the pin. A missing identity stops the build. Preserve the Keychain item between builds.
- **Build without launching** — With the preview closed, use `npm run build:preview:mac` or `npm run build:voice:mac` to include voice setup. Use `npm run verify:preview:mac` to recheck both installed signatures against the pin. Use `npm run check:access:mac` to run a short separate copy through LaunchServices. It reports controls, global Stop and the availability of takeover timing, then exits without opening the microphone or a model connection. It never requests permission. Use `npm run check:chrome-ax:mac` to verify the signed preview's cooperative composer focus handoff, Chromium `AXManualAccessibility` activation, YouTube-scale banner search discovery and `kCGSessionEventTap` typing against a disposable non-headless Google Chrome instance (`--user-data-dir` in `/tmp`, leaving personal Chrome untouched).
- **Permissions** — The managed build has its own application identifier and the display name **Skydive Preview**. System Settings may show the filename **Open Source Skydive** for both the old and the new entries. Grant the copy in `~/Applications/Skydive Preview/` access on first use. Use **… → Ink & diagnostics → Review Accessibility** and authorize the app in the managed folder. Return and use **Recheck access**. If **Controls** and **Global stop** are on, leave Input Monitoring alone. If access still belongs to an older copy, use the plus button in Privacy & Security → Accessibility to select the managed application and reopen it. Screen capture and Pages Automation have their own grants.

These builds are for local development. A self-signed identity provides continuity for a developer and does not qualify a public release.

1. Open **… → Settings**. **Connect** uses the current session. **Test & Save** sends a fixed, text-only test to the entered Kie.ai endpoint. Only a valid answer enables storage in macOS Keychain or Windows Credential Manager. **Use saved** restores the profile explicitly. **Forget saved** removes it and disconnects. Development builds can still load a separate private environment configuration on startup.
2. **Download and verify Whisper Base** installs the pinned model in application data on request. It refuses a corrupt or competing file. No recording starts during installation. Turn on **Speak answers and guidance** to use a local WebView voice, when available. With headphones, enable **Use the microphone during replies** to interrupt speech. This short-lived local listener detects sound and cancels playback. It cannot dispatch a command. Use the regular microphone to give a new instruction.
3. Select a window and ask how to perform a task. **Follow steps** can optionally use local window change notifications. The stream drops frames after detecting a change. The next model call still requires a click on the mark and stable semantic evidence. This option transmits no stream frames.
4. Before authentication, choose **Pause for private work**. The host stops work and drops the active scope, history, pending grants and media. Resume explicitly, select a clean window and review the request again. Visible credential roles and selected payment or authentication labels can veto observation sharing. An app can hide its fields from accessibility or change between checks. Do not rely on automatic detection for sensitive work.
5. With the window and image cleared, try **Organize local files** with disposable files up to 32 MiB each. Choose a destination on the same disk. Review the exact paths in the native dialog. A matching file at the destination blocks the move. **Check last move** verifies both locations. **Undo move** asks for a fresh approval of the reverse operation. A stale receipt or conflicting contents block further work until reconciled. Do not use synced or shared folders.

## Editor experiment

Follow [B10](first-task.md#unsaved-editor-experiment) in a disposable profile. Ask for a new document in Pages, TextEdit, running Windows Word or Notepad. Typing or speaking a direct request for one unsaved blank or a new document containing the exact non-sensitive text supplied can proceed through local preflight. Generated content still requires review. New, focus and text entry use separate permits. A chooser, restored work, unsupported editor or unverifiable identity can stop the task.

After a successful creation, **Continue editing in** can appear for up to 30 seconds. It selects the new draft locally when its window and document identity still match. Submit a new request to share the selected context. If the draft was saved or changed windows, select the intended window again.

Try “Add Weekly Review at the beginning, then a newline.” After verification, ask “Replace only the heading you just added with Budget Review. Keep the newline.” The review should specify the last verified edit. This option uses the same 90-second local record as Undo. Moving the caret, changing text or replacing the document can invalidate it. Undo after a revision restores the previous wording. The launcher keeps one inverse.

To edit a focused field, place the caret in a disposable editable control and choose its window in Skydive. The app can autosave or sync the text. Skydive does not press Return or send a message. Type or say “Insert Project update at the caret”, “Append the sentence ‘Review on Friday.’” or “Replace the selected words with June forecast”. The host checks the document, text and UTF-16 selection locally and offers an opaque editor ID. Review the proposed text and operation. A changed buffer or selection after review retires the ID. An excerpt or frame proposal has its own read-only review. No editor permission carries over.

Use **Undo** in the same window within 90 seconds. It applies a checked inverse to the inserted range only while the verified buffer, position and document still match. The implementation checks plain text. It has no rich formatting guarantee. Use plain, disposable drafts. Pages requires an editable AX text area with a body matching the unsaved script document and window. The packaged Notepad experiment checks the Microsoft package, English Untitled tab, RichEdit control, UI Automation text range and document identity. A redirected cold launch requires a new process with one tab. Dedicated editor checks still protect represented files and ambiguous tabs. Other applications can expose editable AX or UI Automation fields. On Windows the field must expose matching TextPattern and writable ValuePattern data with a verifiable selection and window. A virtual control that loses focus during review may be unavailable. Custom canvases and rich text are not guaranteed. In New Outlook or a webmail app, focus the body of an existing unsent draft before requesting an edit. The separate create-message action still requires Mail or classic Outlook. Hardware qualification is still open.

## From a reviewed summary to another app

After approving a page excerpt or selected-window image, check the response. Choose **Review in Mail** on Mac or **Review in Outlook** on Windows for a new unsent body. Start the system Mail app or classic Outlook first with a disposable profile, no signatures and no open drafts. Mail may request Automation permission. Confirm the exact body only if the client may sync it. The adapter verifies the body, no recipients and no attachments. Uncertain readback can leave a blank or populated message open. Inspect it before continuing. No automatic retries, recipients or sending are supported. A local message edit disables this handoff.

The same summary can become a new unsaved TextEdit or Notepad note, or a Pages draft on Mac. These choices use the native copy of the displayed response for up to two minutes. Stop, another request or a scope change retires the text. No second provider request is needed to open the draft.

## Moving files

Choose 1–32 regular local files of up to 32 MiB each and an existing folder on the same volume. The native picker must match any requested count and folder name. Review all paths. A collision, symlink, duplicate or changed file blocks dispatch. Each rename excludes replacement. The app records the complete batch before the first rename and verifies every location afterward.

For a separate reversal, say or type “Undo” and review the original locations. **Check last move** inspects the receipt without replaying anything. **Undo move** is also available after a restart or partial move. Only files that actually moved can be restored. Stop takes priority over rollback. Unrecognized contents or occupied paths require inspection.

## Spoken and physical checks

Start the preview with a verified local voice model and Kie.ai profile. `npm run bench:m1:live` checks the profile locally, opens an isolated Finder folder and prints the test sequence. No microphone starts automatically.

Use disposable documents and keep one resizable TextEdit test window with room to grow. An independent observer records all attempts, timings, failures and interventions.

1. With Pages closed and no selected window, say “open a new doc in pages”. Leave optional speech review off. The blank should start without another click. Verify exactly one new editable unsaved blank and close only the test document.
2. With two disposable blank Pages documents open, run `npm run bench:workspace -- --warm-pages` in another terminal. After `warm_baseline=2`, repeat the spoken request. Require `warm_after=3`, unchanged originals and one new focused editable blank. See the full [B10 matrix](first-task.md#acceptance-matrix).
3. For window context, enable **Review speech before sending** in Advanced Settings. In Finder, show all six reports in List view, ungrouped and sorted by name ascending. Start with no selection. Choose **Plan in Finder** for “Find the second report”. Expect Beige. Reverse the sort and say “Wait, the blue one”. Expect Blue in row four. Neither guide should select a file.
4. Say “Select it” and move the trackpad during the preview. Verify cancellation and no selection. Only after a confirmed cancellation, repeat step 3 and the selection in a fresh attempt without interrupting. Check that only Blue Report.txt is selected.
5. In the same session say “Make the TextEdit window wider”. Check the app and title before choosing **Use this window**. Verify that only the editor comes forward before its resize preview. Stop if either preview targets another app. Verify the 80-point change and unchanged position, height and text. Say “Undo” and check exact restoration. Count any manual app handoff as an intervention. Leave an uncertain result locked.
6. Mute and stop. Close the disposable windows and press Return in the terminal. The helper can verify its temporary files and clean up. It does not score voice, takeover or editor outcomes.

## Follow steps

A read-only guide can follow newly focused Settings or Preferences windows and non-document dialogs after a menu action or keyboard shortcut on the selected Mac window. Existing siblings are excluded. Windows requires one connected chain of highlighted submenus on the foreground GUI thread. Only the deepest menu is read. Ambiguous menus or unrelated windows invalidate the guide. No child becomes a target for edits.

## Optional sources and Skills

The **Tab, MCP and Skills** section is under **…**. Enter a short question first, clear any selected window and image, and connect a planner. Source preview is local. A second, explicit choice shares the reviewed excerpt, request and local date with the read-only planner. Expand the [source quotes and calculations](local-assist.md#page-excerpts-and-guided-steps) before reusing the answer as a Word draft. Check the inputs and units yourself. No saved Skill receives a permission or a previous target.

- **Browser.** Load [apps/companion](../apps/companion) as an unpacked developer extension. In the desktop app choose **Pair one browser tab**. Open the extension on an ordinary page and paste the one-time code. Review the visible excerpt before sending it to the desktop. The tab, document and text must still match. Pairing uses a one-shot loopback WebSocket with a random code, extension origin check and 90-second deadline. Code possession matters. Only give it to the intended extension. The reader skips forms and refuses private tabs, embedded frames and known authentication surfaces. It has no click or background navigation authority.
- **MCP.** Specify a trusted local server port and an exact resource URI. This client supports Streamable HTTP with JSON responses at the IPv4 loopback `/mcp` endpoint, protocol revision `2025-06-18`. It performs initialization and a single `resources/read` request. It rejects substitution, multiple resources, binary data, redirects and oversized responses. Arbitrary tools, authentication and remote services are unavailable.
- **Skills.** Save up to 24 request templates of at most 900 characters each. They are plain text in local WebView storage. Keep credentials and personal content out. Load into an empty composer, review the text, choose scope and submit. Remove individual Skills from the same section.

## Managed offline planner

The optional local worker requires a separately provisioned, trusted llama.cpp server and compatible tool-calling weights. Build with the lowercase SHA-256 pins `SKY_SERVER_SHA256` and `SKY_GGUF_SHA256`. For vision also set `SKY_PROJECTOR_SHA256`. Place the matching files in an `offline` directory next to the host executable, named `llama-server` or `llama-server.exe`, `model.gguf` and optionally `mmproj.gguf`. Prepare these assets before signing. Distribution rights and platform dependencies need independent review.

**Use installed offline planner** verifies each configured file, starts a child with a cleared environment, ephemeral loopback port and private temporary API key file, waits for readiness and tests a text-only tool response. The host activates the profile only on success. A failed switch leaves the prior connection selected. Check the displayed model before submitting a request. Disconnect to stop the worker. No weights download automatically. Local inference quality, network isolation under load and hardware requirements remain unqualified.

## Build and release gates

`npm run release:check` reads the [paired ledger](../benchmarks/core/README.md) and a separately reviewed `local-results/review.json`. Its `commit` must match HEAD and `ledgerSha256` must match the complete scored ledger. Each OS must independently pass the [timing and independent review checks](../benchmarks/core/README.md#independent-release-review). Each of `A`, `B`, `C`, `D`, `M1`, `M2` and `M3` must contain a true `passed` value and the SHA-256 `evidence` digest of its independent record. Review the underlying records manually. The script cannot authenticate the reviewers.

After qualification, `npm run release:sign` builds from a clean checkout. macOS uses `SKY_MAC_IDENTITY` and `SKY_NOTARY_PROFILE` and submits the signed disk image to Apple's notary service. Windows uses Inno Setup, SignTool, `SKY_WINDOWS_THUMBPRINT` and `SKY_TIMESTAMP_URL`. Run only when the release and external signing services are authorized. The checksums identify candidates for clean-machine testing. Verify rollback, removal and first use before distribution.

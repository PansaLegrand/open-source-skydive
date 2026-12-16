# Test the desktop preview

Use disposable local data. The preview does real file moves when you approve them. The [release ledger](../benchmarks/core/README.md) remains separate from every test on this page.

## Try it on a Mac

Run `npm run build:preview:mac` with Node 22.19 or newer, Rust, the Apple developer tools and installed project dependencies. A new directory in `local-results` contains the developer app and its matching Reports fixture. If you ran `npm run voice:setup`, the build stages the verified Whisper model. This ad hoc build has no distribution identity or notarization.

1. Open **… → Settings**. **Connect** uses the current session. **Test & Save** sends a fixed, text-only test to the entered Kie.ai endpoint. Only a valid answer enables storage in macOS Keychain or Windows Credential Manager. **Use saved** restores the profile explicitly. **Forget saved** removes it and disconnects. Development builds can still load a separate private environment configuration on startup.
2. **Download and verify Whisper Base** installs the pinned model in application data on request. It refuses a corrupt or competing file. No recording starts during installation. Turn on **Speak answers and guidance** to use a local WebView voice, when available. With headphones, enable **Use the microphone during replies** to interrupt speech. This short-lived local listener detects sound and cancels playback. It cannot dispatch a command. Use the regular microphone to give a new instruction.
3. Select a window and ask how to perform a task. **Follow steps** can optionally use local window change notifications. The stream drops frames after detecting a change. The next model call still requires a click on the mark and stable semantic evidence. This option transmits no stream frames.
4. Before authentication, choose **Pause for private work**. The host stops work and drops the active scope, history, pending grants and media. Resume explicitly, select a clean window and review the request again. Visible credential roles and selected payment or authentication labels can veto observation sharing. An app can hide its fields from accessibility or change between checks. Do not rely on automatic detection for sensitive work.
5. With the window and image cleared, try **Organize a local file** with a disposable file up to 32 MiB. Choose a destination on the same disk. Review the exact paths in the native dialog. A matching file at the destination blocks the move. **Check last move** verifies both locations. **Undo move** asks for a fresh approval of the reverse operation. A stale receipt or conflicting contents block further work until reconciled. Do not use synced or shared folders.

## Editor experiment

Follow [B10](first-task.md#empty-pages-experiment) in a disposable profile. The default app keeps the smaller launch offer. The development flag enables a distinct native permit for launch or focus, any required New operation and insertion. Only a newly observed empty editor can receive a draft. No keyboard posting or clipboard substitution is involved. The host checks the full resulting text locally.

The Mac experiment targets Pages and TextEdit. TextEdit requires a fresh instance and an accessible standard window. Existing Pages work, restored tabs or a chooser can block creation. On Windows only classic Notepad with an English untitled window and one verified focused Win32 Edit control is eligible. Redirection to another process or a packaged tabbed editor stays unresolved. Word and general form entry remain open.

## Optional sources and Skills

The **Tab, MCP and Skills** section is under **…**. Enter a short question first, clear any selected window and image, and connect a planner. Source preview is local. A second, explicit choice shares the exact reviewed snapshot with the text-only planner. A resulting answer can become a reviewed Word draft. No saved Skill receives a permission or a previous target.

- **Browser.** Load [apps/companion](../apps/companion) as an unpacked developer extension. In the desktop app choose **Pair one browser tab**. Open the extension on an ordinary page and paste the one-time code. Review the visible excerpt before sending it to the desktop. The tab, document and text must still match. Pairing uses a one-shot loopback WebSocket with a random code, extension origin check and 90-second deadline. Code possession matters. Only give it to the intended extension. The reader skips forms and refuses private tabs, embedded frames and known authentication surfaces. It has no click or background navigation authority.
- **MCP.** Specify a trusted local server port and an exact resource URI. This client supports Streamable HTTP with JSON responses at the IPv4 loopback `/mcp` endpoint, protocol revision `2025-06-18`. It performs initialization and a single `resources/read` request. It rejects substitution, multiple resources, binary data, redirects and oversized responses. Arbitrary tools, authentication and remote services are unavailable.
- **Skills.** Save up to 24 request templates of at most 900 characters each. They are plain text in local WebView storage. Keep credentials and personal content out. Load into an empty composer, review the text, choose scope and submit. Remove individual Skills from the same section.

## Managed offline planner

The optional local worker requires a separately provisioned, trusted llama.cpp server and compatible tool-calling weights. Build with the lowercase SHA-256 pins `SKY_SERVER_SHA256` and `SKY_GGUF_SHA256`. For vision also set `SKY_PROJECTOR_SHA256`. Place the matching files in an `offline` directory next to the host executable, named `llama-server` or `llama-server.exe`, `model.gguf` and optionally `mmproj.gguf`. Prepare these assets before signing. Distribution rights and platform dependencies need independent review.

**Use installed offline planner** verifies each configured file, starts a child with a cleared environment, ephemeral loopback port and private temporary API key file, waits for readiness and tests a text-only tool response. The host activates the profile only on success. A failed switch leaves the prior connection selected. Check the displayed model before submitting a request. Disconnect to stop the worker. No weights download automatically. Local inference quality, network isolation under load and hardware requirements remain unqualified.

## Build and release gates

`npm run release:check` reads the [paired ledger](../benchmarks/core/README.md) and a separately reviewed `local-results/review.json`. Its `commit` must match HEAD. Each of `A`, `B`, `C`, `D`, `M1`, `M2` and `M3` must contain a true `passed` value and the SHA-256 `evidence` digest of its independent record. Review the underlying records manually. The script cannot authenticate the reviewers.

After qualification, `npm run release:sign` builds from a clean checkout. macOS uses `SKY_MAC_IDENTITY` and `SKY_NOTARY_PROFILE` and submits the signed disk image to Apple's notary service. Windows uses Inno Setup, SignTool, `SKY_WINDOWS_THUMBPRINT` and `SKY_TIMESTAMP_URL`. Run only when the release and external signing services are authorized. The checksums identify candidates for clean-machine testing. Verify rollback, removal and first use before distribution.

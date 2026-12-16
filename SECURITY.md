# Security and privacy

Open Source Skydive is a developer preview. The native app can launch installed applications. Guide and Live can point or explain. They cannot click, type, edit another app, or approve a transaction. The separate [Local Assist](docs/local-assist.md) mode can change a real Mac window through Accessibility or request a single Windows width change. Selecting a report can trigger previews in its app. Use synthetic files and close sensitive views before testing.

**Try sample** first checks Accessibility and Input Monitoring without requesting them. Each separate request button asks macOS for one permission. Accessibility can let an application control other apps. Input Monitoring permits observation of input across applications. The local sample uses it to detect interruption and double Escape. A person must make the decision in macOS. Practice runs without those grants.

The Mac sample shortcut can open only the companion packaged beside the launcher. The host checks the fixture digest, running code and control identity. Only Show details and the two display modes can receive control presses. Unknown controls, including the synthetic sharing checkbox, remain read-only. A text-only guide can open a bounded review and cannot run it automatically. Keep the development pair in a trusted folder. Ad hoc signing does not authenticate the developer.

The 0.7 desktop symbol opens the local composer. Hovering does not start audio. In voice builds, explicitly clicking the microphone or using the registered Mac voice shortcut starts a bounded on-device session. Local speech never selects a remote service automatically. **Share text only** is a one-time approval for the exact displayed question. It ends local listening. The request contains no audio, image, window metadata or previous conversation and only a text answer is accepted. Stop ends pending work and capture even if the composer is collapsed. A submitted effect may still need verification. Only choose hosted sharing for a trusted service and a disposable window.

Spoken actions require a reviewed proposal. **Plan task with app list** sends the final transcript, platform, installed application names and default browser. Settings can enable this for final speech in the visible composer for one session. Changing connections clears that choice. Audio, unrelated window titles, selected-window labels and history are excluded from spoken task planning.

## What leaves the device

| Feature | Access and transfer |
|---|---|
| Local voice | Verified Whisper weights are cached in process memory. Audio, decoder state and prompts are never reused between speech turns. Interim text is visible on the local symbol and is never sent to a planner. |
| Spoken questions | **Share text only** sends only the explicitly reviewed final transcript. The separate **Guide with labels** option includes the selected app and window title, geometry, cursor position and accessible control labels, roles, IDs, enabled states and positions. These may be sensitive. No audio, field values, screenshot or history is included. The response cannot arm an action. |
| Document copies | The host reads one file chosen in the OS picker and uses a separate folder choice for one new file. It never sends document data to a model. The request, including any text to replace or write, goes to the model. File bytes stay local. Existing Office metadata, links and notes can survive in a copy. OS sync settings still apply to chosen folders. See [limits](docs/document-copies.md). |
| Local launcher | Resolves an installed app name on this machine. The opened app can use its own permissions, accounts and network. Launching requires explicit review. |
| Window selection | The host reads available window metadata and inspects the selected window locally. macOS can query accessibility controls when authorized. Windows Guide can read labels of selected control types through UI Automation and skips edit, document and password controls. A button label can still contain sensitive information. Selection alone does not transmit the view. |
| Typed guidance | Submitting to the configured planner sends the request, platform, installed app names, default browser, recent turn history and any selected-window context. Context can include the title, app, geometry, cursor, element labels and roles. Even a label can contain private text. |
| Image guidance | Preview the attached or captured image before sending. The planner receives the entire submitted image. Attaching a static image clears the selected window. Native capture checks the selected window and process. |
| Window actions | Fixed buttons operate locally. Free text goes to the configured planner. The host validates commands and checks the target and user input before acting. The target app may save its own state. |
| Live Guide | In the packaged macOS build, choose a window, review the disclosure and press **Start sharing**. The configured Gemini Live service receives microphone audio and selected-window images over WSS. Text and visual guidance can appear on screen. There is no synthetic speech playback or desktop actuation. |
| Practice | Uses a separate controller and bundled sample editor. Its optional ink-color preference uses local WebView storage. Uncheck Remember to remove it. |

Use synthetic content for testing. Avoid sensitive documents, passwords and notification previews. A window can change after selection. There is no general-purpose redaction guarantee. Switch away from an app only after ending Live if you want transmission to stop. Losing focus can hide ink while a session continues. Use **End session** or the visible **Stop** control and check the indicator. Global double-Escape depends on native monitoring availability. Stop cannot recall data that has already been sent.

Native macOS capture uses [ScreenCaptureKit snapshots](crates/computer-use/src/macos_capture.swift) on macOS 14 or newer, with permission. The app processes captured frames and microphone samples in memory and does not write a raw media archive. An image file you attach still exists at its original location. The OS, other software or a provider may have different storage and retention behavior. Windows supports window discovery, typed requests and static images. Native capture, Live microphone streaming and row selection are unavailable on Windows in this preview.

## Connections and secrets

Choose only services you trust. The typed planner accepts HTTPS or loopback HTTP. Live uses a separately configured WSS endpoint. The provider configuration contains no bundled credentials. The app reads supported environment variables at startup and removes those named in [main.rs](apps/desktop/src-tauri/src/main.rs) before creating WebViews or launching child applications. This does not scrub the parent shell, unrelated variables or operating system records.

A key entered in **Settings** passes through the local form and JavaScript on its way to the native host. The form resets after submission. The host retains session settings in memory and returns connection status, model name and key presence without returning the key or private root. Changing the planner origin drops the previous key. Use **Clear stored key** or **Disconnect** before handing over a session. Disconnecting the typed planner does not erase separately supplied Live configuration. Quit the app and remove launch-time configuration to clear it for future starts.

Never put credentials in task text, screenshots, shell arguments, source, crash reports or CI logs. Model responses and screen content are untrusted. The host checks typed proposals, limits window scope and rejects image-authorized launches. Keep remote model output out of script execution and permission decisions.

## Isolation and reporting

The [Tauri command manifest](apps/desktop/src-tauri/build.rs), [window capabilities](apps/desktop/src-tauri/capabilities/) and native checks separate launcher, overlay and practice operations. The overlay requests nonactivating, click-through, content-protected display. Verify the actual target, focus and capture behavior on each OS. Window protection alone does not guarantee invisibility to every recorder.

Use GitHub private vulnerability reporting if available. Otherwise contact the maintainer privately. Include the tested commit, OS, permission state and a minimal synthetic reproduction. Remove personal data, credentials, endpoints and session transcripts. Revoke any exposed key at its issuer immediately. See [memory and recovery](docs/memory-and-trust.md) for the remaining design work.

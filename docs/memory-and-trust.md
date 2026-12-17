# Memory, permissions and recovery

## What the preview keeps

| State | Where it lives | When it changes |
|---|---|---|
| Typed conversation | The [native session](../apps/desktop/src-tauri/src/session.rs) retains up to six user/assistant pairs. Each user task and assistant summary is limited to 500 characters. | Recent turns can accompany the next planner request. Changing window scope or applying connection settings clears the history. Stop alone does not erase it. |
| Target | Selected window ID and process, most recent observation and temporary marks in memory | Re-selecting the window refreshes scope. Capturing a window binds the resulting JPEG to the selected scope. Attaching a static image clears window selection. |
| Typed frame | In-memory image preview and, for native window snapshots, the captured JPEG held by the host | The user can inspect it before submitting. Stop clears pending capture and marks. The original image file, if any, is unchanged. |
| Connection | Session settings in the native host; optional explicitly tested profile in macOS Keychain or Windows Credential Manager ([vault.rs](../apps/desktop/src-tauri/src/vault.rs)). Form input briefly transits the launcher WebView during setup. | Blank entries can preserve existing fields. A changed origin drops the prior key. **Forget saved** deletes the stored OS credential entry. Disconnecting a typed connection does not reset a separately launched Live configuration. |
| File move journal | Minimal write-ahead batch receipt (`1–32` paths, file identities and up to 20 compact historical outcome fingerprints) in the OS credential store ([organize.rs](../apps/desktop/src-tauri/src/session/organize.rs)). | Persists across restarts so partial or interrupted moves can be inspected and reversed without automatic replay. |
| Saved Skills | Up to 24 plain-text prompt templates (max 900 chars each) in local WebView storage, plus optional Practice ink color. | Loaded explicitly into an empty composer with zero remembered scope or permission. Individual templates and the color preference can be removed at any time. |
| Voice request | An explicit mic start permits one fresh final with date, platform, installed app names and default browser. Audio and partials stay local. | Reopening a transcript cannot send it. Window sharing requires separate approval. |
| Local Assist | The command and partial speech can appear in the launcher. The native process holds bounded audio buffers and one last verified resize in memory. One local guide keeps its name, window identity and a fingerprint of visible names. The Finder driver also binds one process-local hash of the matched local URL, device, inode and creation time. It neither opens document contents nor persists file identity. Only the next explicit “select it” can use that reference within 30 seconds. It is excluded from planner history. | A new selection of window scope clears the inverse. Undo requires the same window identity, title, position and exact expected size. Stop cannot undo an action that reached the OS. |
| Live media | Bounded in-memory audio and frame buffers with transient on-screen transcripts and guidance | Explicit Live consent starts microphone and selected-window transmission to the configured Gemini Live service. End the session to stop sharing. |
| Practice | Session-only format history and optional ink color in local WebView storage | Undo changes the sample. Unchecking the preference removes the saved color. |

The app does not store raw microphone or captured-screen files as a session archive. This is an application behavior, not a promise about OS caches, crash dumps or provider retention. Typed requests can include window metadata, labels, recent conversation and an attached image. Treat them as potentially sensitive. Use test content first. See [security and privacy](../SECURITY.md).

### Authority and evidence

The native controller assigns a single-use permit for an approved effect. A plan, a page's words, a model response or a saved preference cannot grant a permission. Desktop effects include local launches and bounded [Assist](local-assist.md) operations on Mac and Windows. For launches, the native adapter checks for a matching new or newly focused window. This is evidence of a launch outcome, not proof that a document inside that app loaded. When evidence is incomplete, inspect the target before acknowledging reconciliation. Never automatically repeat an unknown operation.

Practice uses a separate controller. Guide marks and Live text do not inject mouse or keyboard input. In this preview, macOS offers scoped accessibility queries, in-memory ScreenCaptureKit snapshots (macOS 14+), opt-in `SCStream` change notifications, explicit Live microphone sharing in the packaged bundle, focused AX text-field edits and cold/warm Pages and TextEdit draft creation. Windows exposes window discovery, bounded resize/undo, local WASAPI Whisper speech and experimental `PrintWindow` capture, UI Automation tab/scroll/menu/focused-field drivers, Shell-backed File Explorer selection and Word/Notepad draft adapters—all awaiting physical Windows hardware qualification. Windows Live audio streaming remains unavailable.

During a typed request, Stop invalidates outstanding proposals. During Live, use End session or Stop. Check the global double-Escape capability before relying on it. Focusing a different window can hide guidance without ending audio transmission. Do not interpret a hidden mark or a silent microphone as revoked consent. Neither cancelling a request nor dropping a network connection recalls data already sent.

## What the next milestones must demonstrate

- **M1** — One real session combining speech, scoped observation, marks, a reversible native effect, local interruption and independent outcome verification. Include a correction while the screen changes. Exercise Stop during observation and before dispatch.
- **M2** — Repeat on unrelated applications, both target platforms and several layouts. Confirm that changing scope cannot carry a screenshot, stale target or remembered authorization into the next task.
- **M3** — Measure p95 interruption latency, stale actions, incorrect targets and false success under load. Use anonymous fixture IDs and timed events. Require explicit consent for recordings.
- **M4** — Verify clean installation, offline operation, local model selection, signed updates, permission revocation and deletion controls on consumer hardware. A connected service must never become a silent fallback.

## Proposed durable memory

The current preview has no personal memory database, task checkpoint service or saved-workflow engine. These are future design requirements.

A preference needs an explicit value, creator, origin, account and application scope, retention rule and deletion control. If the user says “Use mint this time,” apply it to the current task. “Remember mint for this editor” can propose a stored preference for review. Entries suggested by a website or a document cannot silently become instructions.

A saved workflow should contain typed inputs, steps, expected results and permitted capabilities for each run. Require fresh authorization for consequential actions. Keep secrets in OS-protected credential storage, separate from searchable task records. Provide inspect, edit, export and delete controls. Forgetting a record must invalidate dependent indexes and caches. Explain any limits on deleting backups.

A checkpoint should retain only the task goal, scope, last verified result and minimal information needed to reconcile an outstanding action. If the user interrupts a change, check the current application state before offering Undo. Restore a prior value only if the same object and expected revision still match. If permission is lost, stop observing and discard pending marks. Never switch to a wider capture scope.

In a future private session, verify that no new durable history, recipe, preference or raw recording is written. Test after a crash as well as clean exit. A paired device would require its own revocable identity and task-specific grant. The destination device must retain the final decision and a local stop control.

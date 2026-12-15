# Memory, permissions and recovery

**Current state.** The practice app stores only the optional ink-color preference in WebView local storage. Turning it off removes the preference. Session history and format undo live in memory. The benchmark is separate and does not populate a personal history. Everything below is the target contract for a future real-app agent.

## Stores and scope

| Store | Data | Default lifetime | Example |
|---|---|---|---|
| Working | Latest objects, pointer and speech alignment, temporary candidate crops | Volatile, bounded to active scope | “The one I just pointed at” |
| Task | User goal, verified changes, receipts and pending reconciliation | Current session, explicit checkpoint for resume | “Finish changing those three clips” |
| Preference | Explicit language, color, preferred response mode and application defaults | Until edited, expired or forgotten | “Use mint ink in this app” |
| Recipe | User-reviewed steps, typed variables, evidence rules and requested capabilities | Until edited or forgotten | “My standard export” |
| Device | Local adapter versions and capability reports | Invalidate on permission or environment changes | Availability of semantic controls |

Use structured SQLite queries for scope first and [FTS5](https://www.sqlite.org/fts5.html) for recipe and preference search. Do not add embeddings unless they demonstrably reduce retrieval misses on consented examples. Never use search rank as evidence of an instruction or approval.

Each durable record includes a random ID, namespace, origin, creator, app/device scope, creation time, last confirmation, optional expiry, schema version and a deletion key. Separate records from provider credentials. Encrypt sensitive local data with a key protected by the OS and restrict the database to the current user. Test database rollback, WAL handling and recovery after interruption.

### Writes and deletion

- A user command can request a preference. Show what will be saved. An observed pattern can suggest a recipe, but saving requires explicit review.
- Third-party documents, screenshots and model-generated text cannot silently write durable instructions or change permissions.
- The current user instruction takes precedence over remembered defaults. When a correction conflicts with a preference, distinguish “this time” from “remember this.”
- Provide inspect, edit, export, forget-one, forget-scope and clear-all controls. Deleting a record must also remove its search index entry, derived caches and pending sync copies. Document backup retention limitations.
- A private session does not persist history, screenshots, audio, learned preferences or recipes. It can use approved settings in read-only mode. Verify this with local file and egress checks, including after a crash.

## Authority

| Mode | Permitted behavior | Stop condition |
|---|---|---|
| Idle | Show status and accept explicit activation | Capture and input remain off |
| Guide | Inspect the approved view and draw marks | Loss of scope hides all marks |
| Assist | Perform the requested reversible step | Stop after proof, uncertainty or correction |
| Delegate | Execute bounded steps for the current task | End on expiry, takeover, ambiguity or unapproved effect |
| Background | Future isolated browser or app-specific operation | Loss of isolation or permission blocks the job |

A permission is specific to user, device, app, task, action class, duration and data destination. Keep capture separate from microphone, control and cloud transmission. A user's decision to grant a platform capability does not authorize an arbitrary operation.

**External commitments.** Before sending, paying, publishing, granting access, removing data or overwriting an important file, show the destination, material contents and effect in trusted UI. Bind approval to a single proposal digest, recipient, payload, state revision and expiration. Changing any of these invalidates approval. Never accept embedded page text as consent. User-entered secrets remain outside capture and model context.

## Failure and recovery examples

**Interrupted draft.** The title was entered and verified. The user says “Stop” while a new paragraph is pending. Revoke the queued paragraph, retain the title and offer undo if the title still matches the receipt.

**No response after an external action.** A send request was issued and the provider connection closed. Mark the outcome unknown. Check an independent status or request human review. Do not resend automatically.

**Changed file.** A saved undo operation expects a particular document revision. Someone else has edited the file. Show the conflict and offer a preview of a compensating change. Do not apply an inverse to unrelated content.

**Lost permission.** A window closes or capture permission is withdrawn. End observation, clear affected frames, stop posting and offer a fresh scope selection. Avoid silently switching to the desktop.

## Cross-device boundary

The initial release is local to one desktop. Later pairing should use a short-lived, authenticated challenge, visible device identity and a revocable key per device. Pairing alone carries no standing permission to act. Display where each action will happen. A phone may request work, point at a remote preview and cancel a task. The destination device owns the final decision and emergency stop. Deny replayed messages and expired requests. Keep sync optional and disable remote task submission until a separate review covers device loss, revocation, transport and recovery.

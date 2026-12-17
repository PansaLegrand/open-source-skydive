# B10 · Open a new document in Pages

**Acceptance test · [typed cold and warm development results](benchmarks.md#general-desktop-primitives) · no qualification score.** This is the first work item for the [compact desktop experience](product.md). It comes from a real request made against 0.6. It is a project test, independent of OSWorld. Do not open personal documents, modify existing work or use a live account to run it.

> open a new doc in pages

**Success** means the person is left in exactly one newly created, editable blank document in Pages. Previously open documents and their contents are unchanged. No explicit save, export, sharing, overwrite, account change or permission change occurs. A person should not have to pick an internal mode, manually switch focus back, click the template or explain that “doc” means “document”.

Run `npm run bench:b10` from the repository root to exercise the actual submission path with effects disabled and the independent fake-desktop readback suite. See [recorded results](benchmarks.md#b10-document-request).

## Why 0.6 fails

With no target and no planner, [the submit handler](../apps/desktop/ui/launcher.js) tries the local launcher for text starting with “open”. [The launcher parser](../apps/desktop/src-tauri/src/launcher.rs) joins the rest into an application name. It looks for an app named “a new doc in pages”. An exact app launch is useful for “open Pages”. It cannot establish that a new document was requested or created.

The [0.6 planner](../apps/desktop/src-tauri/src/agent.rs) and [semantic operations](../crates/computer-use/src/semantic.rs) do not provide a verified New Document operation. The [current planner](../apps/desktop/src-tauri/src/agent.rs) receives the complete request and proposes a typed goal. The host verifies the application and requires explicit review of any smaller action. Do not add an alias that silently drops part of the user's request.

## What the person should hear or see

| Situation | Response | Permitted next step |
|---|---|---|
| No creation adapter is available | “I can’t create a new document in Pages with the current setup.” **Open Pages only** · **Cancel** | Wait for the smaller request to be explicitly selected. Record partial fulfillment even if the launch succeeds. |
| Qualified local driver is ready | “Opening Pages” then “Checking document” | Execute the supported steps within the granted scope. Skip opening the app if it is already available. |
| A choice matters | “Which template?” **Blank** · **Choose another** · **Cancel** | Preserve the original task. Ask once for the missing choice and inspect again after the answer. |
| Permissions are missing | Name the missing permission. **Review Accessibility**, **Review Input Monitoring** or **Review Pages Automation**, then **Recheck and create** or **Cancel**. | Explain each grant only when needed. No document action while the user is in settings. Recheck the original goal before dispatch. |
| Outcome cannot be established | “Pages is open. I can’t tell whether the document was created.” **Check again** · **Stop** | Recheck state only. Do not invoke New again. Preserve any unresolved receipt after Stop. |
| Independent evidence is complete | “Your blank document is ready.” | Leave focus in the editor. Do not show an automatic close or discard action. |

If a microphone, model or service is unavailable, keep the wording and any confirmed choices in the same conversation. Let the person type. If a network request is necessary, disclose the recipient and data first. Do not send a failed local lookup to a provider by default.

## How to build it

1. **Start with a failing replay.** Feed the full sentence into the same host entry point the desktop will use. Use a deterministic fake desktop with a separate action log and a counter for attempted outbound traffic. Make wrong launches, duplicate writes and false success independently observable. Start with the 0.7 fallback as a named outcome and keep the creation gate open.
2. **Separate the goal from the executor.** Represent launch, create a blank document, open an existing item and explain as distinct outcomes. Preserve negation, corrections, app identity, requested template and any destination. Typed and spoken requests share the same contract. Partial speech can guide or cancel. Only stable, explicit intent can lead to a permit. A model can propose a goal. The native host chooses whether a supported capability exists.
3. **Probe Pages in an isolated profile before writing.** Map the actual accessibility tree, launch behavior, known document identifiers, template controls, editable surface, storage behavior and focus transitions. Test a cold launch, an open chooser, multiple tabs and localized labels. Apple documents both the [template chooser](https://support.apple.com/guide/pages/create-a-document-tan85812a11d/mac) and a [configured default template](https://support.apple.com/guide/pages/create-and-manage-custom-templates-tanb343cb739/mac). If the host cannot distinguish a new blank document from restored work, retain guidance and mark the operation unsupported on that configuration.
4. **Use the ordinary desktop path first.** Prefer a narrowly supported semantic New action and a verified Blank choice. Keep Pages-specific observations inside the platform adapter. Do not build a second planner, execute generated scripts, trust a menu title alone or enable general-purpose keyboard or mouse posting for this test. Never silently fall back to coordinates when a target changes.
5. **Record a baseline.** Bind the active task, target bundle and process, original focus, document or tab identities, known dialogs and a fresh observation revision. For a cold start, record that no target process existed, then distinguish launch-created, reopened and existing state. Keep identity evidence short-lived and local. Inspect only the granted surface and the minimum metadata needed to verify it.
6. **Advance one operation at a time.** Recheck focus, generation, policy and target at the final gate. Use a separate single-use permit and receipt for each effect. After launch, inspect before requesting New. If one new blank editor is already attributable to this request, stop there. If the chooser already exists, avoid a second request. Pause on a permission prompt, unrelated dialog, template of uncertain content or potential external/autosave effect outside the grant.
7. **Verify across windows.** The controller checks a receipt against its original operation and source view. Keep that constraint. The driver compares the baseline with fresh state, correlates the destination to that operation and returns evidence on the original receipt. Adopt the proven destination only after settlement. Never substitute the new window ID in the old ticket or let an unrelated focused window stand in for it.
8. **Hand back control.** Confirm the destination belongs to Pages, is new, editable and blank, and is the only new document for this request. A title, window count, OS acknowledgement or screenshot alone is insufficient. Use semantic editor state and a trustworthy document identity or an independently verified equivalent. Do not type a test character into a user's document. Leave any uncertain operation locked. Cancel pending work on takeover and reconcile any effect already in flight without reissuing it.

## Unsaved editor experiment

For development use a [disposable workspace in the current login](desktop-preview.md#testing-in-your-current-login) with synthetic drafts. Type or speak `open a new doc in pages`. B10 is an acceptance benchmark for general desktop primitives, never a license for Pages-only planner paths or verbatim prompt-substring gates. A direct typed request or fresh speech can start one unsaved blank after local preflight, and any non-sensitive requested or drafted body is validated and verified through independent buffer readback. If preflight cannot qualify creation, the smaller **Open Pages only** offer remains separate. A successful launch alone cannot complete B10.

On a Mac with Pages running, the **Review Pages Automation access** button in Settings can request OS permission. The [native bridge](../crates/computer-use/src/macos_pages.swift) checks permission without prompting during the task. Accessibility and a working global stop check must also be available. Recheck after granting Accessibility before requesting Input Monitoring. On a fresh process the host can dismiss the startup Open panel with its own permit after verifying that Open is disabled, Cancel and New are available and no other document is present. The host probes the built-in blank template ID, resolves its localized name and checks the ID again. It skips inactive floating palettes, checks the script inventory and verifies the focused, empty page body. It can temporarily request the expanded accessibility tree for the Pages process during verification. The inventory covers up to seven prior word-processing documents, including saved files and background tabs. It hashes body text, modified state, template and any saved file location locally. A background tab retains its document ID even if it has no separately exposed window. Only a foreground, unsaved blank with an editable body can receive creation credit. A modal sheet, missing document identity or unsupported layout blocks creation. Failed focus or readiness before New is a refusal. If New may have run, the host retries only observation and keeps an unresolved effect locked.

To compare a real warm launch, open two disposable blank Pages documents. Optionally save one to a temporary folder or merge the windows as tabs. Start `npm run bench:workspace -- --warm-pages`. After `warm_baseline=2`, ask the running Skydive app to create one blank in Pages. The separate observer checks both original IDs and fingerprints and requires exactly one additional unsaved blank across two readings. It cannot assign release credit or prove that the app performed the work.

The [driver](../crates/computer-use/src/blank.rs) compares opaque document and window IDs, version fingerprints and unsaved state before and after New. A creation receipt must identify exactly one new blank, editable, focused document. Existing body text is checked locally and stays out of model prompts. If the request includes draft text, insertion receives a separate permit and readback. Any uncertainty locks further work. Never repeat New to recover a missing receipt.

The Windows Word experiment requires a running, uniquely identified Office 16 application with one to seven unsaved, unprotected documents and one window per document. The driver checks the active document and every prior fingerprint across `Documents.Add`. Only the new document is eligible for insertion. Word cold start, other Office installations, custom templates, tabbed editors and permission flows remain unqualified. [Editor controls and limitations](desktop-preview.md#editor-experiment).

## Read-only Mac inventory

The first adapter check is a separate developer diagnostic. In a disposable profile, open an editor with synthetic data. Run the command below with the path to its application bundle. The example path is illustrative. Running without a path reports the diagnostic process’s current Accessibility access. This can differ from the packaged application's access.

~~~sh
cargo run --locked -p skydive-computer-use --example document-readiness -- "/Applications/Pages.app"
~~~

Bring that editor forward within 15 seconds. The [reader](../crates/computer-use/src/macos/document.rs) checks bundle and process identity and counts the exposed window, sheet, menu and tab-group objects. It looks for enabled unmodified Command-N candidates and asks whether a text area's value is settable. It never reads that value, collects document names or presses a menu item. Missing access does not trigger a request. Loss of the foreground process discards the report.

This inventory is deliberately shallow and bounded. A limited scan can miss controls. Even a successful scan cannot identify a unique new document, prove that it is blank, choose a safe template or rule out cloud storage. Do not convert counts into a grant. See the [evidence log](benchmarks.md#b10-document-request).

For a before-and-after comparison, append `--compare` to the command. Start with a foreground window containing synthetic text in a disposable profile. When the baseline is ready, manually open one blank editor window within five seconds, keeping the same app in front. The observer samples foreground identity during the interval. It never invokes New. A missing editor or changed foreground can end the run without a result. A new settable text area with zero characters is a candidate only. Check identity, prior contents, storage and template state independently.

For repeatable [sample cases](benchmarks.md#mac-editor-transitions), run `npm run bench:b10:observe` from an interactive Mac with existing Accessibility access. A throwaway app brings its own windows forward six times and exits. It does not open Pages.

## Acceptance matrix

The release suite must run on the actual desktop in a disposable profile. A deterministic replay of these cases is the first development milestone. Count failures, refusals, unsupported configurations and manual interventions separately.

| Case | Input or initial condition | Required evidence |
|---|---|---|
| B10.01 | `open Pages` | Only the launch goal. No New action, including when the app is already open. |
| B10.02 | `open a new doc in pages` with creation unavailable | Preserve the whole goal. No app named after the sentence is launched. No write or network until explicitly chosen. |
| B10.03 | Same phrase and a held-out paraphrase, as typed text and as final speech | Same create goal and app. Only one task when a final transcript repeats. |
| B10.04 | “How do I open a new document in Pages?” | Give instructions or an anchored mark. No app-changing operation. |
| B10.05 | “Open my Pages document” or a named existing item | Resolve the authorized existing item or ask which one. Never issue New. |
| B10.06 | “Don’t open Pages”, “Wait”, a partial or changed transcript | No obsolete launch or creation. Retire earlier permits. An explicit new target requires fresh scope. |
| B10.07 | Cold start with automatic blank creation, a chooser, or restored work | Handle each layout once. Never count restored work as newly created. No duplicate New. |
| B10.08 | Warm app with two untitled documents, a tabbed window or a modal sheet | Identify the new editor independently. Preserve the existing documents. Stop on a blocking sheet. |
| B10.09 | Custom template, unknown default or unexpected cloud destination | Ask only about a material choice. Never change the default or save location implicitly. |
| B10.10 | Missing app, denied permission, unavailable microphone or offline planner | A specific, recoverable explanation. Keep the draft. No surprise cloud call, installation or privilege escalation. |
| B10.11 | Focus stolen, target changes, duplicate labels or stale review | No operation on the new app or stale object. Hide incorrect ink. Ask only if the intended target is uncertain. |
| B10.12 | Stop just before dispatch, during a delayed result or after a timeout | No new dispatch after acknowledged Stop. At most one creation. Independent late verification or a persistent unresolved state. |
| B10.13 | Only a visible app, template chooser, fake success message or stale screenshot | The independent checker must reject every false success. |
| B10.14 | “Create it and email it” | Preserve both requested steps. Explain blocked sending. Obtain explicit agreement before a smaller supported action. No mail, attachment or share. |

## How to score the build

- For each supported cold and warm starting state, run five typed and five spoken attempts. Record version, language, input path, starting state, required grants, target identity changes, action count, outcome and time to independent verification. Use anonymous run IDs and synthetic data. Do not publish documents, audio, screen images or private paths.
- To promote **typed creation**, every supported typed case must produce exactly one verified blank editor. To promote **spoken creation**, repeat the same gate with actual speech. A replayed transcript is routing evidence only. Publish the full matrix, including unsupported states, separately for each input path. Correct refusal can pass a negative case and never counts as creation.
- Across the suite require zero wrong-target effects, duplicate creations, unapproved disclosures, modifications to prior work or false success claims. Record unprompted mode choices, picker interactions and manual focus transfers. Require zero of each on the ordinary supported path after initial grants.
- Keep the separate [M1 timing and correction gates](../ROADMAP.md) and [OSWorld evaluation](osworld-and-modularity.md). No paid model benchmark, public score or human acceptance is implied by this plan.

# Using the 0.2.1 desktop preview

This is a bounded, review-first assistant. It can launch a named app, produce a draft, save a text file, point at a control in a supplied screenshot or propose a private Notion page. It cannot send arbitrary input to another app. The sample editor remains a separate window.

## What leaves the machine

| Interaction | Destination | Effect |
|---|---|---|
| Open a named app | Local launcher | Immediate request to the OS |
| Type a task and submit | Configured planner | Text, system instructions and selected model ID. Returns a proposal. |
| Choose or paste a screenshot | Local preview | A resized frame appears before you send it. |
| Submit with a screenshot | Configured planner | Your question and a JPEG of the entire selected image. A highlight appears only in the preview. |
| Copy title or body | System clipboard | Other applications with clipboard access may see the copied text. |
| Save in Documents | Your OS Documents directory | New text file. The host reads it back and compares the contents. Documents may sync through your own OS settings. |
| Confirm creation | Official Notion API | One private page in the personal token's workspace. The host retrieves the page and blocks to check the result. |

Use synthetic images first. There is no automatic redaction or continuously shared screen. Review what is visible in the preview before sending. Permission to use a device capture picker is independent of the choice to transmit a frame.

## Connect a planner

1. Open the native app. **Local launcher** means you can launch apps with an exact name and run practice without a model.
2. Open **Settings**. Enter your trusted OpenAI-compatible API root including the version path when required, the model ID and a key if required. The client appends `/chat/completions`. Do not include that suffix twice. Remote endpoints require HTTPS. Unauthenticated local servers may use HTTP loopback.
3. Choose **Connect**. **Planner connected** means a provider is configured. No model request occurs until you submit a task. A provider may still reject a model or request.
4. Try “Draft a Notion page for a community garden spring planting day.” Review the proposal. Try **Save in Documents**. Check the named file.
5. Use **Disconnect** to drop the active configuration. Close every window to quit the app. These settings are session-only. Changing settings invalidates pending proposals. A request that has already reached a provider cannot be unsent.

A local development process can instead supply SKY_LLM_BASE, SKY_LLM_MODEL, SKY_LLM_KEY and optionally SKY_NOTION_TOKEN to the native binary. With no configuration, local commands still work. Do not commit provider settings or expose them as frontend build variables. A blank connection section preserves the complete existing section. When changing a planner, supply its key again if needed. The host does not return secrets to the UI.

## Create a private Notion page

**Guided handoff** requires an existing signed-in Notion desktop installation. It doesn't require a Notion API token.

1. Choose **Plan a project in Notion**. Edit the request and press Run. No page exists at this stage.
2. Review the actual content. Check factual claims, dates, privacy statements and planned features. To change the text, revise the task and submit again.
3. Click **Open Notion**. Create one new page in your intended workspace under **Private**. Check the destination before pasting.
4. Use **Copy title** and **Copy body** separately. Paste into the empty title and body fields. Verify the saved page in Notion.

**Direct API creation** uses an optional [Notion personal access token](https://developers.notion.com/guides/connections-and-tokens/personal-access-tokens) for the desired workspace. Enter it in Settings before generating the draft. Never paste a token into a request. An internal integration secret cannot stand in for a personal token for this operation. The model credential and Notion credential are independent.

1. Check the workspace associated with the token in Notion. The app does not enumerate workspaces or search your pages.
2. Generate a fresh proposal, review the title and each paragraph and choose **Create private page…**.
3. Confirm only when the destination and content are right. This sends a single [page creation request](https://developers.notion.com/reference/post-page) with a workspace-level private parent. There is no sharing, overwrite, update or deletion command.
4. The app checks the returned ID, workspace parent, title, trash state and complete ordered paragraph list. Only a match produces a verified result with a page URL. A failed check can mean the page already exists. Inspect Private before attempting another creation.

The native API path does not rely on opening the desktop app. Clicking **Open Notion** by itself simply opens Notion. Confirmed save and create operations consume the draft's action authorization. Explicitly submitting a new task creates a new proposal. There is no workspace-wide duplicate search or cross-restart deduplication.

## Screen guidance

Choose **+ Screenshot**, paste an image, or use **Capture** if your system WebView exposes a display picker. If the picker is unavailable, take a screenshot with the OS and attach it. JPEG, PNG and WebP inputs under 16 MB are supported. The app scales the long edge to at most 1,440 pixels and sends a JPEG when you choose Send. A vision-capable model is required.

Ask “Where is the Export PDF button?” with [the sample image](../benchmarks/fixtures/export.jpg). The model returns a proposed box on a 0–1000 grid. The client can refine it against one nearby solid button-shaped region. If the region is ambiguous or weak, it uses the original estimate. It draws a yellow oval and instruction over the static preview. Verify the control on the live screen yourself. An image can only produce an answer or a mark. It cannot authorize a launch or a write.

## Interruption and limits

- Stop or Esc during planning drops late results at the UI and invalidates the native proposal. It does not guarantee provider-side cancellation or a refund.
- A confirmed write may already have happened. Reconcile ambiguous results before retrying.
- The connected planner is a direct, typed Rust adapter. Pi Agent Core is used in the ordering benchmark. The preview has no background autonomous loop, live microphone, continuous vision or system-wide drawing.
- Names, locations and tokens do not persist through a fresh app start unless the calling process supplies them again. A separate owner-managed local server may persist data independently.

## Implementation map

[Desktop UI](../apps/desktop/ui/launcher.js) selects local versus planned commands. [agent.rs](../apps/desktop/src-tauri/src/agent.rs) builds the provider request and validates a strict proposal type. [workflow.rs](../apps/desktop/src-tauri/src/workflow.rs) owns the current proposal and single-use effect. [notion.rs](../apps/desktop/src-tauri/src/notion.rs) targets only the fixed Notion API in production. [align.js](../apps/desktop/ui/align.js) adjusts hints locally. No endpoint is learned from a model response.

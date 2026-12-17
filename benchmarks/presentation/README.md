# Direct a presentation by typing

This developer benchmark exercises [continuous work](../../docs/continuous-work.md). It uses a disposable draft, Pi Agent Core and the desktop's test-only Rust worker. The ordinary desktop composer still supports [literal replacements in saved copies](../../docs/document-copies.md#change-a-deck).

## Try it

Install the [desktop prerequisites](../../CONTRIBUTING.md#setup), Node 22.19 or newer, Google Chrome and Python 3. The checkout needs its locked npm dependencies. Configure a private Kie Responses profile as described in the [README](../../README.md#try-it). Only use invented data.

On Mac open [try-presentations.command](../../scripts/try-presentations.command) or run `npm run demo:present`. On Windows use `npm.cmd run demo:present`. The first run can compile the Rust benchmark worker. A temporary Chrome profile displays the presentation, slide thumbnails, input and recent verified changes. No provider call starts until you submit.

1. Choose **Load example**, check the invented annual figures, then submit. You can also write your own short brief. Use text and single-series integer charts with short category labels.
2. When the second slide appears, press Escape or type a correction. Check how many slides remain paused.
3. Try “Make the title bigger.” Then “A little smaller.” The selected slide is the editing target. Clicking a thumbnail previews it. To switch targets, submit “Select slide two.”
4. Try “Move the chart 40 pixels to the right”, “Undo that” and “Change the colors to warm cream and terracotta.” Available palettes are Harbor, Ink and Clay. Each instruction requests one change.
5. Ask “Use this typography for the remaining slides.” Then “Continue.” Check the rest of the presentation.
6. Choose **Export PPTX** once the draft is complete. The new editable file is under `local-results/presentation/deck-*/Review.pptx`. Check the exported deck before using it. Close the trial to discard the working session. A completed export remains on disk.

The model receives the request, the original goal, visible slide text and chart data, layout, selection, pending count and up to eight recent verified edits. The initial model call plans all pages. Pi requests a verified receipt for each page as it appears. A correction retires pending authority and a new continuation uses fresh state. Unpublished pages remain in memory. No restart recovery, arbitrary deck import, microphone, screenshots, existing user windows, external recipients or delivery. Files can be sensitive even when created locally. The visual preview uses an approximate layout. Rendered text may differ.

## Reproduce the checks

| Command | What it exercises |
|---|---|
| `npm run bench:present` | Twelve typed steps with a scripted loopback planner. Verify five pages, title corrections, palette, position, Undo, interruption, continuation, refusal of a send request and 17 negative file controls. |
| `npm run bench:present -- --panel` | Drive the actual isolated Chrome panel, press Escape during generation, edit twice, change the palette, resume and export using the native bridge and loopback. |
| `node --test benchmarks/presentation/interactive/interactive.test.mjs` | Six browser tests with a simulated host, including late replies, queued corrections, blocked disclosure and failed export. |
| `npm run bench:present -- --live` | Use the configured Kie Responses model on the same synthetic sequence. Up to twelve text requests per run. No retry, fallback or device control. |
| `npm run bench:present -- --keynote` | On an interactive Mac, add the controlled Keynote experiment below. The planner uses loopback. |
| `npm run bench:present -- --live --keynote` | The same isolated Keynote experiment with up to fourteen paid text requests. Only the synthetic draft enters the model. |

The request counts describe these workloads. [Authorized testing has no budget ceiling](../../AGENT.md#testing-budget-and-scope). Other users must approve their own account and data. The interactive, live and Keynote options are excluded from CI. The [scorer](score.mjs) accepts only the matching offline run on the current commit. Report an interrupted run as incomplete and retain its journal in `local-results/presentation/trial-*`. Amounts billed remain unknown without provider cost data.

## Keynote experiment

Use disposable test data with Accessibility, Input Monitoring and Keynote Automation already available. Use a local test account and keep cloud sync disabled. The helper checks access without requesting a new grant. Close personal work before the trial. It opens an isolated Keynote instance and can take focus. **Do not interact with the test window during this automated sequence.** Input, losing focus or uncertain readback can leave a partial trial open. Inspect it manually before making any further change. A launch or an imported slide is only partial evidence.

A private temporary folder receives the synthetic PPTX. The adapter binds the newly launched process and the unique import. Before any edit, it must save a fresh local Keynote document and confirm the exact path via both Apple Events and Accessibility. An earlier test found Keynote could autosave an unsaved import to iCloud on the first edit. A synced or unverified destination blocks the title operation.

The host selects the target slide, checks the default title, requests an increase of eight points and a decrease of three, and checks surrounding content after each change. It requests an export to a new file and closes only a verified clean test document. A failed operation is never repeated to resolve uncertainty. `Edited.key` and `Edited.pptx` in the successful trial directory are the Keynote outputs. The independent verifier reads the exported slide graph, effective title sizes, chart categories and values and embedded worksheets. Geometry and theme translation still need visual review. Native control is restricted to this fixture. The earlier palette, wording, chart and Undo steps run on the in-memory draft.

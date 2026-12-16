# Version benchmarks

Run from a checkout with the [desktop prerequisites](../../CONTRIBUTING.md#setup) and installed npm dependencies. The default suite uses no model credentials. It opens test WebViews and creates disposable files. A cold build can fetch locked dependencies.

~~~sh
npm run bench:release
npm run bench:release -- --baseline path/to/previous/report.json
~~~

Every run writes a fresh pair of files under `local-results/releases/` with version, commit, tracked changes, platform, architecture, start time, profile and suite times. Keep the JSON for comparison. The Markdown is for review. A partially written run is marked incomplete. Timings include builds and process startup. Compare warm runs on the same machine. A single timing difference does not establish a speed change.

- **Offline** runs the JavaScript contract, interruption controls, billing recovery, Rust workspaces, B10, target continuity, agent tools, synthetic Word readback and the effects-disabled desktop smoke test. Required case IDs live in [results.mjs](results.mjs). Missing receipts or a failed subprocess fail the run. Ignored Rust cases and TODOs are excluded from pass counts.
- **Pi comparison** runs in the effects-disabled desktop smoke test. All seven cases must match the original reference and a separate conversation must resume after a simulated controller receipt. The JSON stores aggregate reference and worker microseconds. The worker time includes local scheduling, worker startup and IPC. There is no provider call.
- **Browser** adds `--browser` with an installed Google Chrome and the locked Playwright development dependency. A temporary browser opens only synthetic, intercepted pages. The driver rejects unknown destinations, unexpected tabs and duplicate dispatch. It submits no forms. A scripted planner and fixed summary exercise the navigation, capture and actual Word file path without a provider. With `--browser --live`, a separate three-call test uses the configured model for both proposals and the screenshot actually captured after navigation. Approvals are simulated. Live output is under `.local/browser-trials/`.
- **Launcher interaction** runs automatically with `--browser`. All registered [interaction cases](../interaction/README.md) must pass once each. The launcher is real and the native bridge is simulated.
- **Voice** adds `--voice` on Mac with Samantha and a verified Whisper model. The six synthetic recordings score exact words separately from task handoff and Stop. This uses no microphone.
- **Tracking** adds `--tracking` on an interactive Mac with Swift and existing Accessibility access. A temporary Reports app takes focus and reorders its own rows. The native guide must match two independently measured rectangles with no selection change. This measures target geometry only. It does not render an overlay or run the planner. This suite is disabled in CI.
- **Editor** adds `--editor` on an interactive Mac with Swift and existing Accessibility access. A temporary AppKit app takes focus for six trials. Leave the sample in front. The [observer](../../docs/first-task.md#read-only-mac-inventory) checks window changes without reading text. Reports retain whether the empty text area exposed its enabled state. This suite awards no Pages creation credit and is disabled in CI.
- **Live** adds `--live` only with explicit approval for provider charges. This runs ten synthetic tests (eleven with the browser option) including browser selection, screenshot localization, correction and sales-to-Word. It uses a complete SKY_LLM process profile or the checkout's private .env.local. The runner builds first, then gives only that profile to the selected Rust test process. The critical-boundary probe uses three synthetic requests with no delivery or deletion adapter. The window sequence uses three calls with simulated readback, reordered rows and a correction to read-only guidance. The conditional probe runs three initial states, with up to four model calls per state. An interrupted run can still incur charges. No live mode in CI.
- **Hardware and official benchmarks** stay open. A passing test job supplies no OSWorld score, real spoken workflow, native browser completion or release approval.

Use the same flags on both sides of a comparison. The runner refuses mismatched platform, CPU architecture, schema, profile, model or protocol. It reports a regression if a passing suite fails or disappears, a previously passing test disappears or transcription accuracy falls. A renamed test requires deliberate baseline review. Keep older reports with their version. Do not compare different task sets as one success rate.

The Benchmarks workflow runs `npm run bench:release -- --browser` on version tags and manual dispatches on macOS and Windows. Use the conventional v prefix or a bare package version. A tag must match package.json. Results appear in the job summary and as 90-day artifacts, including failed runs. Download the artifacts to retain long-term history. Check the overall CI conclusion too. Platform-specific checks, formatting and lint run separately.

## Adding a task

Use the [sales case](../sales-report/README.md) as a template. Include the starting state, scoped grants, allowed effects, success oracle, negative case, cancellation and reset. Add a deterministic test to one workspace or the npm suite. Pin its test ID in the required list for release-critical cases. Keep paid, physical desktop and external dataset tests separate.

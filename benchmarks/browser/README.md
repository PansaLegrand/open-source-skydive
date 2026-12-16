# Browser to Word

Use the [development prerequisites](../../CONTRIBUTING.md#setup), installed Google Chrome and Python 3. Run from the repository root.

~~~sh
npm run demo:report -- --show
~~~

The local replay uses a real disposable Chrome profile and a scripted provider. Omit `--show` for headless operation. Leave the temporary window alone while the trial runs. Chrome closes after capture. The console prints the verified Word file location under `local-results/report-demo`. Each run has a new folder. A failed check returns a nonzero exit code.

## Adding a scoped tool

Register its strict schema, risk tier and executor in [functions.json](../../apps/desktop/pi/functions.json). Implement new executor capabilities in the [native registry](../../apps/desktop/src-tauri/src/session/pi/registry.rs) and driver. Add fake and real readback tests, a denial, interruption and a missing result. The current three executors operate only on a disposable filter, a bounded scroll or a visible link. Tier 2 stays disabled. The provider receives only the offered schemas.

## What runs

The developer host opens the synthetic North Pier archive. The worker uses [Pi Agent Core](../../apps/desktop/pi/functions.mjs) and three typed functions. The host grants an empty, local category filter, a bounded scroll or visible links according to the fresh observation. Typing cannot submit a form. The model gets opaque IDs instead of arbitrary URLs or selectors. Chrome reads the resulting page and supplies a capture only after independent destination checks.

The final request contains the synthetic report text and image with no tools. The host accepts a structured summary, saves it to a new Word document and reopens it for [independent checks](../sales-report/check.py). The directory, data and save destination are limited to this demo. It does not access normal tabs or logged-in services.

## Optional live run

With a complete Kie Responses profile and explicit approval for up to four billable requests, run `npm run demo:report -- --live --model gpt-6-1-terra`. Omit the model flag to use the configured model. No retry, model switch or scripted substitution occurs on error. Live runs are headless and unavailable in CI. See the [recorded trial](../../docs/benchmarks.md#pi-chrome-to-word).

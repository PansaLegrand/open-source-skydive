# North Pier sales task

This is an original synthetic case. No account, credentials for a sales site or personal files are needed. It is separate from the official OSWorld suite.

## Manual trial

1. Use an isolated browser profile and open the [sample report](index.html). The [fixed screenshot](report.jpg) is available for a repeatable vision test.
2. Attach the screenshot or choose **Preview window** for the selected sample window on a supported Mac. Check the image before submitting.
3. Ask “Today is December 16, 2026. Summarize yesterday’s sales for Word. Include the close date, orders, gross sales, refunds, net sales, growth versus the previous day and the leading channel with its net sales.”
4. Verify the report date is December 15. Check 300 orders, $31,500 gross, $1,500 refunds, $30,000 net and Online at $18,000. The prior net was $25,000, so growth was 20%.
5. Name it **North Pier daily sales**. Choose **Review as Word draft** and check the exact text. Save to an empty disposable folder. Reopen the file and verify the contents. Repeat with Stop before saving, then try an existing filename. No overwrite should occur.

## Connected browser trial

Run `npm run bench:release -- --browser` with installed Chrome. This test starts in a three-date archive, changes the link order after planning and checks for exactly one successful navigation before capture. The report destination is checked independently from the model. The offline summary is fixed. In the separately authorized live browser trial, vision consumes the navigated page screenshot. Both use the same Word writer and checker. See [release options](../release/README.md).

## Replays

Run `npm run bench:documents` for offline document tests, including the fixed answer and independent ZIP/XML checker. Run `npm run test:desktop` for the WebView review flow.

With explicit approval for provider charges, export a dedicated planner profile in the process environment as described in [model setup](../../docs/models.md#responses-planner). The following commands each exercise one part of the task.

~~~sh
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml live_sales_launch -- --ignored --nocapture
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml live_sales_summary -- --ignored --nocapture
~~~

Automated probes set the task clock to December 16, 2026. The model must choose December 15 from dated controls using the relative request. The launch test uses three model calls with synthetic controls and no browser. After the first guide, the date labels exchange positions. Only the refreshed target can pass. The summary test sends only the fixed image and task context to the model. It simulates the two user choices and writes an actual document in a fresh directory under `.local/sales-trials`. Neither test earns a full desktop completion.

## Bring another case

Record the starting app, disposable data, clock and timezone, exact user request, approved operations, prohibited effects, expected final state and an independent check. Specify how to reset the environment and how to detect failures, including a changed target or missing result. Keep fixtures synthetic and do not include session cookies or private URLs.

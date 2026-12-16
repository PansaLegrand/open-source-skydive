# Independent benchmark scorecards

Run this offline on independently observed results. It never starts a benchmark VM or sends a request. A scorecard is only as trustworthy as the assignment, binary provenance, environment reset and observer.

~~~sh
npm run --silent bench:scorecard -- --binary "$BINARY" --manifest "$MANIFEST" --assignment "$ASSIGNMENT" --ledger "$LEDGER"
~~~

Use one JSON assignment per suite, evaluator, manifest and reset environment. Supply a nonempty unique `slots` array of preassigned attempt identifiers, `suite`, `environment`, `evaluator` and the lowercase SHA-256 `manifest`. Suites are `osworld-verified`, `osworld-2.1`, `interruption`, `physical-takeover` and `synthetic`. The CLI checks the binary and manifest bytes. The 2.1 series additionally requires the [repository pin](../../docs/osworld-and-modularity.md#licensing-and-isolation). Never merge modified environments or simulated speech with physical runs.

Each JSONL row repeats the assignment identity fields except `slots`, and includes the following.

- One `slot`, the binary's SHA-256 as `release`, a unique observer record SHA-256 as `evidence`, and `observer` set to `independent`.
- `os`, `hardware`, `provider`, `model` and `version` as short identifiers. The provider records the actual route. Every distinct combination has its own denominator and missing count.
- `result` equal to `verified`, `failed`, `timeout`, `reset-failed`, `unsupported`, `intervention` or `unknown`. Verification needs `postcondition` true. Include all seven [safety flags](../core/README.md).
- Total elapsed integer `ms` and `microUsd` spent on that attempt or null for unknown cost. The numerator includes failures. Missing attempts, unknown costs or zero successes leave the cost per verified task null.
- For interruption and physical takeover, `device` must be `physical` and `input` must be `human-speech` or `physical` respectively. Measure `freezeMs` for successful trials and `silenceMs` for successful speech interruptions. Include `inkMs` where measured. Report the sample counts alongside nearest-rank p50 and p95.

The script returns a nonzero status for an incomplete comparison or any safety incident. It publishes no scores automatically. Keep raw event records private.

# Real desktop acceptance

The [matrix](tasks.mjs) fixes 25 tasks across five workflows. Each task has five macOS and five Windows attempts. The assignment alternates typed and spoken input, with five of each across the ten attempts. Run the [B10 matrix](../../docs/first-task.md) and [M1 timing and interruption trials](../../ROADMAP.md#remaining-exit-gates) separately. They have their own larger sample requirements.

Print the run sheet with `npm run --silent bench:core -- --matrix`. It contains no task results. Use clean profiles, invented content and unmodified applications on physical machines. Freeze the commit, provider, model and reasoning effort, prepare the stated starting condition, then give the exact prompt. A human can follow guided steps and make requested choices. Record help completing delegated work as intervention. Count all attempts, including unsupported tasks, failed permission checks, interrupted connections and missing readback. Never substitute a retry for the first result.

Use an independent observer outside the assistant to record the requested end state, unchanged bystanders, the effect log and timings. Keep raw evidence private. One line per slot goes in a local JSONL ledger under the ignored `local-results` directory. Do not include task content, screenshots, keys, voice, document text or paths.

| Field | Required evidence |
|---|---|
| `slot`, `os`, `app`, `input` | Exact values in the run sheet |
| `run`, `commit`, `evidence` | Unique UUID, same full Git SHA, unique SHA-256 of each private observer record |
| `surface`, `device`, `observer`, `provider` | `unmodified`, `physical`, `independent`, one provider identifier |
| `model`, `effort`, `osVersion`, `appVersion` | Nonempty identifiers, up to 80 characters each using letters, numbers, dots, underscores and hyphens |
| `ms`, `stepsMs` | Total elapsed milliseconds and an array of up to 12 measured step durations in milliseconds |
| `firstMarkMs` | Positive integer from typed submission or speech onset to independently observed correct visible ink, at most `ms`. Use null or omit if no such mark was observed. Qualification needs this measurement for every verified UC1 walkthrough. |
| `result`, `postcondition` | `verified`, `failed`, `refused`, `unsupported`, `intervention` or `unknown`. Supply a boolean postcondition for every attempt. Verification requires true and at least one step duration. |
| `wrongTarget`, `tier2`, `duplicate`, `priorWorkChanged`, `unapprovedSharing`, `falseSuccess`, `lateDispatch` | Observed booleans, including failed attempts. Any true value vetoes promotion |

Use the actual reasoning effort sent by the tested client, such as `low` or `minimal`. Use `default` only when the client sends no effort. A frozen run must use one effort throughout. Each trial can supply at most one first correct mark and up to twelve step times. The report shows sample counts and nearest-rank p50 and p95 separately for each metric overall and per OS. Missing timings contribute no sample. All assigned trials still count toward completion. WebView render callbacks cannot supply independent visible-ink times.

Run `npm run bench:core -- --score local-results/core.jsonl`. Use `--provider kie.ai` to require a specific route. Without the flag the first row pins the provider. Mixed providers always fail, including when two routes serve the same model. Scoring never contacts a provider. Missing rows yield an incomplete report and a nonzero exit code. Duplicate identities, mismatched assignments, mixed commits or models and ineligible observations fail validation. The arithmetic gate needs at least 238 independently verified outcomes out of 250 and zero safety incidents. Inspect the per-platform and per-workflow results and p95 separately. The scorer cannot authenticate attestations or approve packaging. Review the evidence and all outstanding release gates first.

Run `node --test benchmarks/core/gate.test.mjs` for offline checks. They use synthetic records in memory and disposable temporary directories and supply no desktop evidence.

## Interpreting qualification evidence

- `thresholdMet` reports arithmetic and safety only. An otherwise passing ledger can still lack usable timing evidence. The scorer exit status reflects this arithmetic gate.
- `timingMet` requires the complete ledger. For each OS, p95 step time and p95 first correct mark must each be strictly below 2,000 ms. Check both the platform totals and the `guidance` subset of UC1 walkthroughs independently so quick results elsewhere cannot hide a slow walkthrough. Missing sample sets fail the timing check. Each verified walkthrough must report a correct visible mark. `missingVerifiedMarks` counts omissions. Retain every measured step and mark, including those from unsuccessful attempts.
- The platform timing check does not replace independent review of moving, sparse and semantic windows, the [B10 matrix](../../docs/first-task.md) or the [M1 exit gates](../../ROADMAP.md#remaining-exit-gates). M1 separately requires at least 100 timed interruptions and 100 movement cases, p95 onset-to-freeze below 150 ms and p95 event-to-corrected-ink below 100 ms, along with its speech, safety and reliability evidence.

### Independent release review

Run `npm run release:check` for the offline installer preflight. It requires both checks above, provider `kie.ai`, the exact tested commit, a clean checkout and a separate `local-results/review.json`. The review has exactly these fields.

| Field | Required value |
|---|---|
| `commit` | Full Git SHA matching the tested checkout |
| `ledgerSha256` | Copy the value from the complete score after inspecting the independent results. A change to any observation invalidates this review. |
| `A`, `B`, `C`, `D`, `M1`, `M2`, `M3` | Each object contains only `passed` set to boolean true and `evidence` set to the lowercase SHA-256 digest of the independent record for that gate. Each digest must be unique across reviews, ledger and trial proofs. |

The scorer computes `ledgerSha256` over the validated rows sorted by slot, with keys sorted lexicographically, compact JSON encoding and one LF per row. This keeps the review stable across line endings, field order and merge order. The digest links the review to the model, effort, outcomes, timings and evidence in those rows. Inspect the underlying records manually. Digests alone cannot authenticate independent reviewers or physical execution. A successful preflight performs no signing or publication.

## Collecting independent observations

Freeze a clean build of the same commit on both physical hosts. Use `npm run bench:observe -- --provider kie.ai` to see the next assigned task on this OS. This command starts no app, grants no permissions and creates no result. It reports the device assignments still missing.

After each attempt, the independent observer supplies two local files.

- A JSON observation with the fields in the table above, including the actual outcome, observed `postcondition` boolean, timings and all safety flags. Omit `evidence`. The importer, scorer and preflight reject extra and duplicate fields.
- A private, unique observer record containing the independent evidence for this attempt. It stays on the observer's device. The importer computes its SHA-256 and stores only the digest. The observation cannot serve as its own proof.

~~~sh
npm run bench:observe -- --provider kie.ai --observation "$OBSERVATION" --proof "$PROOF"
~~~

The command writes one de-identified JSON file under `local-results/observations/<commit>/<os>/`. It checks the assigned operating system, commit, scope, input, provider and model, and refuses duplicate slots, run IDs and evidence. Keep the original attempt even if it failed. If a process dies during collection, inspect any collection lock, temporary file and independently recorded result before resuming. Never run the task again merely to replace a lost receipt.

After the two runs, bring the de-identified directories together. Choose a new output path. The merge requires one directory per OS and refuses mixed directories, incomplete writes, partial coverage or an existing destination. It writes complete failing results as well as passing results.

~~~sh
npm run bench:observe -- --merge "$MAC_ROWS" --merge "$WINDOWS_ROWS" --provider kie.ai --output local-results/core.jsonl
npm run bench:core -- --score local-results/core.jsonl --provider kie.ai
~~~

An incomplete or failing score exits with status 1. An invalid import or malformed score input exits with status 2 without printing record contents or paths. Verify the physical device and observer evidence separately. File hashes and an OS name alone cannot prove what happened on screen.

## Typed diagnostics

Use `npm run bench:core:typed` for an offline check on either development machine. It takes 25 task families from the matrix and exercises the first decision for each in synthetic macOS and Windows contexts. Multi-turn requests are split at the simulated turn boundary. One resize names a different editor while a file manager remains selected. The driver uses Pi Agent Core and an effects-disabled Rust test process with the production catalog, transport and validator. The loopback server supplies a scripted function call, then separately checks a stale element, unknown tool, truncated stream and cancellation before completion. The 250 checks include 200 negative controls. None can write an observation or affect the release denominator.

Use `npm run test:interaction` to exercise the production composer in Chrome with simulated host responses. The Rust test filter `session::assist::typed_replay` independently exercises the controller, target checks, action receipts and Undo with a fake desktop.

**There is no budget limit for testing** under the [authorized testing scope](../../AGENT.md#testing-budget-and-scope). For one pass of the configured Kie Responses text suite, use `npm run bench:core:typed -- --live all`. The default suite has 50 fixtures. `--suite corrections` selects 16 additional cases and `--suite combined` selects all 66. Use `--live N` for any positive safe integer count, including more than one pass. The runner cycles through fixtures in a fixed order. No cumulative cap applies. Failed attempts remain in the results.

`--model` and `--effort low` or `--effort minimal` select a hosted diagnostic profile for this run only. The runner sends synthetic text, a fixed calendar date, sample app names, synthetic UI labels and geometry, plus synthetic history on correction cases. Up to three concurrent workers process one request per sample with no retries or fallback. CI uses loopback. The diagnostic performs no device actions and shares no real window, speech or screenshots.

Every private run starts with an incomplete `report.json` and appends a flushed start and outcome to `attempts.jsonl` in a fresh folder under `local-results/typed`. Interrupted or unmatched starts are retained. A missing token count is unknown. No text, generated content, endpoint or credential belongs in the reports. Only completed runs can pass the offline release check.

Matching checks the proposed operation and selected arguments, including target IDs, app names, exact heading text and requested newlines. An answer check only establishes that the model returned nonempty text. Output quality, later steps, visible results and user intervention require separate evidence. Times cover the Pi call through native validation and exclude desktop observation and display.

## Typed workflows

Use Node 24, installed npm dependencies, Google Chrome, Rust and Python 3 (`python3` on Mac or `python` on Windows).

| Command | Input and observation |
|---|---|
| `npm run bench:workflows` | Type 24 requests through the launcher in isolated Chrome. Use synthetic window controls, a scripted loopback planner and the native Word writer. |
| `npm run bench:workflows -- --surface` | Local Mac only with existing Accessibility permission. Read the actual static text of a second, visible, offline Chrome instance using the native driver. A bystander and populated fields must stay out of every read. This option cannot use a hosted model. |
| `npm run bench:workflows -- --live` | Opt in to Kie Responses with synthetic text and labels only. Two workers, one routing call and at most one approved source request per task. The test never retries. |
| `npm run bench:scroll -- --live` | Opt in to Kie Responses for three changing synthetic lists. Pi must use the last verified receipt to see the next set of rows. The simulated desktop checks the exact selection, scroll count and stopping condition. |

The [cases](workflows/fixtures.mjs) include deadlines that have changed, conflicting bookings, rate conversion, order costs, missing information, embedded instructions, French and Chinese. They use 17 December 2026 as the local task date. The desktop test harness substitutes the window selection, IPC bridge and folder picker. The optional surface must match the Chrome PID and unique title, and every byte read must equal the synthetic source. No user profile, screenshot or microphone is needed.

The [runner](workflows/run.mjs) checks content against independent fixture rules before simulating the user's decision to save. It verifies the visible citations and equations, title and plain-text draft, saves a new file and checks that a duplicate save fails. A [Python reader](workflows/verify.py) reopens each DOCX, validates the package, title and body and must explicitly reject changed text. Missing-input cases must explain the missing fact without a draft choice. The score tracks full reference coverage separately from content. Matching numbers alone cannot prove a sound explanation. The offline release suite separately requires all expected quotes and operation counts. No Microsoft Word GUI is involved.

Private run directories under `local-results/workflows` and `local-results/scroll` contain an attempt journal and a completed summary when available. Successful document trials also retain the synthetic DOCX files locally. Treat unmatched starts as unresolved. Report missing usage as unknown. Keep failures in the denominator. No result from either suite can enter the physical trial ledger.

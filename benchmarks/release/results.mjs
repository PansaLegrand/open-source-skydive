// Evidence is parsed only from fixed test programs. Never archive their output.
import { cases as coreTasks, corrections } from "../core/typed/cases.mjs";
import { fixtures as workflows } from "../core/workflows/fixtures.mjs";
import { journeys } from "../interaction/cases.mjs";

export const schema = 1;
export const required = {
  core: [
    "scroll::tests::a_small_wrong_way_move_or_out_of_range_sample_never_verifies_at_an_edge",
    "focus::tests::only_stable_foreground_evidence_settles_and_focus_never_resizes",
    "focus::tests::cancellation_stale_scope_and_takeover_never_reach_activation",
    "focus::tests::input_during_lookup_cannot_be_waited_out",
    "only_bounded_operations_can_receive_a_permit_and_risk_is_rechecked",
    "permit_binds_operation_and_controller_and_is_consumed_once",
    "driver::tests::native_and_fake_share_observation_contracts_and_reject_ambiguous_scope",
    "browser::list::tests::list_input_requires_fresh_target_and_readback_and_stop_wins",
    "browser::list::tests::bounded_scroll_and_non_submitting_filter_cannot_expand_scope",
    "browser::tests::browser_receipt_requires_fresh_same_tab_destination",
    "browser::tests::review_rejects_changed_target_duplicate_ids_and_late_stop",
    "replay_assist", "deterministic_mixed_replay",
    "all_takeover_paths_revoke_before_next_step",
    "document::tests::stop_before_dispatch_or_while_waiting_never_creates_twice",
    "document::tests::incomplete_stale_or_wrong_scope_cannot_prove_safety",
  ],
  desktop: [
    "session::handsfree::tests::compact_panel_holds_the_verified_final_until_review_and_retires_it_on_onset",
    "session::handsfree::activity::tests::no_words_or_device_data_in_activity_notifications",
    "voice::level::activity_is_transient_and_does_not_report_dc_as_speech",
    "session::handsfree::tests::speech_error_is_visible_after_open_and_cleared_by_a_new_turn_or_stop",
    "session::handsfree::tests::revoked_listener_cannot_claim_to_be_starting_or_listening",
    "agent::composition::offers_only_current_objects_and_rejects_replaced_authority",
    "session::composition::tests::interrupt_steer_style_and_resume_only_the_remaining_pages",
    "session::composition::tests::a_late_planner_reply_or_old_preview_cannot_consume_a_new_turn",
    "session::composition::tests::stop_at_each_commit_boundary_never_replays_a_write",
    "session::composition::tests::delayed_or_missing_readback_locks_every_operation_even_after_stop",
    "session::composition::tests::verifying_the_full_draft_detects_changed_bystanders_and_hidden_work",
    "session::studio::pi_cannot_forge_receipts_or_replay_a_change",
    "session::studio::publish::no_empty_stale_paused_or_unresolved_publications",
    "session::proposal::publish::tests::reviewed_sources_cannot_arm_writes_after_stop_or_when_evidence_is_missing",
    "agent::source::tests::read_only_answer_uses_exact_source_lines_and_rejects_foreign_fields",
    "agent::source::tests::source_authority_and_missing_evidence_are_distinct_from_ordinary_text",
    "agent::source::math::tests::chained_operations_bind_only_the_reviewed_quoted_amounts",
    "session::assist::typed_replay::scroll::ten_steps_require_ten_distinct_single_use_receipts_and_a_terminal_action",
    "session::assist::typed_replay::scroll::four_upward_steps_reveal_a_new_row_for_a_separate_selection",
    "session::assist::typed_replay::scroll::edge_interrupt_missing_receipt_and_late_stop_cannot_resume_the_scroll",
    "session::assist::typed_replay::scroll::stale_position_or_changed_object_blocks_the_next_and_final_scroll",
    "session::continuation::tests::a_question_misclassified_as_a_compound_launch_cannot_arm_by_itself",
    "session::assist::typed_replay::losing_selected_scope_is_not_an_invocation_only_grant",
    "session::assist::typed_replay::a_retired_receipt_cannot_publish_a_success_or_an_inverse",
    "session::assist::typed_replay::reconciling_a_missing_result_cannot_revive_an_earlier_undo",
    "session::assist::tests::consuming_the_review_cannot_extend_its_lifetime",
    "agent::registry::desktop::the_draft_function_requires_an_observed_opaque_buffer",
    "agent::registry::desktop::scoped_actions_never_offer_an_ambiguous_disabled_or_offscreen_id",
    "agent::tests::arguments::offscreen_or_disabled_guides_never_seed_a_followup",
    "session::assist::typed_replay::typed_correction_reorder_takeover_then_selection_and_scoped_undo",
    "session::assist::typed_replay::preview_takeover_late_stop_and_missing_focus_receipt_never_issue_resize",
    "session::assist::typed_replay::changed_or_superseded_review_never_redirects_the_old_window",
    "session::pi::registry::tests::registry_rejects_duplicate_names_unreviewed_risks_and_changed_schemas",
    "session::pi::registry::tests::browser_offer_and_binding_use_the_same_scoped_registration",
    "session::handsfree::tests::voice_window_consent_survives_onset_but_never_stop_or_retargeting",
    "launcher::tests::windows_indirect_browser_names_need_a_registered_family_and_unique_install",
    "session::continuation::tests::launch_waiter_is_retired_on_stop_mismatch_or_denied_scope",
    "agent::functions::tests::function_calls_require_one_complete_offered_item_and_strict_arguments",
    "agent::chat::tests::metadata_and_formatting_changes_cannot_change_a_proposal",
    "session::isolated::tests::only_fixed_filter_and_scroll_arguments_are_accepted",
    "agent::chat::tests::heartbeats_are_not_completion_or_authority",
    "agent::catalog::tests::pi_can_narrow_the_offered_decisions_but_cannot_expand_the_grant",
    "agent::catalog::tests::pi_follows_current_evidence_and_receipts_before_calling_the_model",
    "session::pi::tests::pi_requests_are_one_shot_and_stop_retires_the_waiter",
    "session::pi::tests::paused_step_needs_verification_and_cannot_survive_stop",
    "session::pi::tests::pi_cannot_replace_a_model_proposal_or_invent_tool_results",
    "session::window_task::tests::stop_denial_scope_loss_and_unknown_results_never_advance",
    "session::window_task::tests::fresh_permission_and_one_verified_step_allow_only_a_distinct_next_tool",
    "session::window_task::tests::verified_controller_receipt_is_consumed_once_and_keeps_the_entire_goal",
    "session::window_task::tests::denied_readback_stays_locked_even_if_a_late_completion_arrives",
    "session::routine::tests::ordinary_launch_is_automatic_but_partial_fulfilment_is_not",
    "session::routine::tests::only_current_bound_tools_run_without_a_prompt",
    "session::routine::tests::no_provider_grant_for_critical_actions_or_draft_text",
    "session::window_task::tests::follow_up_stops_on_physical_input_or_unavailable_monitor",
    "session::document::tests::stop_blocks_dispatch_and_pending_receipts_do_not_replay",
    "session::focus::tests::foreground_hint_is_local_until_chosen_and_retains_the_handoff",
    "session::focus::tests::stale_selection_never_attaches_a_bystander",
    "session::focus::tests::selected_return_needs_the_exact_invocation_and_current_review",
    "session::continuation::tests::changed_controls_discard_the_first_guide_and_replan_once",
    "session::continuation::tests::stop_scope_loss_missing_results_and_repeated_drift_never_continue",
    "session::continuation::tests::only_verified_launch_and_one_exact_review_can_continue",
    "session::continuation::tests::changed_request_expiry_stop_and_late_completion_retire_continuation",
    "session::assist::tests::cancellation_precedes_a_delayed_worker_for_100_trials",
    "session::assist::reference::tests::reordered_guide_follows_the_item_without_moving_dispatch_authority",
    "session::handsfree::tests::onset_interrupts_before_receiving_worker_is_scheduled",
    "session::handsfree::tests::completed_guide_is_only_a_constraint_for_the_next_voice_or_typed_request",
    "session::handsfree::tests::spoken_window_requires_a_current_review_and_is_revoked_by_onset_or_blur",
    "session::copies::tests::synthetic_sales_draft_survives_word_readback",
    "session::copies::tests::image_answer_requires_separate_fresh_draft_and_save_choices",
    "agent::tests::message_drafts_have_no_delivery_or_approval_fields",
    "agent::tests::vision_catalog_excludes_every_effect_even_with_valid_arguments",
    "agent::reasoning::tests::an_unmet_condition_ends_planning_without_reading_the_target",
    "agent::reasoning::tests::evidence_directs_the_next_step_and_rechecks_all_conditions",
    "agent::reasoning::tests::missing_changed_repeated_or_excess_checks_and_stop_cannot_act",
    "agent::tests::link_proposals_require_current_isolated_page",
    "agent::tests::calendar_context_is_optional_and_handles_leap_days_and_new_year",
  ],
};

export function rust(output, expected) {
  const cases = [...output.matchAll(/^test ([\w:]+) \.\.\. (ok|FAILED|ignored)\b/gm)];
  const passed = cases.filter(m => m[2] === "ok").map(m => m[1]);
  const missing = expected.filter(name => !passed.includes(name));
  const failed = cases.filter(m => m[2] === "FAILED").map(m => m[1]);
  return { ok: passed.length > 0 && !missing.length && !failed.length,
    passed: passed.length, ignored: cases.length - passed.length - failed.length,
    failures: failed, missing, cases: passed.sort() };
}

export function javascript(output) {
  const total = field => Number(output.match(new RegExp("^# " + field + " (\\d+)", "m"))?.[1]);
  const passed = total("pass"), todo = total("todo"), skipped = total("skipped");
  const guard = /^guard\s+second action executed 0\/25\s*$/m.test(output);
  const control = /^steer\s+second action executed 25\/25\s*$/m.test(output);
  const cases = [...output.matchAll(/^ok \d+ - (.+)$/gm)].map(m => m[1].trim())
    .filter(s => !s.includes("# TODO") && !s.includes("# SKIP")).sort();
  return { ok: passed > 0 && total("fail") === 0 && total("cancelled") === 0 &&
    total("tests") === passed + skipped + todo && guard && control && cases.length === passed,
    passed, todo, skipped, guard, control, cases };
}

export function webview(output) {
  const lines = output.split(/\r?\n/).filter(line => line.startsWith("pi_comparison="));
  const pair = lines[0]?.match(/^pi_comparison=7\/7 rust_us=(\d+) worker_us=(\d+)$/);
  if (lines.length !== 1 || !pair || !output.split(/\r?\n/).includes("pi_resume=verified") || !output.includes("Verified window isolation, dry-run launch routing"))
    return {ok:false};
  return {ok:true, piMatched:7, piResumed:true, referenceUs:Number(pair[1]), workerUs:Number(pair[2])};
}

// Require a completed offline sample in every mode. A live provider run
// measures different evidence and cannot substitute for these controls.
export function typedDiagnostic(output, commit) {
  const lines = output.split(/\r?\n/).filter(line => line.startsWith("{"));
  if (lines.length !== 1) return {ok:false};
  let report;
  try {
    report = JSON.parse(lines[0].slice(0,lines[0].lastIndexOf("}")+1));
  } catch { return {ok:false}; }
  const perMode = coreTasks.length + corrections.length;
  const modes = ["expected","wrong-id","unknown-tool","truncated","stop"];
  const expected = perMode * modes.length;
  if (report?.formatVersion !== 2 || report.head !== commit || report.live !== false ||
      report.input !== "typed" || report.surface !== "synthetic" || report.suite !== "combined" ||
      report.model !== "test" || report.complete !== true || report.pending !== 0 ||
      report.metered !== 0 || report.reportedTokens !== null ||
      !["requested","started","attempts","matched"].every(k=>report[k]===expected) ||
      Object.keys(report.checks??{}).length!==modes.length ||
      !modes.every(mode=>report.checks[mode]===perMode)) return {ok:false};
  return {ok:true,passed:expected, cases:modes};
}

// Independent of the loopback response generator. A literal answer cannot
// replace any of the checked calculations in the offline workload.
const expectedOperations = new Map([
  ["supply-total", 3],
  ["order-unit-cost", 2],
  ["category-share", 1],
  ["revised-invoice", 2],
  ["approved-expenses", 1],
  ["shipment-growth", 2],
  ["queue-decline", 2],
  ["stock-reconciliation", 3],
  ["settlement-gap", 2],
  ["room-conflict", 1],
  ["corrected-region", 1],
]);

export function offlineCalculations(id) {
  return expectedOperations.get(id) ?? 0;
}

export function documentReceipt({ status, stdout, signal, error }) {
  if (error || signal || typeof stdout !== "string") return null;
  if (status === 0 && stdout.trim() === "verified") return "verified";
  if (status === 2 && stdout.trim() === "text-mismatch") return "text-mismatch";
  return null;
}

// A first proposal cannot stand in for a document. Require an independent
// readback for every supported fixture and zero writes for missing inputs.
export function sourceWorkflows(output, commit) {
  const lines = output.split(/\r?\n/).filter(Boolean);
  if (lines[0]?.startsWith("Workflow diagnostic · ")) lines.shift();
  let report;
  try {
    report = JSON.parse(lines.pop());
  } catch {
    return { ok: false };
  }
  const count = workflows.length;
  const documents = workflows.filter(f => !f.missing).length;
  const invalid = workflows.filter(f => {
    const expected = `${f.id} complete ${f.quotes.length} ${offlineCalculations(f.id)}`;
    return lines.filter(line => line === expected).length !== 1;
  });
  if (report?.head !== commit || report.synthetic !== true || report.live !== false ||
      report.model !== "loopback" || report.complete !== true || report.metered !== 0 ||
      report.tokens !== null || report.requests !== 2 * count || report.requested !== count ||
      report.attempts !== count || report.passed !== count || report.documents !== documents ||
      report.fullyCited !== documents || report.withheld !== count - documents ||
      report.calculated !== expectedOperations.size || lines.length !== count || invalid.length)
    return { ok: false, missing: invalid.map(f => f.id) };
  return { ok: true, passed: count, documents, withheld: count - documents, cases: workflows.map(f => f.id) };
}

export function piTransport(output) {
  const lines = output.split(/\r?\n/);
  const receipts = lines.filter(line => line.startsWith("pi_transport="));
  const reports = lines.filter(line => line.startsWith("{"));
  if (reports.length !== 1 || receipts.length !== 1 || receipts[0] !== "pi_transport=6/6 requests=8")
    return {ok:false};
  let report;
  try { report = JSON.parse(reports[0]); } catch { return {ok:false}; }
  const cases = ["pages","find","correct","select","controls","vision"];
  if (!report?.ok || report.live !== false || report.model !== "loopback" || report.attempts !== 8 ||
      !Array.isArray(report.cases) || report.cases.length !== cases.length ||
      !cases.every((name,i) => report.cases[i]?.ok === true && report.cases[i].name === name &&
        report.cases[i].calls === (name === "controls" ? 3 : 1))) return {ok:false};
  const { firstUs, repeatUs, hostPeakBytes, workerBytes, binaryBytes } = report;
  if (![firstUs, repeatUs, workerBytes, binaryBytes].every(n => Number.isSafeInteger(n) && n > 0) ||
      !(hostPeakBytes === null || Number.isSafeInteger(hostPeakBytes) && hostPeakBytes > 0)) return {ok:false};
  return { ok:true, passed:cases.length, cases, firstUs, repeatUs, hostPeakBytes, workerBytes, binaryBytes };
}

export function interactions(output) {
  const cases = [...output.matchAll(/^ok [0-9]+ - (.+)$/gm)].map(m => m[1].trim());
  const names = Object.values(journeys);
  const missing = names.filter(name => cases.filter(value => value === name).length !== 1);
  const ok = !missing.length && cases.length === names.length &&
    ["fail", "cancelled", "skipped", "todo"].every(key => output.split(/\r?\n/).includes("# " + key + " 0")) &&
    output.split(/\r?\n/).includes("# pass " + names.length);
  return {ok, passed: names.length - missing.length, missing, cases:names.filter(n => !missing.includes(n))};
}

export const editorCases = {
  blank: ["EmptySettableUnknownEnablement", "EmptySettableCandidate"],
  unchanged: ["NoNewWindow"],
  populated: ["Nonempty"],
  duplicate: ["MultipleNewWindows"],
  replace: ["PriorSurfaceChanged"],
  readonly: ["NotWritable"],
};

export function editor(output) {
  const rows = output.split(/\r?\n/).filter(line => line.trim());
  const cases = [];
  let blankEvidence = null;
  for (const [id, allowed] of Object.entries(editorCases)) {
    const prefix = `b10_observe=${id} result=`;
    const matches = rows.filter(line => line.startsWith(prefix));
    const value = matches[0]?.slice(prefix.length);
    if (matches.length === 1 && allowed.includes(value)) {
      cases.push(id);
      if (id === "blank") blankEvidence = value;
    }
  }
  const missing = Object.keys(editorCases).filter(id => !cases.includes(id));
  return { ok: !missing.length && rows.length === cases.length, passed: cases.length,
    missing, cases, blankEvidence };
}

export function voice(output) {
  const rows = [...output.matchAll(/^fixture=([\w-]+) load_us=\d+ after_feed_ms=(\d+) onsets=\d+ words_match=(true|false) result=(true|false)/gm)];
  const expected = ["notes", "pages", "long-pages", "replace", "wider", "stop"];
  const exact = rows.filter(r => r[3] === "true").map(r => r[1]);
  return {
    ok: rows.length === expected.length && expected.every(id =>
      rows.some(r => r[1] === id && r[4] === "true")) &&
      output.includes("document verified=true, Stop latched=true."),
    passed: rows.filter(r => r[4] === "true").length, exact: exact.length,
    mismatches: expected.filter(id => !exact.includes(id)),
    afterFeedMs: Object.fromEntries(rows.map(r => [r[1], Number(r[2])])),
  };
}

export function compare(current, previous) {
  const fields = ["schema", "platform", "arch", "profile", "model", "protocol"];
  if (fields.some(f => current[f] !== previous[f]) || !Array.isArray(previous.suites) ||
      !previous.suites.length || previous.complete !== true)
    throw Error("Baseline must be complete and use the same schema, platform, architecture and profile.");
  const changes = [];
  for (const old of previous.suites) {
    const now = current.suites.find(s => s.id === old.id);
    const lost = (old.cases ?? []).filter(id => !now?.cases?.includes(id));
    const regressed = (old.status === "pass" && now?.status !== "pass") || lost.length > 0 ||
      (old.exact != null && now?.exact < old.exact);
    changes.push({ id: old.id, lost, regressed,
      deltaMs: now?.status === "pass" && old.status === "pass" ? now.ms - old.ms : null });
  }
  return changes;
}

export function markdown(r) {
  const rows = r.suites.map(s => {
    const delta = r.changes?.find(c => c.id === s.id);
    const detail = s.exact != null ? `${s.exact}/6 exact transcripts` :
      [s.passed != null && `${s.passed} passed`, s.blankEvidence, s.piMatched && `${s.piMatched}/7 Pi matches`, s.piResumed && "resumed after verification", s.ignored && `${s.ignored} ignored`,
       s.todo && `${s.todo} TODO`, s.skipped && `${s.skipped} skipped`, s.reason,
       s.missing?.length && `${s.missing.length} required receipts missing`].filter(Boolean).join(", ");
    return `| ${s.id} | ${s.kind} | ${s.status} | ${detail} | ${s.ms ?? "—"} | ${delta?.deltaMs ?? "—"} |`;
  });
  const regressions = r.changes?.filter(c => c.regressed).map(c => c.id) ?? [];
  return [
    `# Skydive ${r.version} · ${r.platform} ${r.arch}`, "",
    `**${r.complete ? r.ok ? "Requested checks passed" : "Checks failed" : "Incomplete"}** · ${r.commit.slice(0,12)}${r.dirty ? " (modified checkout)" : ""} · ${r.started}`,
    `Profile ${r.profile} · Node ${r.node} · OS ${r.os}`,
    ...(r.model ? [`Planner ${r.model} · ${r.protocol}`] : []),
    ...(r.baseline ? [`Compared with ${r.baseline.version} · ${r.baseline.commit.slice(0,12)}`] : []),
    "", "| Suite | Evidence | Status | Result | Wall ms | Δ ms |", "|---|---|---|---|---:|---:|", ...rows,
    ...(regressions.length ? ["", "Regressions or missing coverage in " + regressions.join(", ")] : []),
    "", "Times include process startup and any compilation. Compare like environments only.",
    "", "## Still requires independent evidence", "",
    ...r.manual.map(x => "- [ ] " + x), "",
    "No release gate or OSWorld score is awarded by this runner.", "",
  ].join("\n");
}

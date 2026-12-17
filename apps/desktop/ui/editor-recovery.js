// Render a native readiness result. Only the original, still-current review
// can recheck the editor or authorize a smaller, launch-only request.
export function showEditorRecovery(reply, originalTask, ui) {
  const { state, $, invoke, status, controls, resize, hasVoice, stopAll, choice, cleanReview, requestPlan, applyLaunch } = ui;
  const { id, review, plan } = reply;
  const problem = review.blocker;
  const original = $("request").value;
  const task = state.voiceDraft || original.trim();
  const generation = state.epoch;
  const app = review.target;
  if (!task || task !== originalTask || !app || app !== plan.app || plan.kind !== "create_document" ||
      review.kind !== "create" || reply.automatic || state.image || state.session.turn_id !== id ||
      state.smokeMode || hasVoice()) return stopAll("The document request changed. Please ask again.");

  const permissions = [];
  let reason;
  switch (problem.kind) {
    case "mac_access":
      if (problem.accessibility) permissions.push(["Accessibility", "accessibility"]);
      else if (problem.input) permissions.push(["Input Monitoring", "input"]);
      reason = problem.accessibility
        ? "Allow Accessibility for this copy of Skydive, then recheck. This can also enable interruption with your keyboard or pointer."
        : problem.input ? "Global stop is still unavailable. Check Input Monitoring so you can interrupt Skydive." : "";
      break;
    case "pages_automation":
      reason = "Skydive needs Automation access to create and verify an unsaved document in " + app + ".";
      permissions.push(["Pages Automation", "pages"]);
      break;
    case "editor_running":
      reason = "This editor is already running. Skydive can only verify a new document here when it starts the editor.";
      break;
    case "editor_identity":
      reason = "Skydive couldn’t verify a single supported copy of " + app + ". Check which copy is running.";
      break;
    case "input_unavailable":
      reason = "Skydive couldn’t check whether you took over the keyboard or pointer. Check input access before continuing.";
      break;
    default:
      return stopAll("The editor is unavailable. Your request is still here.");
  }
  if (!reason || (permissions.length && state.session.capabilities.platform !== "macos"))
    return stopAll("Editor access unverified.");

  state.scopeReview = "editor_access";
  state.proposalId = id;
  $("sharing").hidden = true;
  $("review").hidden = false;
  $("heading").textContent = permissions.length ? "Access needed to create in " + app : "Check " + app;
  const note = typeof review.explanation === "string" ? review.explanation : "";
  $("body").textContent = (note || reason) + (plan.body ? "\n\nDraft\n" + plan.body : "");
  const running = problem.kind === "pages_automation";
  $("details").textContent = (note ? reason + " " : "") + (running
    ? app + " is running. No document was created. Dismiss the file picker if open. "
    : "Nothing opened or changed. ") +
    "Rechecking is local. Once ready, the agent uses the approved editor and operation states to create one unsaved document.";
  const current = () =>
    generation === state.epoch && state.scopeReview === "editor_access" &&
    state.proposalId === id && id === state.session.turn_id &&
    original === $("request").value && !state.session.private && !state.image && !hasVoice() &&
    !state.busy && !state.planning && !state.issuing && !state.hiddenComposer &&
    state.livePhase === "idle" && state.session.pending_reconciliation_id == null;
  let asking = false;
  for (const [name, permission] of permissions) {
    choice("Review " + name, async () => {
      if (asking || !current()) return;
      asking = true;
      const help = "In System Settings → Privacy & Security → " +
        (permission === "pages" ? "Automation" : name) + ", check this copy of Open Source Skydive. Then return here.";
      status(help);
      try {
        await invoke("request_assist_permission", { permission });
        if (current()) status(help);
      } catch {
        if (current()) status("Access is still unconfirmed. " + help, true);
      } finally {
        asking = false;
      }
    }, permission === permissions[0][1]);
  }
  choice("Recheck and create", () => {
    if (asking || !current()) return;
    cleanReview();
    return requestPlan(task, ++state.epoch, null, null, null, { id, kind: "create" });
  }, !permissions.length);
  if (!running) choice("Open " + app + " only", () => {
    if (asking || !current()) return;
    return applyLaunch(id, { appName: app, reviewedTask: task, launchOnly: true });
  });
  choice("Cancel", () => current() && stopAll("Cancelled. Your request is still here."));
  status("Review expires in one minute. You can edit the request at any time.");
  controls();
  resize();
}

// Rust binds the original request, site and literal terms. The WebView
// returns only the turn ID. No click is required when access is available.
export function runSiteSearch(reply, task, ui) {
  const { state, $, invoke, controls, status, resize, hasVoice, stopAll, choice, applyLaunch } = ui;
  const { id, plan } = reply;
  const { host, query } = plan.tool;
  const draft = $("request").value;
  const { epoch, session } = state;
  const current = () =>
    epoch === state.epoch && id === state.proposalId && id === state.session.turn_id &&
    draft === $("request").value && task === (state.voiceDraft || draft.trim()) &&
    !state.issuing && !state.busy && !state.image && !hasVoice() && !state.assisting &&
    ((!state.hiddenComposer && (!document.hidden || !!state.voiceDraft)) || state.yieldedByAssist) && !state.session.private &&
    state.livePhase === "idle" && state.session.controller_state === "idle" &&
    state.session.pending_reconciliation_id == null && state.session.planner_connected;

  if (!task || !host || !query || reply.automatic !== "search" || state.smokeMode ||
      session.capabilities.platform !== "macos" || !current())
    return stopAll("The search is unavailable or the request changed. No search was sent.");

  const run = () => applyLaunch(id, { search: { host, query } });
  if (session.capabilities.global_stop) return run();

  // Only an unavailable OS capability needs setup. A focus event must
  // never submit a pending request, even after access has been restored.
  state.scopeReview = "search";
  $("sharing").hidden = true;
  $("heading").textContent = "Global stop needed to search " + host;
  $("body").textContent = query;
  $("details").textContent =
    "Skydive needs to detect interruptions. Recheck if you have allowed Accessibility or review Input Monitoring in System Settings.";
  status("Nothing sent to the site. Recheck within one minute to run this search.");
  let pending = false;
  const waiting = () => current() && state.scopeReview === "search" && !state.planning;
  choice("Review Input Monitoring", async () => {
    if (pending || !waiting()) return;
    pending = true;
    try {
      await invoke("request_assist_permission", { permission: "input" });
    } catch {
      if (waiting()) status("Check Input Monitoring in System Settings, then return here.");
    } finally {
      pending = false;
    }
  });
  choice("Recheck and search", async () => {
    if (pending || !waiting()) return;
    pending = true;
    const fresh = await invoke("session_status").catch(() => null);
    pending = false;
    if (!waiting()) return;
    if (!fresh || fresh.turn_id !== id || fresh.private || fresh.listening ||
        fresh.starting_voice || fresh.stopping_voice || fresh.assisting ||
        fresh.controller_state !== "idle" || fresh.pending_reconciliation_id != null ||
        !fresh.planner_connected || fresh.model !== session.model || fresh.protocol !== session.protocol ||
        fresh.capabilities?.platform !== "macos")
      return stopAll("The session changed. Ask for the search again.");
    state.session = fresh;
    if (fresh.capabilities.global_stop) return run();
    status("Global stop is still unavailable. If macOS asks for a restart, reopen Skydive and ask again.");
  }, true);
  controls();
  resize();
}

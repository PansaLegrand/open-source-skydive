// Native previews remain bound to the original turn through completion.
export function bindAssistPanel(
  { state, $, invoke, status, renderStatus, controls, resize, hasVoice, stopAll },
  { cleanReview, idleMessage, targetLabel, requestPlan, submit, speaker, revealDecision, onTurnSettled },
) {
  let assistToken = null;
  let nextGrant = null;
  let settlingAssist = false;
  let assistStartedAt = -1;
  let assistTicket = 0;
  let assistDraft = null;
  let inlineAction = false;

  function retireAssist() {
    ++assistTicket;
    state.assisting = inlineAction = false;
    assistToken = nextGrant = null;
  }

  function cancelAssist() {
    nextGrant = null;
    if (!inlineAction && $("assist-panel").hidden) return false;
    const active = state.assisting;
    retireAssist();
    assistView(false);
    return active;
  }

  function yielded({ payload }) {
    if (
      (state.assisting && payload > assistStartedAt && (assistToken === null || assistToken === payload)) ||
      (state.issuing && payload === state.session.turn_id)
    ) {
      state.hiddenComposer = true;
      state.yieldedByAssist = true;
    }
  }

  function assistView(open) {
    if (!open && assistDraft) {
      assistDraft = null;
      $("assist-entry").value = "";
      $("assist-effect").textContent = "";
    }
    const reviewing = !!assistDraft;
    const resizeOnly =
      state.session.capabilities.platform === "windows" && !state.session.capabilities.accessibility;
    $("assist-entry").readOnly = reviewing;
    $("assist-run").textContent = reviewing ? "Run once" : "Ask model";
    $("assist-effect").hidden = !reviewing;
    $("assist-scope").hidden = reviewing;
    $("assist-actions").hidden = reviewing;
    $("undo-change").hidden = resizeOnly;
    for (const id of ["assist-example", "assist-divider"])
      $(id).hidden = reviewing || state.session.capabilities.platform === "windows";
    $("assist-panel").hidden = !open;
    if (open) document.body.dataset.assist = "open";
    else delete document.body.dataset.assist;
    $("assist-target").textContent = targetLabel();
    $("assist-back").textContent = state.assisting ? "End Assist" : reviewing ? "Discard review" : "Back";
    $("assist-entry").disabled = state.assisting;
    for (const b of $("assist-panel").querySelectorAll("button:not(#assist-back)"))
      b.disabled = state.assisting || (reviewing && b.id !== "assist-run");
    $("mode").textContent = open
      ? "Local Assist"
      : state.session.selected_window
        ? "Guide · " + state.session.selected_window.app_name
        : "Model setup";
    controls();
    resize();
  }

  async function enterAssist(review = null, sample = false) {
    if (state.busy || state.issuing || state.planning || state.livePhase !== "idle" || state.assisting)
      return;
    if (!state.session.selected_window) return status("Pick a test window first, then choose Assist.");
    const c = state.session.capabilities;
    const windows = c.platform === "windows";
    const resizeOnly = windows && !c.accessibility;
    if (windows && !c.global_stop)
      return status("Return to an accessible desktop with global Stop available.", true);
    if (!windows && c.platform !== "macos") return status("Assist is unavailable on this platform.", true);
    if (!windows && (!c.accessibility || !c.global_stop))
      return status(
        "Check Accessibility in System Settings first. If global Stop is still unavailable, check Input Monitoring.",
        true,
      );
    if (review) {
      // Keep the native Guide turn alive until Run once. Explicit Stop and
      // Discard still retire its one-use review on the native side.
      if (
        resizeOnly ||
        state.image ||
        review.turn !== state.proposalId ||
        review.turn !== state.session.turn_id
      )
        return status("This review has expired. Request a new guide.", true);
      cleanReview();
      assistDraft = review;
    } else if (!(await stopAll(""))) return;
    $("config").hidden = true;
    $("credentials").reset();
    $("assist-entry").value = review?.effect ?? (sample ? "Toggle Show details" : "");
    if (review) {
      $("assist-effect").textContent = review.effect;
      status("Check the target and change. Run once previews this exact action. Discard to start over.");
      assistView(true);
      return;
    }
    if (resizeOnly) {
      $("assist-scope").textContent =
        "Change the width of one standard window by 80 pixels. Keep the window on one display and exit full screen or maximize mode first.";
      $("assist-entry").placeholder = "Wider, Narrower or Undo resize";
      status("Use a local resize button or ask the model for a proposal.");
      assistView(true);
      $("assist-entry").focus();
      return;
    }
    if (windows) {
      $("assist-scope").textContent =
        "Use a local File Explorer list to find and select a file. The app checks its identity again before selection.";
      $("assist-entry").placeholder = "Find the second report";
    }
    status("Ask the model for a proposal or use a local window button.");
    assistView(true);
    $("assist-entry").focus();
  }

  // None of the proposal arguments are returned by the renderer. The native
  // session accepts only the current review or a fixed window shortcut.
  async function beginAssist(
    shortcut,
    inline = false,
    expectedTurn = state.session.turn_id,
    suggested = false,
    planNext = false,
    action = "",
  ) {
    speaker.cancel();
    if (
      state.assisting ||
      (!inline && $("assist-panel").hidden) ||
      (!suggested && !state.session.selected_window)
    )
      return;
    inlineAction = inline;
    if (assistDraft && (shortcut || expectedTurn !== assistDraft.turn))
      return stopAll("Review changed. Request a new guide.");
    settlingAssist = false;
    nextGrant = planNext
      ? {
          draft: $("request").value,
          goal: state.voiceDraft || $("request").value.trim(),
          epoch: state.epoch,
        }
      : null;
    assistStartedAt = expectedTurn;
    const ticket = ++assistTicket;
    state.assisting = true;
    assistToken = null;
    const handoff = suggested
      ? "Returning to the original window…"
      : "Focus the selected window within 20 seconds if needed. Move the pointer during preview to stop.";
    status(action ? action + " · " + handoff : handoff);
    if (inline) controls();
    else assistView(true);
    try {
      const id = await invoke("start_assist", {
        shortcut,
        expectedTurn,
      });
      if (ticket === assistTicket) assistToken = id;
    } catch (err) {
      if (ticket !== assistTicket) return;
      state.assisting = false;
      assistToken = null;
      nextGrant = null;
      if (assistDraft) await stopAll("");
      else if (!inline) assistView(true);
      inlineAction = false;
      controls();
      status(err, true);
      revealDecision();
      if (!assistDraft && state.voiceDraft) void onTurnSettled?.(state.session.turn_id);
    }
  }

  async function assistUpdate({ payload }) {
    if (
      !state.assisting ||
      settlingAssist ||
      !payload ||
      payload.token <= assistStartedAt ||
      payload.token < state.session.turn_id ||
      (assistToken !== null && payload.token !== assistToken)
    )
      return;
    if (payload.phase === "done" || payload.phase === "error") {
      const ticket = ++assistTicket;
      settlingAssist = true;
      const grant = nextGrant;
      nextGrant = null;
      const current = await invoke("session_status").catch(() => null);
      if (ticket !== assistTicket) return;
      state.assisting = false;
      assistToken = null;
      if (current) state.session = current;
      renderStatus();
      if (!inlineAction)
        assistView(
          !assistDraft && !state.session.pending_reconciliation_id && !!state.session.selected_window,
        );
      inlineAction = false;
      controls();
      if (
        grant &&
        payload.phase === "done" &&
        current?.next_step_ready &&
        payload.token === current.turn_id &&
        !current.pending_reconciliation_id &&
        grant.epoch === state.epoch &&
        grant.draft === $("request").value &&
        !state.image &&
        !hasVoice()
      ) {
        return requestPlan(grant.goal, ++state.epoch, null, payload.token);
      }
      if ((payload.phase === "done" || payload.phase === "error") && current && !current.pending_reconciliation_id) {
        void onTurnSettled?.(current.turn_id);
      }
    }
    status(payload.message, payload.phase === "error");
    // When a handoff fails, keep the user's new foreground window in front.
    // The symbol offers the error details without stealing focus.
    if (payload.phase === "error" && !state.hiddenComposer) revealDecision();
  }

  function sampleSetup(caps) {
    const show = !!caps;
    $("sample-setup").hidden = !show;
    if (show) {
      document.body.dataset.setup = "open";
      $("grant-input").closest(".permission").hidden = !caps.accessibility || caps.global_stop;
      for (const [id, granted, title] of [
        ["grant-accessibility", caps.accessibility, "Accessibility"],
        ["grant-input", caps.global_stop, "Input Monitoring"],
      ]) {
        $(id).disabled = granted;
        $(id).textContent = granted ? "Allowed ✓" : "Request " + title;
      }
      $("mode").textContent = "Sample setup";
    } else {
      delete document.body.dataset.setup;
    }
    controls();
    resize();
  }

  for (const permission of ["accessibility", "input"]) {
    $("grant-" + permission).onclick = async () => {
      const button = $("grant-" + permission);
      button.disabled = true;
      const name = permission === "accessibility" ? "Accessibility" : "Input Monitoring";
      $("sample-advice").textContent =
        "If no prompt appears, go to Privacy & Security → " + name + " in System Settings.";
      try {
        await invoke("request_assist_permission", { permission });
      } catch {
        $("sample-advice").textContent = "Use System Settings → Privacy & Security → " + name + ".";
      } finally {
        button.disabled = false;
      }
    };
  }
  $("sample-back").onclick = () => {
    sampleSetup(null);
    renderStatus();
    idleMessage();
  };
  $("sample-practice").onclick = async () => {
    $("sample-back").click();
    if (invoke) await invoke("show_practice").catch(() => {});
  };
  $("sample-recheck").onclick = () => {
    $("sample-back").click();
    $("sample")?.click();
  };

  if ($("sample"))
    $("sample").onclick = async () => {
    if (
      state.busy ||
      state.issuing ||
      state.planning ||
      state.assisting ||
      state.livePhase !== "idle" ||
      state.image ||
      state.session.selected_window
    )
      return;
    if (!(await stopAll(""))) return;
    if (!state.session.capabilities.accessibility || !state.session.capabilities.global_stop) {
      $("config").hidden = true;
      $("credentials").reset();
      sampleSetup(state.session.capabilities);
      return;
    }
    const ticket = ++state.epoch;
    state.busy = true;
    controls();
    status("Opening the local sample…");
    let opened = false;
    try {
      const next = await invoke("try_sample", { expectedTurn: state.session.turn_id });
      if (ticket !== state.epoch) return;
      state.session = next;
      opened = true;
    } catch (err) {
      if (ticket !== state.epoch) return;
      status(err, true);
      const next = await invoke("session_status").catch(() => null);
      if (next && ticket === state.epoch) state.session = next;
    } finally {
      state.busy = false;
      renderStatus();
      controls();
    }
    if (opened && ticket === state.epoch) await enterAssist(null, true);
  };

  if ($("assist")) $("assist").onclick = () => enterAssist();
  $("assist-back").onclick = () => stopAll("Local Assist ended.");
  $("assist-form").onsubmit = (e) => {
    e.preventDefault();
    const command = $("assist-entry").value.trim();
    if (!command) return;
    if (assistDraft) return beginAssist(null);
    assistView(false);
    $("request").value = command;
    void submit();
  };
  for (const b of $("assist-panel").querySelectorAll("[data-do]")) {
    b.onclick = () => beginAssist(b.dataset.do);
  }

  return {
    assistView,
    enterAssist,
    beginAssist,
    assistUpdate,
    sampleSetup,
    retireAssist,
    cancelAssist,
    yielded,
  };
}

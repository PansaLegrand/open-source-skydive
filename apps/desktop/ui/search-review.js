// The native host retains the original task, destination and one-use grant.
// Reviewing access or refreshing the status never contacts the website.
export function showSearchReview(reply, task, ui) {
  const { state, $, invoke, controls, status, resize, hasVoice, stopAll, choice, applyLaunch } = ui;
  const { id, plan } = reply;
  const { host, query } = plan.tool;
  const draft = $("request").value;
  const { epoch, session } = state;
  if (
    !task || task !== (state.voiceDraft || draft.trim()) || !host || !query ||
    state.image || hasVoice() || reply.automatic || state.smokeMode ||
    session.private || session.turn_id !== id || session.capabilities.platform !== "macos"
  )
    return stopAll("Ask for the search again in a new task.");

  state.scopeReview = "search";
  $("sharing").hidden = true;
  $("body").textContent = query;
  let pending = false;
  const current = () =>
    epoch === state.epoch && id === state.proposalId && id === state.session.turn_id &&
    state.scopeReview === "search" && draft === $("request").value &&
    !state.planning && !state.issuing && !state.busy && !state.image && !hasVoice() &&
    !state.hiddenComposer && !state.session.private && state.livePhase === "idle";

  function render() {
    $("actions").replaceChildren();
    if (state.session.capabilities.global_stop) {
      $("heading").textContent = "Search " + host + "?";
      $("details").textContent =
        "Allow a search on " + host + " in a separate signed-out Chrome window. " + session.model +
        " chooses each step using your request, approved terms and basic control states. Up to eight actions and a result review. No page text or screenshots.";
      const submit = choice("Search once", () => {
        if (!current() || pending || !state.session.capabilities.global_stop) return;
        return applyLaunch(id, { reviewedTask: task, search: true });
      }, true);
      // Enter normally clicks on keydown. Its matching keyup would look
      // like a new user action to the native takeover monitor. Activate
      // on release instead, just like the native Space and pointer paths.
      let pressed = false;
      submit.onkeydown = event => {
        if (event.key !== "Enter") return;
        event.preventDefault();
        if (!event.repeat) pressed = current() && !event.isComposing;
      };
      submit.onblur = () => { pressed = false; };
      submit.onkeyup = event => {
        if (event.key !== "Enter") return;
        event.preventDefault();
        const active = pressed && document.activeElement === submit && document.hasFocus();
        pressed = false;
        if (active && !event.isComposing && submit.isConnected && current()) submit.click();
      };
      status("After approving, leave the pointer still. Moving or typing stops the search. Approval expires in one minute.");
    } else {
      $("heading").textContent = "Global stop needed to search " + host;
      $("details").textContent =
        "Skydive needs to detect mouse and keyboard interruptions. If you already granted Accessibility, recheck access. Otherwise you can grant Input Monitoring in System Settings → Privacy & Security.";
      status("Nothing sent to the site. You have one minute to recheck this request.");
      choice("Review Input Monitoring", async () => {
        if (pending || !current() || state.session.capabilities.global_stop) return;
        pending = true;
        try {
          await invoke("request_assist_permission", { permission: "input" });
        } catch {
          if (current()) status("Check Input Monitoring in System Settings, then return here.");
        } finally {
          pending = false;
        }
      }, true);
      choice("Recheck access", async () => {
        if (pending || !current() || state.session.capabilities.global_stop) return;
        pending = true;
        const fresh = await invoke("session_status").catch(() => null);
        pending = false;
        if (!current()) return;
        if (
          !fresh || fresh.turn_id !== id || fresh.private || fresh.listening ||
          fresh.starting_voice || fresh.stopping_voice || fresh.assisting ||
          fresh.controller_state !== "idle" || fresh.pending_reconciliation_id != null ||
          !fresh.planner_connected || fresh.model !== session.model || fresh.protocol !== session.protocol ||
          fresh.capabilities?.platform !== "macos"
        ) return stopAll("The session changed. Ask for the search again.");
        state.session = fresh;
        if (fresh.capabilities.global_stop) render();
        else status("Global stop is still unavailable. If macOS asks for a restart, reopen Skydive and ask again.");
      });
    }
    choice("Cancel", () => current() && stopAll("Cancelled. No search was sent."));
    controls();
    resize();
  }
  render();
}

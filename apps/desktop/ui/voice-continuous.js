// Persistent continuous hands-free controller (enabled by default once the
// user clicks the microphone; opt-out persisted in localStorage). Auto-rearms
// listening after completed spoken turns, including when focus moved to the
// target app, until explicit Stop, Mute, Escape, typing, private mode or error.
const STORAGE_KEY = "skydive.continuous-voice.v1";

export function createContinuousVoice(
  { state, $, invoke, renderStatus, controls, resize, hasVoice },
  { hasLocalDraft, voiceEngine, startMic, reviewFirst },
) {
  let active = false;
  const box = $("continuous-voice");
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (box) box.checked = saved !== "0";
  } catch {
    // Ignore restricted storage contexts.
  }
  const enabled = () => !!box?.checked;
  box?.addEventListener("change", () => {
    try {
      localStorage.setItem(STORAGE_KEY, enabled() ? "1" : "0");
    } catch {
      // Ignore restricted storage contexts.
    }
    if (!enabled()) active = false;
  });

  function disarm() {
    active = false;
  }

  function armFor(session) {
    active = enabled() && !session.private && !reviewFirst?.();
  }

  // Allow hands-free to stay live when Assist or an app handoff moved focus
  // to the target app (distinct from manual Collapse Skydive).
  function allowsBackground() {
    return active && enabled() && !reviewFirst?.() && (!state.hiddenComposer || !!state.yieldedByAssist);
  }

  async function maybeResume(expectedTurn) {
    if (!active || !enabled()) return false;
    const generation = state.epoch;
    const revision = state.speechRevision;
    await new Promise((resolve) => setTimeout(resolve, 0));
    if (hasLocalDraft()) {
      active = false;
      return false;
    }
    const backgroundOk = allowsBackground();
    if (
      !active ||
      !enabled() ||
      generation !== state.epoch ||
      revision !== state.speechRevision ||
      (!backgroundOk && (state.hiddenComposer || document.hidden)) ||
      state.planning ||
      state.issuing ||
      state.busy ||
      state.assisting ||
      state.proposalId != null ||
      state.speechReview ||
      state.scopeReview ||
      state.documentReview ||
      hasVoice() ||
      !voiceEngine()
    )
      return false;
    const fresh = await invoke("session_status").catch(() => null);
    if (
      !active ||
      !enabled() ||
      generation !== state.epoch ||
      revision !== state.speechRevision ||
      !fresh ||
      fresh.turn_id < state.session.turn_id ||
      (Number.isSafeInteger(expectedTurn) && fresh.turn_id < expectedTurn) ||
      fresh.listening ||
      fresh.starting_voice ||
      fresh.stopping_voice ||
      fresh.private ||
      fresh.assisting ||
      fresh.controller_state !== "idle" ||
      fresh.pending_reconciliation_id != null ||
      fresh.voice_error ||
      !fresh.planner_connected ||
      hasLocalDraft()
    )
      return false;
    state.session = fresh;
    if (!(await startMic(fresh))) return false;
    const armed = await invoke("session_status").catch(() => null);
    if (armed && armed.turn_id >= state.session.turn_id) state.session = armed;
    renderStatus();
    controls();
    resize();
    return !!state.session.listening || !!state.session.starting_voice;
  }

  return { disarm, armFor, allowsBackground, maybeResume };
}

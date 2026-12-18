// Persistent opt-in continuous hands-free controller. Auto-rearms listening
// after completed spoken turns, including when Assist yielded focus to the
// target app, until explicit Stop, Mute, Escape, typing, private mode or error.
const STORAGE_KEY = "skydive.continuous-voice.v1";

export function createContinuousVoice(
  { state, $, invoke, renderStatus, controls, resize, hasVoice },
  { hasLocalDraft, voiceEngine, startMic },
) {
  let active = false;
  const box = $("continuous-voice");
  try {
    if (box && localStorage.getItem(STORAGE_KEY) === "1") box.checked = true;
  } catch {
    // Ignore restricted storage contexts.
  }
  const enabled = () => !!box?.checked;
  box?.addEventListener("change", () => {
    try {
      if (enabled()) localStorage.setItem(STORAGE_KEY, "1");
      else localStorage.removeItem(STORAGE_KEY);
    } catch {
      // Ignore restricted storage contexts.
    }
    if (!enabled()) active = false;
  });

  function disarm() {
    active = false;
  }

  function armFor(session) {
    active = enabled() && !session.private;
  }

  // Allow hands-free to stay live when Assist yielded the composer to let
  // the target app receive input (distinct from manual Collapse Skydive).
  function allowsBackground() {
    return active && enabled() && !!state.yieldedByAssist;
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

import { localSpeaker } from "./speech-output.js";
import { windowTitle } from "./sources-panel.js";

export function currentSpeechCard(snapshot) {
  const card = snapshot?.speech_card;
  if (
    !card ||
    !snapshot.listening ||
    !Number.isSafeInteger(card.turn) ||
    card.turn !== snapshot.turn_id ||
    typeof card.text !== "string" ||
    !card.text.trim() ||
    !card.route
  )
    return null;
  if (!["ask", "input_error"].includes(card.route.kind)) return null;
  return card;
}

function speechWindowOf(snapshot) {
  const { id, pid, title, app_name } = snapshot?.selected_window || {};
  if (
    !Number.isSafeInteger(id) ||
    id <= 0 ||
    !Number.isSafeInteger(pid) ||
    pid <= 0 ||
    typeof title !== "string" ||
    !title.trim() ||
    typeof app_name !== "string" ||
    !app_name.trim()
  )
    return null;
  // Copy only the identity shown at consent. Never pass a live WindowInfo
  // object (including bounds and focus state) back as the approved scope.
  return { id, pid, title, app_name };
}

function spokenHint(snapshot) {
  const hint = snapshot.previous_window;
  if (
    snapshot.selected_window ||
    !Number.isSafeInteger(hint?.token) ||
    hint.token <= 0 ||
    !(hint.remaining_ms > 0) ||
    !hint.app_name?.trim() ||
    !hint.title?.trim()
  )
    return null;
  return { token: hint.token, app_name: hint.app_name, title: hint.title };
}

function sameSpeechWindow(target, snapshot, completed = false) {
  if (target.token !== undefined) {
    const current = completed ? speechWindowOf(snapshot) : spokenHint(snapshot);
    return (
      !!current &&
      (completed || current.token === target.token) &&
      current.title === target.title &&
      current.app_name === target.app_name
    );
  }
  const current = speechWindowOf(snapshot);
  return (
    !!current &&
    current.id === target.id &&
    current.pid === target.pid &&
    current.title === target.title &&
    current.app_name === target.app_name
  );
}

function validSpeechReply(reply, target) {
  const { plan, marks, overlay_shown, assist_hint } = reply;
  if (!plan || assist_hint != null || !Array.isArray(marks)) return false;
  if (
    target &&
    plan.kind === "read_window" &&
    plan.source === "frame" &&
    reply.review?.local_scope === "guide"
  )
    return reply.review.kind === "frame" && !marks.length && !overlay_shown;
  if (plan.kind === "answer")
    return typeof plan.text === "string" && !!plan.text.trim() && !marks.length && !overlay_shown;
  if (
    !target ||
    plan.kind !== "guide_element" ||
    marks.length !== 1 ||
    ![plan.element_id, plan.label, plan.instruction].every((s) => typeof s === "string" && s.trim())
  )
    return false;
  const mark = marks[0];
  return (
    mark?.window_id === target.id &&
    mark.element_id === plan.element_id &&
    mark.label === plan.label &&
    mark.instruction === plan.instruction
  );
}

export function bindSpeaker({ $, invoke, resize }) {
  const speaker = localSpeaker(
    window.speechSynthesis,
    window.SpeechSynthesisUtterance,
    (turn, enable) => invoke("monitor_reply", { turn, enable }),
    (text) => {
      $("speaking").textContent = text;
      $("speaking").hidden = !text;
      resize();
    },
  );
  $("spoken-reply").onchange = () => {
    $("barge-in").disabled = !$("spoken-reply").checked;
    if ($("barge-in").disabled) {
      $("barge-in").checked = false;
      speaker.cancel();
    }
  };
  $("barge-in").onchange = () => speaker.cancel();
  window.addEventListener("pagehide", () => speaker.cancel());

  return speaker;
}

export function bindVoiceUI(
  { state, $, invoke, status, renderStatus, controls, resize, hasVoice, stopAll },
  { speaker, shell, hasLocalDraft, retireAssist, review, cards },
) {
  const { choice, cleanReview } = review;
  const { showProposal } = cards;
  let speechGuideEpoch = -1;
  let speechTaskEpoch = -1;
  let lastVoiceFinal = -1;
  let lastVoiceOnset = -1;
  let lastPresented = -1;
  let interimTimer;
  const voiceEngine = () => state.session.voice_engine?.trim() || "";
  const noVoice = () =>
    state.session.capabilities.platform === "windows"
      ? "Type a request, or keep ggml-base.bin beside the app and reopen Skydive to enable local voice."
      : "Local voice is unavailable. Type your request instead.";

  function voiceError(message) {
    // Keep a background failure visible for the next explicit symbol click.
    // The native symbol signals the error without needing a focus round-trip.
    const reason =
      typeof message === "string" && message.trim() ? message.trim() : "Local speech could not start.";
    status(/\btyp(e|ing)\b/i.test(reason) ? reason : reason + " You can still type your request.", true);
    resize();
  }

  function clearVoiceError() {
    if ($("result").dataset.voiceTurn !== undefined) status("");
  }

  // Rehydrate only from a fresh native snapshot. A matching terminal event
  // can supply the same reason on older hosts. Neither path starts capture.
  function restoreVoiceError(fallback) {
    const s = state.session;
    const reason = s.voice_error ?? fallback;
    const failed = typeof reason === "string" && !!reason.trim();
    const previous = $("result").dataset.voiceTurn;
    if (previous !== undefined && (previous !== String(s.turn_id) || s.listening || s.starting_voice))
      clearVoiceError();
    if (
      (!failed && !s.stopping_voice) ||
      !acceptsSpeech("error", s.turn_id) ||
      s.listening ||
      s.starting_voice ||
      s.private ||
      s.assisting ||
      s.controller_state !== "idle" ||
      s.pending_reconciliation_id != null ||
      s.active_mark_count > 0 ||
      state.planning ||
      state.assisting ||
      state.issuing ||
      state.busy ||
      hasLocalDraft()
    )
      return false;
    // A missed terminal event can also leave a prior speech choice visible.
    // Retire only that choice, keeping the transcript available for editing.
    if (
      state.speechReview ||
      state.documentReview?.spoken ||
      (state.scopeReview === "launch" && state.voiceDraft && state.proposalId === lastVoiceFinal)
    )
      cleanReview();
    if (!$("review").hidden || state.proposalId != null) return false;
    clearInterim();
    if (failed) voiceError("Listening ended. " + reason.trim());
    else status("Listening ended.");
    $("result").dataset.voiceTurn = String(s.turn_id);
    return true;
  }

  function acceptsSpeech(phase, turn) {
    if (
      !Number.isSafeInteger(turn) ||
      turn < state.session.turn_id ||
      turn < lastVoiceOnset ||
      turn < lastVoiceFinal
    )
      return false;
    return (
      !["onset", "partial", "transcribing", "final", "listening"].includes(phase) || turn > lastVoiceFinal
    );
  }

  function beginSpokenTurn(turn, onset = false) {
    if (turn <= lastVoiceOnset) return;
    lastVoiceOnset = turn;
    ++state.epoch;
    retireAssist();
    state.planning = false;
    const keepText = onset && !!state.voiceDraft;
    cleanReview();
    // A false start still retires consent. Leave the prior wording editable,
    // never eligible for Enter, while we wait for a replacement.
    if (keepText) return;
    if (state.voiceDraft && !state.typedDraft && $("request").value === state.voiceDraft)
      $("request").value = "";
    state.voiceDraft = "";
  }

  function clearInterim() {
    clearTimeout(interimTimer);
    $("interim").hidden = true;
    $("interim-text").textContent = "";
  }

  // Activity is display-only. Never turn a level, noise or timeout into a
  // transcript, a sharing decision or an update to the current turn.
  const cues = {
    quiet: "Speak now. Pause when you finish.",
    low: "Very quiet input. Move closer to the microphone.",
    sound: "Sound detected. Speak now.",
    speech: "Speech detected. Pause when you finish.",
    transcribing: "Transcribing on this device…",
    unclear: "Incomplete speech · speak again",
    review: "Speech recognized…",
  };
  let quietTimer;
  let quietTurn = null;
  let stoppedThrough = -1;
  function hideActivity() {
    clearTimeout(quietTimer);
    quietTurn = null;
    $("voice-activity").hidden = true;
    $("voice-activity").textContent = "";
  }
  function renderActivity() {
    const s = state.session;
    const cue = $("voice-activity");
    if (
      !s.listening ||
      s.turn_id <= stoppedThrough ||
      s.stopping_voice ||
      s.private ||
      state.hiddenComposer ||
      state.planning ||
      state.issuing ||
      state.busy ||
      state.assisting ||
      hasLocalDraft() ||
      !$("review").hidden ||
      !$("interim").hidden ||
      currentSpeechCard(s)
    )
      return hideActivity();
    const activity = s.voice_activity ?? "quiet";
    if (typeof activity !== "string" || !Object.hasOwn(cues, activity)) return hideActivity();
    if (activity === "quiet" && quietTurn === s.turn_id) return;
    clearTimeout(quietTimer);
    quietTurn = activity === "quiet" ? s.turn_id : null;
    cue.hidden = false;
    cue.dataset.activity = activity;
    if (cue.textContent !== cues[activity]) cue.textContent = cues[activity];
    if (quietTurn !== null)
      quietTimer = setTimeout(() => {
        if (quietTurn !== s.turn_id || state.session.turn_id !== s.turn_id || cue.hidden) return;
        cue.textContent = "No sound yet. Speak now or check your microphone input.";
        resize();
      }, 2000);
  }
  function activityUpdate({ payload }) {
    const { turn, activity } = payload ?? {};
    if (
      !Number.isSafeInteger(turn) ||
      turn <= stoppedThrough ||
      turn !== state.session.turn_id ||
      !state.session.listening ||
      typeof activity !== "string" ||
      !Object.hasOwn(cues, activity)
    )
      return;
    state.session.voice_activity = activity;
    renderActivity();
    resize();
  }

  // The native snapshot binds a short-lived preview to the open utterance.
  // Interim words never enter the editable request, final transcript or review.
  function showInterim() {
    const { speech_partial: words, turn_id: turn } = state.session;
    if (
      state.hiddenComposer ||
      !state.session.listening ||
      !acceptsSpeech("partial", turn) ||
      typeof words !== "string" ||
      !words.trim() ||
      state.session.speech_card ||
      hasLocalDraft() ||
      state.planning ||
      state.issuing ||
      state.busy ||
      state.assisting
    )
      return;
    beginSpokenTurn(turn);
    clearTimeout(interimTimer);
    status("");
    $("interim-text").textContent = words;
    $("interim").hidden = false;
    $("interim-text").scrollTop = $("interim-text").scrollHeight;
    interimTimer = setTimeout(() => {
      clearInterim();
      renderActivity();
      resize();
    }, 1000);
  }

  // A choice is bound to one exact, already selected window and planner.
  // Keep it in memory only. A stale native receipt cannot silently arm the UI.
  let voiceScope = null;
  function approvedVoiceWindow(snapshot) {
    return (
      !!voiceScope &&
      snapshot.voice_window_grant === voiceScope.id &&
      snapshot.planner_connected &&
      snapshot.model === voiceScope.model &&
      snapshot.protocol === voiceScope.protocol &&
      sameSpeechWindow(voiceScope.target, snapshot)
    );
  }

  // One explicit microphone start authorizes one fresh final for the
  // displayed planner. A restored snapshot, partial or error cannot arm it.
  let spokenRequest = null;
  let continuousActive = false;
  const reviewFirst = () => $("review-speech").checked;
  const continuousEnabled = () => !!$("continuous-voice")?.checked;
  $("continuous-voice")?.addEventListener("change", () => {
    if (!continuousEnabled()) continuousActive = false;
  });

  function searchDisclosure() {
    return state.session.capabilities.platform === "macos"
      ? " Requested public searches send your terms to the named site." : "";
  }

  function micDisclosure() {
    const s = state.session;
    if (!s.planner_connected) return "Voice stays on this device until you connect a model.";
    if (approvedVoiceWindow(s)) return s.model + " receives your words, app list, approved window context and tool results." + searchDisclosure();
    if (reviewFirst()) return "Review your words before sharing with " + s.model + ". Audio stays local.";
    return (
      s.model + " receives final words, local date, platform, installed app names and default browser. " +
      "The model receives action results, capability and control states for follow-up steps. Routine tasks run automatically. Audio stays local." + searchDisclosure()
    );
  }

  function matchesPlanner(grant, snapshot) {
    return (
      !!grant &&
      !snapshot.private &&
      snapshot.planner_connected &&
      grant.model === snapshot.model &&
      grant.protocol === snapshot.protocol
    );
  }

  async function startMic(session) {
    const grant = session.planner_connected && !session.private && !reviewFirst()
      ? { model: session.model, protocol: session.protocol }
      : null;
    spokenRequest = grant;
    const started = await shell("voice", session.turn_id);
    if (!started && spokenRequest === grant) spokenRequest = null;
    if (started) continuousActive = continuousEnabled() && !session.private;
    return started;
  }

  async function maybeResumeContinuous(expectedTurn) {
    if (!continuousActive || !continuousEnabled()) return false;
    const generation = state.epoch;
    const revision = state.speechRevision;
    await new Promise((resolve) => setTimeout(resolve, 0));
    if (hasLocalDraft()) {
      continuousActive = false;
      return false;
    }
    if (
      !continuousActive || !continuousEnabled() || generation !== state.epoch || revision !== state.speechRevision ||
      state.hiddenComposer || document.hidden || state.planning || state.issuing || state.busy || state.assisting ||
      state.proposalId != null || state.speechReview || state.scopeReview || state.documentReview || hasVoice() || !voiceEngine()
    )
      return false;
    const fresh = await invoke("session_status").catch(() => null);
    if (
      !continuousActive || !continuousEnabled() || generation !== state.epoch || revision !== state.speechRevision ||
      !fresh || fresh.turn_id < state.session.turn_id || (Number.isSafeInteger(expectedTurn) && fresh.turn_id < expectedTurn) ||
      fresh.listening || fresh.starting_voice || fresh.stopping_voice || fresh.private || fresh.assisting ||
      fresh.controller_state !== "idle" || fresh.pending_reconciliation_id != null || fresh.voice_error ||
      !fresh.planner_connected || hasLocalDraft()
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

  function renderSpeechCard(newFinal = false) {
    const card = currentSpeechCard(state.session);
    if (!card && state.speechReview) {
      cleanReview();
      status("That review ended. Speak again or edit the transcript.");
    }
    if (
      !card ||
      hasLocalDraft() ||
      state.planning ||
      state.issuing ||
      state.busy ||
      state.assisting ||
      card.turn < lastVoiceOnset ||
      card.turn < lastVoiceFinal
    )
      return false;
    const { turn, text, route } = card;
    const liveFinal = newFinal && turn > lastPresented && !state.hiddenComposer && !document.hidden;
    lastPresented = Math.max(lastPresented, turn);
    lastVoiceOnset = lastVoiceFinal = turn;
    cleanReview();
    state.voiceDraft = text;
    $("request").value = text;
    switch (route.kind) {
      case "input_error":
        status(route.message);
        break;
      case "ask": {
        if (!state.session.planner_connected) {
          status(
            "Your words stayed on this device. Stop listening and connect a model in Settings to run a task.",
          );
          break;
        }
        state.proposalId = turn;
        const target = speechWindowOf(state.session) ?? spokenHint(state.session);
        const review = { card, model: state.session.model, target };
        if (liveFinal && approvedVoiceWindow(state.session)) {
          state.speechReview = review;
          void shareSpeech(review, true, true, { kind: "continue", id: voiceScope.id });
          break;
        }
        if (!reviewFirst()) {
          const grant = spokenRequest;
          if (!liveFinal || !matchesPlanner(grant, state.session)) {
            state.proposalId = null;
            status("Kept on this device. Speak again or edit the text.");
            break;
          }
          // Never infer permission to share a window from a selected target
          // or foreground hint. The native host consumes the exact final.
          spokenRequest = null;
          state.speechReview = review;
          void shareSpeech(review, false, true, null, grant);
          break;
        }
        state.speechReview = review;
        $("review").hidden = false;
        $("heading").textContent = target
          ? "What can " + review.model + " use?"
          : "Run a task or get an answer from " + review.model + "?";
        $("body").textContent = "“" + text + "”";
        $("details").textContent =
          "Plan task with app list sends the transcript, local date, platform, installed app names and default browser. The model receives verified steps and control states. Supported actions can run automatically." + searchDisclosure() + " " +
          "Share text only sends just your words for an answer and cannot run actions. " +
          "Both stop listening. Audio, screen images and history stay private for these choices.";
        if (target && !target.token)
          $("details").textContent +=
            " Guide adds the app name “" +
            target.app_name +
            "”, window title “" +
            target.title +
            "”, window size and position, cursor position and available control labels, IDs, roles, locations and enabled states. Guide omits history.";
        choice("Share text only", () => shareSpeech(review));
        if (target && !target.token)
          choice("Guide with " + target.app_name + " labels", () => shareSpeech(review, true));
        if (target)
          review.planButton = choice("Plan in " + target.app_name, () => shareSpeech(review, true, true));
        choice("Plan task with app list", () => shareSpeech(review, false, true), true);
        if (target?.token)
          $("details").textContent +=
            " Plan in " +
            target.app_name +
            " selects “" +
            target.title +
            "” and adds its title, layout, cursor, control labels, visible rows and up to three control states. It starts without history and can refresh this window after each verified step, up to ten changes.";
        else if (target)
          $("details").textContent +=
            " Plan in " +
            target.app_name +
            " also shares the selected window labels, visible row names, up to three checkbox or tab states and recent turns. A sequence can update this window context after each verified step, up to ten changes.";
        if (target && !target.token) {
          choice("Plan here until Stop", () => shareSpeech(review, true, true, { kind: "begin" }));
          $("details").textContent +=
            " Plan here until Stop also shares future final requests with this same window context while the composer is open. Start the mic for each turn.";
        }
        choice("Cancel", () => stopAll("Nothing was sent."));
        status("Nothing sent yet. Cancel keeps this request on your device.");
        break;
      }
      default:
        status("This voice result is unavailable. Try again.", true);
    }
    return true;
  }

  async function shareSpeech(
    review,
    withLabels = false,
    planTask = false,
    sharing = null,
    automatic = null,
  ) {
    const { card, model } = review;
    const { turn, text } = card;
    const target = withLabels ? review.target : null;
    if (
      state.speechReview !== review ||
      state.session.model !== model ||
      !state.session.planner_connected ||
      (withLabels &&
        (!target || !sameSpeechWindow(target, state.session) || (target.token && !planTask))) ||
      state.hiddenComposer ||
      !$("interim").hidden ||
      state.issuing ||
      state.busy ||
      state.assisting ||
      state.planning ||
      hasLocalDraft() ||
      state.proposalId !== turn ||
      state.session.turn_id !== turn ||
      state.voiceDraft !== text ||
      $("request").value !== text ||
      card.route.kind !== "ask"
    )
      return;
    const generation = ++state.epoch;
    const revision = state.speechRevision;
    cleanReview();
    if (target) speechGuideEpoch = generation;
    if (planTask) speechTaskEpoch = generation;
    state.planning = true;
    controls();
    resize();
    try {
      const fresh = await invoke("session_status");
      if (generation !== state.epoch) return;
      const current = currentSpeechCard(fresh);
      if (
        revision !== state.speechRevision ||
        state.hiddenComposer ||
        hasLocalDraft() ||
        ((sharing || automatic) && document.hidden) ||
        (automatic && (reviewFirst() || !matchesPlanner(automatic, fresh))) ||
        (sharing?.kind === "continue" && !approvedVoiceWindow(fresh)) ||
        current?.turn !== turn ||
        current.text !== text ||
        current.route.kind !== "ask" ||
        (target && !sameSpeechWindow(target, fresh)) ||
        !fresh.planner_connected ||
        fresh.model !== model ||
        state.voiceDraft !== text ||
        $("request").value !== text
      ) {
        voiceScope = null;
        continuousActive = false;
        status(
          target
            ? "The window or request changed. Nothing was sent."
            : "This voice request changed. Nothing was sent.",
        );
        return;
      }
      status(
        planTask
          ? "Thinking…"
          : target
            ? "Stopping listening and asking for guidance…"
            : "Stopping listening and asking for a text reply…",
      );
      renderStatus();
      controls();
      // Only explicit label consent carries a window. The host checks the
      // identity again. An invocation hint starts with no previous turns.
      const reply = await invoke("propose", {
        task: text,
        image: null,
        previewId: null,
        speechTurn: turn,
        expectedTurn: turn,
        ...(target?.token ? { speechPrevious: target.token } : target ? { speechWindow: target } : {}),
        ...(planTask ? { speechPlan: true } : {}),
        ...(sharing ? { speechSharing: sharing } : {}),
      });
      if (generation !== state.epoch) return;
      const next = await invoke("session_status");
      if (generation !== state.epoch || next.turn_id < state.session.turn_id) return;
      state.session = next;
      if (reply.id !== next.turn_id || state.voiceDraft !== text || $("request").value !== text) return;
      if (
        (target &&
          (!sameSpeechWindow(target, next, true) || !next.planner_connected || next.model !== model)) ||
        (!planTask && !validSpeechReply(reply, target))
      )
        throw Error("Unexpected planner action");
      if (
        sharing?.kind === "begin" &&
        next.voice_window_grant === reply.id &&
        Number.isSafeInteger(reply.id)
      ) {
        voiceScope = { id: reply.id, model, protocol: next.protocol, target };
      }
      await showProposal(reply, text);
    } catch (error) {
      const next = await invoke("session_status").catch(() => null);
      if (generation !== state.epoch) return;
      if (next && next.turn_id >= state.session.turn_id) state.session = next;
      voiceScope = null;
      continuousActive = false;
      // Native errors are static diagnostics. Never stringify IPC exceptions.
      status(typeof error === "string" ? error : "Request interrupted. Transcript retained.", true);
    } finally {
      if (generation === state.epoch) {
        state.planning = false;
        renderStatus();
        controls();
        resize();
      }
    }
  }

  async function speechUpdate({ payload }) {
    if (payload?.phase === "onset") speaker.cancel();
    if (!payload || !acceptsSpeech(payload.phase, payload.turn)) return;
    const { phase, turn, text } = payload;
    if (phase === "resolved" && turn <= lastPresented) return;
    const visible = !state.hiddenComposer && !state.openingComposer && !document.hidden;
    const incoming = ["onset", "partial", "transcribing", "final"].includes(phase);
    if (phase !== "partial" || turn !== state.session.turn_id) clearInterim();
    // Seal the transcript before awaiting a snapshot. Native Rust has already
    // routed the turn, so even a duplicate final must remain display-only.
    if (phase === "final" || phase === "resolved") lastVoiceFinal = turn;
    const revision = ++state.speechRevision;
    const next = await invoke("session_status").catch(() => null);
    if (
      revision !== state.speechRevision ||
      !next ||
      next.turn_id !== turn ||
      next.turn_id < state.session.turn_id ||
      (incoming && !next.listening)
    )
      return;
    if (phase === "error" || phase === "muted") {
      spokenRequest = null;
      continuousActive = false;
    }
    if (phase === "partial" && (!text || next.speech_partial !== text || next.speech_card)) return;
    if (phase === "transcribing" && (hasLocalDraft() || state.planning || state.busy || state.issuing))
      return;
    if (
      phase === "error" &&
      (next.listening ||
        next.starting_voice ||
        state.planning ||
        state.assisting ||
        state.busy ||
        state.issuing)
    )
      return;
    state.session = next;
    if (
      phase === "error" ||
      next.stopping_voice ||
      (next.voice_error && !next.listening && !next.starting_voice)
    ) {
      continuousActive = false;
      restoreVoiceError(phase === "error" ? text : undefined);
      renderStatus();
      controls();
      resize();
      return;
    }
    if (hasLocalDraft()) {
      continuousActive = false;
      controls();
      if (hasVoice() && (await shell("mute", turn)) && revision === state.speechRevision)
        status("Keep your draft. Clear it before starting voice.");
      return;
    }
    if (incoming || phase === "resolved") beginSpokenTurn(turn, phase === "onset");
    if (phase === "onset") {
      status("");
    } else if (phase === "partial") {
      showInterim();
    } else if (phase === "transcribing") {
      status(next.voice_activity === "transcribing" ? "" : "Transcribing on this device…");
    } else if (phase === "final") {
      state.voiceDraft = text;
      $("request").value = text;
      status("Checking on this device…");
    } else if (phase === "resolved") {
      if (!renderSpeechCard(visible) && !state.planning) status(text || "");
    } else {
      // The host returns to Listening on a discarded or paused utterance.
      // Late partials and finals for that same turn can no longer replace it.
      if ((phase === "listening" || phase === "discarded") && turn === lastVoiceOnset)
        lastVoiceFinal = turn;
      if (state.voiceDraft && !currentSpeechCard(state.session) && !state.planning) cleanReview();
      status(
        phase === "listening" && next.voice_activity === "unclear"
          ? ""
          : text || "Listening on this device. Say Stop to finish.",
      );
    }
    renderStatus();
    controls();
    resize();
  }

  // The renderer can still show "listening" while a submitted transcript is
  // waiting on the planner. Only the native Stop receipt can authorize a new
  // microphone start. Never retry it against a newer turn.
  async function interruptForVoice() {
    if (
      state.switchingToVoice ||
      !voiceEngine() ||
      state.issuing ||
      state.busy ||
      state.assisting ||
      hasLocalDraft() ||
      state.documentReview ||
      state.hiddenComposer ||
      document.hidden
    )
      return;
    state.switchingToVoice = true;
    const priorTurn = state.session.turn_id;
    try {
      const stopping = stopAll("Planning stopped.");
      const revision = state.speechRevision;
      const generation = state.epoch;
      if (
        !(await stopping) ||
        generation !== state.epoch ||
        revision !== state.speechRevision ||
        hasLocalDraft() ||
        state.hiddenComposer ||
        document.hidden ||
        state.planning ||
        state.issuing ||
        state.busy ||
        !Number.isSafeInteger(state.session.turn_id) ||
        state.session.turn_id <= priorTurn ||
        state.session.controller_state !== "idle" ||
        state.session.pending_reconciliation_id != null ||
        state.session.assisting ||
        hasVoice()
      )
        return;
      if (!voiceEngine()) return voiceError(noVoice());
      status("Starting microphone…");
      if (!(await startMic(state.session))) return;
      const fresh = await invoke("session_status").catch(() => null);
      if (generation !== state.epoch || revision !== state.speechRevision) return;
      if (
        fresh &&
        fresh.turn_id >= state.session.turn_id &&
        !fresh.listening &&
        !fresh.starting_voice &&
        (fresh.voice_error || fresh.stopping_voice)
      ) {
        state.session = fresh;
        restoreVoiceError();
        return;
      }
      if (!fresh || fresh.turn_id < state.session.turn_id || !(fresh.listening || fresh.starting_voice)) {
        await stopAll("Couldn’t verify the microphone. You can keep typing.");
        return;
      }
      state.session = fresh;
      renderStatus();
      status(state.session.listening ? "Listening…" : "Starting microphone…");
    } finally {
      state.switchingToVoice = false;
      renderStatus();
      controls();
      resize();
    }
  }

  $("mic").onclick = async () => {
    if (state.session.stopping_voice) return;
    if (state.planning) return interruptForVoice();
    const muting = !!hasVoice();
    if (!muting && !voiceEngine()) return voiceError(noVoice());
    const displayed = state.session;
    if (muting) {
      spokenRequest = null;
      continuousActive = false;
    }
    const revision = ++state.speechRevision;
    // Assist may already own a newer turn. Never toggle a stopped microphone
    // back on just because the renderer held an old listening snapshot.
    const current = await invoke("session_status").catch(() => null);
    if (
      !current ||
      current.turn_id < state.session.turn_id ||
      (!muting && revision !== state.speechRevision)
    )
      return;
    state.session = current;
    if (current.stopping_voice || muting !== !!hasVoice()) {
      restoreVoiceError();
      renderStatus();
      controls();
      return;
    }
    if (!muting && !voiceEngine()) {
      controls();
      return voiceError(noVoice());
    }
    if (!muting && !$("config").hidden && !$("base").value && !$("model").value && !$("key").value && !$("clear-key").checked) {
      $("config").hidden = true;
      $("credentials").reset();
    }
    if (!muting && hasLocalDraft()) {
      status(!$("config").hidden ? "Close Settings before starting voice." : "Send or clear your draft before starting voice.");
      return;
    }
    if (
      !muting &&
      (state.hiddenComposer ||
        document.hidden ||
        current.private ||
        current.turn_id !== displayed.turn_id ||
        (!reviewFirst() && !matchesPlanner(displayed, current) && current.planner_connected))
    ) {
      renderStatus();
      controls();
      return status("The session changed. Start the microphone again.");
    }
    if (await (muting ? shell("mute", current.turn_id) : startMic(current))) {
      const fresh = await invoke("session_status").catch(() => null);
      if (!fresh || fresh.turn_id < state.session.turn_id) return;
      state.session = fresh;
      restoreVoiceError();
      renderStatus();
      controls();
      resize();
    }
  };

  $("end-voice-window").onclick = () => stopAll("Voice sharing ended.");
  function renderVoiceScope() {
    if (!approvedVoiceWindow(state.session)) voiceScope = null;
    $("end-voice-window").hidden = !voiceScope;
    $("end-voice-window").textContent = voiceScope
      ? "End voice sharing · " + windowTitle(voiceScope.target)
      : "";
  }

  function speechDisclosure(win) {
    return speechTaskEpoch === state.epoch && speechGuideEpoch === state.epoch && !win
      ? "Planner input · transcript, local date, installed apps, default browser, previous window labels, layout, cursor, row names and control states"
      : speechTaskEpoch === state.epoch && speechGuideEpoch === state.epoch
        ? "Planner input · transcript, local date, installed apps, default browser, recent turns, selected window labels, row names and control states"
        : speechTaskEpoch === state.epoch
          ? state.session.model + " · final words, local date, platform, installed app names and default browser"
          : speechGuideEpoch === state.epoch
            ? "Planner input · current transcript, app name, window title, layout, control labels, roles, IDs, states and cursor position"
            : "Planner input · current transcript only";
  }

  function renderTranscript() {
    // Long utterances otherwise disappear beyond the edge of the one-line
    // editor. Preserve the exact transcript and avoid repeating a full review.
    const input = $("request");
    const spoken = !!state.voiceDraft && input.value === state.voiceDraft && !state.typedDraft;
    input.setAttribute(
      "aria-label",
      spoken ? "Voice transcript. Edit to start a new request." : "Ask Skydive",
    );
    const clipped = spoken && (state.voiceDraft.length > 32 || input.scrollWidth > input.clientWidth + 1);
    const repeated = !$("review").hidden && $("body").textContent.includes(state.voiceDraft);
    const visible =
      spoken &&
      clipped &&
      !repeated &&
      state.livePhase === "idle" &&
      $("config").hidden &&
      $("assist-panel").hidden &&
      $("sample-setup").hidden;
    $("heard").hidden = !visible;
    const text = visible ? state.voiceDraft : "";
    if ($("transcript").textContent !== text) {
      $("transcript").textContent = text;
      $("heard").scrollTop = 0;
    }
  }

  function revoke() {
    spokenRequest = null;
    voiceScope = null;
    continuousActive = false;
    stoppedThrough = Math.max(stoppedThrough, state.session.turn_id);
    ++state.speechRevision;
    clearInterim();
    hideActivity();
  }

  function requestVoice({ payload }) {
    if (payload !== state.session.turn_id || state.hiddenComposer || document.hidden || hasVoice()) return;
    if (!$("config").hidden && !$("base").value && !$("model").value && !$("key").value && !$("clear-key").checked) {
      $("config").hidden = true;
      $("credentials").reset();
    }
    if (hasLocalDraft()) return status(!$("config").hidden ? "Close Settings before starting voice." : "Finish or clear your draft before starting voice.");
    if (!voiceEngine()) return voiceError(noVoice());
    $("mic").click();
  }

  return {
    voiceEngine,
    noVoice,
    voiceError,
    clearVoiceError,
    restoreVoiceError,
    requestVoice,
    speechUpdate,
    activityUpdate,
    renderActivity,
    hideActivity,
    renderSpeechCard,
    renderTranscript,
    renderVoiceScope,
    speechDisclosure,
    micDisclosure,
    searchDisclosure,
    clearInterim,
    showInterim,
    maybeResumeContinuous,
    revoke,
    get sharing() {
      return !!voiceScope;
    },
    acceptsSpeech,
    validSpeechReply,
    resetReplay() {
      if (state.smokeMode) lastVoiceOnset = lastVoiceFinal = lastPresented = stoppedThrough = -1;
    },
  };
}

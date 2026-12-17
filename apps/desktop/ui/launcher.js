import {localSpeaker} from "./speech-output.js";
import { connectPi } from "./pi-bridge.js";
import { alignHint } from "./align.js";

// Only the native session can mark a completed, bound task as routine.
// Execution authority, live window tracking, overlay rendering, and global Esc×2 live in Rust.
const $ = (id) => document.getElementById(id);
const nativeInvoke = window.__TAURI__?.core?.invoke;
let replay = null;
let smokeMode = false;
const invoke = nativeInvoke && ((command, args) => {
  if (replay) {
    if ((command === "propose" && !replay.documents && replay.snapshot) || command === "start_live") replay.outbound++;
    if (command === "apply_proposal" || command === "start_assist")
      replay.actions.push(command);
    // Isolated smoke fixtures never access a picker, provider or real app.
    // Fail closed on any unexpected routing, focus or effect request.
    if (replay.snapshot && command !== "expand_launcher") {
      if (command === "session_status") return Promise.resolve(replay.snapshot);
      if (command === "apply_proposal" && args.id === replay.snapshot.turn_id)
        return Promise.resolve("Simulated launch.");
      if (command === "start_assist" && args.expectedTurn === replay.snapshot.turn_id)
        return Promise.reject("Simulated cancellation before dispatch.");
      if (replay.documents && ["propose", "prepare_document_copy",
          "save_document_copy", "emergency_stop"].includes(command))
        return replay.documents(command, args);
      if (command === "propose" && replay.answer) {
        replay.shared = args;
        const id = replay.snapshot.turn_id + 1;
        replay.snapshot = { ...replay.snapshot, turn_id: id, listening: false, speech_card: null };
        return Promise.resolve({ id, plan: replay.answer, marks: [], ...replay.replyFields });
      }
      replay.unexpected.push(command);
      return Promise.reject("Unexpected IPC during speech replay.");
    }
  }
  return nativeInvoke(command, args);
});
const listen = window.__TAURI__?.event?.listen;

let session = {
  turn_id: 0,
  voice_engine: null,
  planner_connected: false,
  has_key: false,
  model: "",
  selected_window: null,
  element_count: 0,
  semantic_available: false,
  active_mark_count: 0,
  controller_state: "idle",
  pending_reconciliation_id: null,
  capabilities: {
    platform: "unknown",
    window_listing: false,
    accessibility: false,
    screen_capture: false,
    overlay: false,
    global_stop: false,
    input_post_allowed: false,
  },
};
let windowsList = [];
let pixels = null;
let image = null;
const speaker=localSpeaker(window.speechSynthesis,window.SpeechSynthesisUtterance,
  (turn,enable)=>invoke("monitor_reply",{turn,enable}),text=>{
    $("speaking").textContent=text;
    $("speaking").hidden=!text;
    resize();
  });
$("spoken-reply").onchange=()=>{
  $("barge-in").disabled=!$("spoken-reply").checked;
  if ($("barge-in").disabled) { $("barge-in").checked=false; speaker.cancel(); }
};
$("barge-in").onchange=()=>speaker.cancel();
window.addEventListener("pagehide",()=>speaker.cancel());
let epoch = 0;
let planning = false;
let issuing = false;
let proposalId = null;
let documentReview = null;
let speechReview = null;
let speechGuideEpoch = -1;
let speechTaskEpoch = -1;
let busy = false;
let previewId = null;
let live = { supported: false, configured: false, active: false };
let livePhase = "idle";
let liveTicket = 0;
let subscribed = false;
let assisting = false;
let assistToken = null;
let nextGrant = null;
let settlingAssist = false;
let assistStartedAt = -1;
let assistTicket = 0;
let awaitingReceipt = false;
let assistDraft = null;

let hasSymbol = false;
let inlineAction = false;
let hiddenComposer = true;
let lastVoiceFinal = -1;
let lastVoiceOnset = -1;
let speechRevision = 0;
let typedDraft = false;
let takingOver = null;
let switchingToVoice = false;
let voiceDraft = "";
let interimTimer;
let lastSize = "";
const hasVoice = () => session.listening || session.starting_voice;
const voiceEngine = () => session.voice_engine?.trim() || "";
const noVoice = () => session.capabilities.platform === "windows"
  ? "Type a request, or keep ggml-base.bin beside the app and reopen Skydive to enable local voice."
  : "Local voice is unavailable. Type your request instead.";

function voiceError(message) {
  // Keep a background failure visible for the next explicit symbol click.
  // The native symbol signals the error without needing a focus round-trip.
  const reason = typeof message === "string" && message.trim()
    ? message.trim() : "Local speech could not start.";
  status(/\btyp(e|ing)\b/i.test(reason) ? reason : reason + " You can still type your request.", true);
  resize();
}

function menu(open) {
  $("options").hidden = !open;
  $("more").setAttribute("aria-expanded", String(open));
  if (open) refreshWindows();
  controls();
  resize();
}

async function shell(action, expectedTurn = session.turn_id) {
  if (action==="voice" || action==="mute") speaker.cancel();
  if (action === "collapse" && (planning || issuing || session.controller_state === "issuing"))
    return false;
  try {
    const requested = action === "collapse" && hasLocalDraft() ? "collapse_protected" : action;
    await invoke("shell_action", { action: requested, expectedTurn });
    if (action === "collapse") hiddenComposer = true;
    if (action === "collapse" || action === "mute") clearInterim();
    return true;
  } catch (err) {
    if (action === "voice") voiceError(err);
    else status(err, true);
    return false;
  }
}

async function showComposer(kind) {
  hiddenComposer = false;
  // A sleeping WebView may have missed every intermediate speech event.
  // Only a user opening the symbol may move focus to the composer.
  const revision = speechRevision;
  const generation = epoch;
  const current = await invoke("session_status").catch(() => null);
  if (hiddenComposer || revision !== speechRevision || generation !== epoch) return;
  if (current && current.turn_id >= session.turn_id) {
    session = current;
    clearInterim();
    if (!renderSpeechCard()) showInterim();
    renderStatus();
    controls();
  }
  if (kind === "settings" && !busy && !assisting && !hasVoice() && livePhase === "idle") {
    menu(false);
    toggleSettings(true);
  } else if (!voiceDraft && $("interim").hidden && $("result").dataset.error !== "true" &&
      livePhase === "idle" && $("assist-panel").hidden && $("config").hidden) {
    $("request").focus();
  }
  resize();
}

function revealDecision() {
  // The isolated replay models visibility via hiddenComposer. The real
  // smoke WebView stays hidden even during a simulated foreground request.
  if (hasSymbol && (hiddenComposer || (!replay?.snapshot && document.hidden))) void shell("type");
}

function acceptsSpeech(phase, turn) {
  if (!Number.isSafeInteger(turn) || turn < session.turn_id || turn < lastVoiceOnset || turn < lastVoiceFinal)
    return false;
  return !["onset", "partial", "transcribing", "final", "listening"].includes(phase) || turn > lastVoiceFinal;
}

function currentSpeechCard(snapshot) {
  const card = snapshot?.speech_card;
  if (!card || !snapshot.listening || !Number.isSafeInteger(card.turn) || card.turn !== snapshot.turn_id ||
      typeof card.text !== "string" || !card.text.trim() || !card.route) return null;
  if (["offer", "target", "document"].includes(card.route.kind) && card.route.id !== card.turn) return null;
  return card;
}

function hasLocalDraft() {
  return typedDraft || takingOver || image || (documentReview && !documentReview.spoken) || livePhase !== "idle" ||
    !$("config").hidden || !$("assist-panel").hidden || !$("sample-setup").hidden;
}

function beginSpokenTurn(turn) {
  if (turn <= lastVoiceOnset) return;
  lastVoiceOnset = turn;
  ++epoch;
  ++assistTicket;
  assisting = planning = inlineAction = false;
  assistToken = null;
  cleanReview();
  if (voiceDraft && !typedDraft && $("request").value === voiceDraft) $("request").value = "";
  voiceDraft = "";
}

function clearInterim() {
  clearTimeout(interimTimer);
  $("interim").hidden = true;
  $("interim-text").textContent = "";
}

// The native snapshot binds a short-lived preview to the open utterance.
// Interim words never enter the editable request, final transcript or review.
function showInterim() {
  const { speech_partial: words, turn_id: turn } = session;
  if (hiddenComposer || !session.listening || !acceptsSpeech("partial", turn) ||
      typeof words !== "string" || !words.trim() || session.speech_card ||
      hasLocalDraft() || planning || issuing || busy || assisting) return;
  beginSpokenTurn(turn);
  clearTimeout(interimTimer);
  status("");
  $("interim-text").textContent = words;
  $("interim").hidden = false;
  $("interim-text").scrollTop = $("interim-text").scrollHeight;
  interimTimer = setTimeout(clearInterim, 1000);
}

function speechWindowOf(snapshot) {
  const { id, pid, title, app_name } = snapshot?.selected_window || {};
  if (!Number.isSafeInteger(id) || id <= 0 || !Number.isSafeInteger(pid) || pid <= 0 ||
      typeof title !== "string" || !title.trim() || typeof app_name !== "string" || !app_name.trim())
    return null;
  // Copy only the identity shown at consent. Never pass a live WindowInfo
  // object (including bounds and focus state) back as the approved scope.
  return { id, pid, title, app_name };
}

function spokenHint(snapshot) {
  const hint = snapshot.previous_window;
  if (snapshot.selected_window || !Number.isSafeInteger(hint?.token) || hint.token <= 0 ||
      !(hint.remaining_ms > 0) || !hint.app_name?.trim() || !hint.title?.trim()) return null;
  return { token: hint.token, app_name: hint.app_name, title: hint.title };
}

function sameSpeechWindow(target, snapshot, completed = false) {
  if (target.token !== undefined) {
    const current = completed ? speechWindowOf(snapshot) : spokenHint(snapshot);
    return !!current && (completed || current.token === target.token) &&
      current.title === target.title && current.app_name === target.app_name;
  }
  const current = speechWindowOf(snapshot);
  return !!current && current.id === target.id && current.pid === target.pid &&
    current.title === target.title && current.app_name === target.app_name;
}

function validSpeechReply(reply, target) {
  const { plan, marks, overlay_shown, assist_hint } = reply;
  if (!plan || assist_hint != null || !Array.isArray(marks)) return false;
  if (target && plan.kind==="read_window" && plan.source==="frame" && reply.review?.local_scope==="guide")
    return reply.review.kind==="frame" && !marks.length && !overlay_shown;
  if (plan.kind === "answer")
    return typeof plan.text === "string" && !!plan.text.trim() && !marks.length && !overlay_shown;
  if (!target || plan.kind !== "guide_element" || marks.length !== 1 ||
      ![plan.element_id, plan.label, plan.instruction].every(s => typeof s === "string" && s.trim()))
    return false;
  const mark = marks[0];
  return mark?.window_id === target.id && mark.element_id === plan.element_id &&
    mark.label === plan.label && mark.instruction === plan.instruction;
}

// A choice is bound to one exact, already selected window and planner.
// Keep it in memory only. A stale native receipt cannot silently arm the UI.
let voiceScope = null;
function approvedVoiceWindow(snapshot) {
  return !!voiceScope && snapshot.voice_window_grant === voiceScope.id &&
    snapshot.planner_connected && snapshot.model === voiceScope.model &&
    snapshot.protocol === voiceScope.protocol && sameSpeechWindow(voiceScope.target, snapshot);
}

function renderSpeechCard(newFinal = false) {
  const card = currentSpeechCard(session);
  if (!card || hasLocalDraft() || planning || issuing || busy || assisting ||
      card.turn < lastVoiceOnset || card.turn < lastVoiceFinal) return false;
  const { turn, text, route } = card;
  lastVoiceOnset = lastVoiceFinal = turn;
  cleanReview();
  voiceDraft = text;
  $("request").value = text;
  switch (route.kind) {
    case "document":
      showDocumentReview(route);
      break;
    case "offer":
      showOpenOnly(turn, route.app);
      break;
    case "permission":
      showPermission(route.permission);
      break;
    case "reply":
      status(route.message);
      break;
    case "ask": {
      if (!session.planner_connected) {
        status("I can’t answer that locally. Your words stayed on this device.");
        break;
      }
      proposalId = turn;
      const target = speechWindowOf(session) ?? spokenHint(session);
      const review = { card, model: session.model, target };
      speechReview = review;
      $("review").hidden = false;
      $("heading").textContent = target
        ? "What can " + review.model + " use?"
        : "Share this text with " + review.model + "?";
      $("body").textContent = "“" + text + "”";
      $("details").textContent = target?.token
        ? "“Share text only” sends the transcript alone. Sharing stops listening. Audio and images stay private."
        : target
        ? "“Share text only” sends this transcript. Guide adds the app name “" + target.app_name +
          "”, window title “" + target.title + "”, window size and position, cursor position " +
          "and available control labels, IDs, roles, locations and enabled states. " +
          "Sharing stops listening. Audio and images stay private. Text and Guide omit history."
        : "Sharing stops listening. Only this text is sent. Audio, screen contents and previous turns stay private.";
      choice("Share text only", () => shareSpeech(review), true);
      if (target && !target.token) choice("Guide with " + target.app_name + " labels", () => shareSpeech(review, true));
      if (target) review.planButton = choice("Plan in " + target.app_name, () => shareSpeech(review, true, true));
      choice("Plan task with app list", () => shareSpeech(review, false, true));
      $("details").textContent += " Plan task sends the transcript, local date, installed app names and default browser to run supported routine tasks.";
      if (target?.token) $("details").textContent += " Plan in " + target.app_name +
        " selects “" + target.title + "” and adds its title, layout, cursor, control labels, visible rows and up to three control states. It starts without history and can refresh this window after each verified step, up to ten changes.";
      else if (target) $("details").textContent += " Plan in " + target.app_name +
        " also shares the selected window labels, visible row names, up to three checkbox or tab states and recent turns. A sequence can update this window context after each verified step, up to ten changes.";
      if (target && !target.token) {
        choice("Plan here until Stop", () => shareSpeech(review, true, true, {kind:"begin"}));
        $("details").textContent += " Plan here until Stop also shares future final requests with this same window context while the composer is open. Start the mic for each turn.";
      }
      choice("Cancel", () => stopAll("Nothing was sent."));
      status("Your words are still on this device.");
      if (newFinal && approvedVoiceWindow(session) && !hiddenComposer && !document.hidden)
        void shareSpeech(review, true, true, {kind:"continue",id:voiceScope.id});
      else if ($("voice-plan").checked && !hiddenComposer && !document.hidden)
        void shareSpeech(review, false, true);
      break;
    }
    default:
      status("This voice result is unavailable. Try again.", true);
  }
  return true;
}

async function shareSpeech(review, withLabels = false, planTask = false, sharing = null) {
  const { card, model } = review;
  const { turn, text } = card;
  const target = withLabels ? review.target : null;
  if (speechReview !== review || session.model !== model || !session.planner_connected ||
      (withLabels && (!target || !sameSpeechWindow(target, session) || (target.token && !planTask))) ||
      hiddenComposer || !$("interim").hidden || issuing || busy || assisting || planning || hasLocalDraft() ||
      proposalId !== turn || session.turn_id !== turn || voiceDraft !== text ||
      $("request").value !== text || card.route.kind !== "ask") return;
  const generation = ++epoch;
  const revision = speechRevision;
  cleanReview();
  if (target) speechGuideEpoch = generation;
  if (planTask) speechTaskEpoch = generation;
  planning = true;
  controls();
  resize();
  try {
    const fresh = await invoke("session_status");
    if (generation !== epoch) return;
    const current = currentSpeechCard(fresh);
    if (revision !== speechRevision || hiddenComposer || hasLocalDraft() ||
        (sharing && document.hidden) ||
        (sharing?.kind === "continue" && !approvedVoiceWindow(fresh)) ||
        current?.turn !== turn || current.text !== text || current.route.kind !== "ask" ||
        (target && !sameSpeechWindow(target, fresh)) ||
        !fresh.planner_connected || fresh.model !== model || voiceDraft !== text ||
        $("request").value !== text) {
      voiceScope = null;
      status(target ? "The window or request changed. Nothing was sent." :
        "This voice request changed. Nothing was sent.");
      return;
    }
    status(planTask ? "Planning with transcript and app list…" : target ? "Stopping listening and asking for guidance…" :
      "Stopping listening and asking for a text reply…");
    renderStatus();
    // Only explicit label consent carries a window. The host checks the
    // identity again. An invocation hint starts with no previous turns.
    const reply = await invoke("propose", {
      task: text, image: null, previewId: null, speechTurn: turn, expectedTurn: turn,
      ...(target?.token ? { speechPrevious: target.token } : target ? { speechWindow: target } : {}),
      ...(planTask ? { speechPlan: true } : {}),
      ...(sharing ? { speechSharing: sharing } : {}),
    });
    if (generation !== epoch) return;
    const next = await invoke("session_status");
    if (generation !== epoch || next.turn_id < session.turn_id) return;
    session = next;
    if (reply.id !== next.turn_id || voiceDraft !== text || $("request").value !== text) return;
    if ((target && (!sameSpeechWindow(target, next, true) || !next.planner_connected || next.model !== model)) ||
        (!planTask && !validSpeechReply(reply, target)))
      throw Error("Unexpected planner action");
    if (sharing?.kind === "begin" && next.voice_window_grant === reply.id && Number.isSafeInteger(reply.id)) {
      voiceScope = { id:reply.id, model, protocol:next.protocol, target };
      $("voice-plan").checked = false;
    }
    await showProposal(reply);
  } catch {
    const next = await invoke("session_status").catch(() => null);
    if (generation !== epoch) return;
    if (next && next.turn_id >= session.turn_id) session = next;
    voiceScope = null;
    status(target?.token ? "I couldn’t verify the window task. Nothing was run. Select the window or try again." :
      target ? "I couldn’t verify guidance for this window. Nothing was run." :
      "I couldn’t get a text reply. Nothing was run.", true);
  } finally {
    if (generation === epoch) {
      planning = false;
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
  const incoming = ["onset", "partial", "transcribing", "final"].includes(phase);
  if (phase !== "partial" || turn !== session.turn_id) clearInterim();
  // Seal the transcript before awaiting a snapshot. Native Rust has already
  // routed the turn, so even a duplicate final must remain display-only.
  if (phase === "final" || phase === "resolved") lastVoiceFinal = turn;
  const revision = ++speechRevision;
  const next = await invoke("session_status").catch(() => null);
  if (revision !== speechRevision || !next || next.turn_id !== turn ||
      next.turn_id < session.turn_id || (incoming && !next.listening)) return;
  if (phase === "partial" && (!text || next.speech_partial !== text || next.speech_card)) return;
  if (phase === "transcribing" && (hasLocalDraft() || planning || busy || issuing)) return;
  session = next;
  if (hasLocalDraft()) {
    controls();
    if (hasVoice() && await shell("mute", turn) && revision === speechRevision)
      status("Keep your draft. Clear it before starting voice.");
    return;
  }
  if (incoming || phase === "resolved") beginSpokenTurn(turn);
  if (phase === "onset") {
    status("Listening…");
  } else if (phase === "partial") {
    showInterim();
  } else if (phase === "transcribing") {
    status(text || "Transcribing on this device…");
  } else if (phase === "final") {
    voiceDraft = text;
    $("request").value = text;
    status("Checking on this device…");
  } else if (phase === "resolved") {
    if (!renderSpeechCard(true) && !planning) status(text || "");
  } else if (phase === "error") {
    cleanReview();
    voiceError(text);
  } else {
    // The host returns to Listening on a discarded or paused utterance.
    // Late partials and finals for that same turn can no longer replace it.
    if ((phase === "listening" || phase === "discarded") && turn === lastVoiceOnset) lastVoiceFinal = turn;
    if (voiceDraft && !currentSpeechCard(session) && !planning) cleanReview();
    status(text || "Listening on this device. Say Stop to finish.");
  }
  renderStatus();
  controls();
  resize();
}

// The renderer can still show "listening" while a submitted transcript is
// waiting on the planner. Only the native Stop receipt can authorize a new
// microphone start. Never retry it against a newer turn.
async function interruptForVoice() {
  if (switchingToVoice || !voiceEngine() || issuing || busy || assisting ||
      hasLocalDraft() || documentReview || hiddenComposer || document.hidden) return;
  switchingToVoice = true;
  const priorTurn = session.turn_id;
  try {
    const stopping = stopAll("Planning stopped.");
    const revision = speechRevision;
    const generation = epoch;
    if (!(await stopping) || generation !== epoch || revision !== speechRevision ||
        hasLocalDraft() || hiddenComposer || document.hidden || planning || issuing || busy ||
        !Number.isSafeInteger(session.turn_id) || session.turn_id <= priorTurn ||
        session.controller_state !== "idle" || session.pending_reconciliation_id != null ||
        session.assisting || hasVoice()) return;
    if (!voiceEngine()) return voiceError(noVoice());
    status("Starting microphone…");
    if (!(await shell("voice", session.turn_id))) return;
    const fresh = await invoke("session_status").catch(() => null);
    if (generation !== epoch || revision !== speechRevision) return;
    if (!fresh || fresh.turn_id < session.turn_id || !(fresh.listening || fresh.starting_voice)) {
      await stopAll("Couldn’t verify the microphone. You can keep typing.");
      return;
    }
    session = fresh;
    renderStatus();
    status(session.listening ? "Listening…" : "Starting microphone…");
  } finally {
    switchingToVoice = false;
    renderStatus();
    controls();
    resize();
  }
}

$("mic").onclick = async () => {
  if (planning) return interruptForVoice();
  const muting = !!hasVoice();
  if (!muting && !voiceEngine()) return voiceError(noVoice());
  const revision = ++speechRevision;
  // Assist may already own a newer turn. Never toggle a stopped microphone
  // back on just because the renderer held an old listening snapshot.
  const current = await invoke("session_status").catch(() => null);
  if (!current || current.turn_id < session.turn_id || (!muting && revision !== speechRevision)) return;
  session = current;
  if (muting !== !!hasVoice()) { controls(); return; }
  if (!muting && !voiceEngine()) {
    controls();
    return voiceError(noVoice());
  }
  if (!muting && hasLocalDraft()) {
    status("Send or clear your draft before starting voice.");
    return;
  }
  if (await shell(muting ? "mute" : "voice", current.turn_id)) {
    const fresh = await invoke("session_status").catch(() => null);
    if (!fresh || fresh.turn_id < session.turn_id) return;
    session = fresh;
    renderStatus();
    controls();
    resize();
    if (!muting && hasVoice() && hasSymbol && !approvedVoiceWindow(session) && !$("voice-plan").checked) await shell("collapse");
  }
};
$("more").onclick = () => menu($("options").hidden);
$("collapse").onclick = () => shell("collapse");
$("quit").onclick = () => shell("quit");
$("options").addEventListener("click", (e) => {
  const id = e.target.closest("button")?.id;
  if (id && !["refresh-windows", "quit", "privacy", "skill-save", "skill-remove"].includes(id)) menu(false);
}, true);
$("options").addEventListener("toggle", resize, true);
new ResizeObserver(() => resize()).observe(document.querySelector("main"));

function assistView(open) {
  if (!open && assistDraft) {
    assistDraft = null;
    $("assist-entry").value = "";
    $("assist-effect").textContent = "";
  }
  const reviewing = !!assistDraft;
  const resizeOnly = session.capabilities.platform === "windows" && !session.capabilities.accessibility;
  $("assist-entry").readOnly = reviewing;
  $("assist-run").textContent = reviewing ? "Run once" : "Ask model";
  $("assist-effect").hidden = !reviewing;
  $("assist-scope").hidden = reviewing;
  $("assist-actions").hidden = reviewing;
  $("undo-change").hidden = resizeOnly;
  for (const id of ["assist-example", "assist-divider"])
    $(id).hidden = reviewing || session.capabilities.platform === "windows";
  $("assist-panel").hidden = !open;
  if (open) document.body.dataset.assist = "open";
  else delete document.body.dataset.assist;
  $("assist-target").textContent = targetLabel();
  $("assist-back").textContent = assisting ? "End Assist" : reviewing ? "Discard review" : "Back";
  $("assist-entry").disabled = assisting;
  for (const b of $("assist-panel").querySelectorAll(
    "button:not(#assist-back)",
  ))
    b.disabled = assisting || (reviewing && b.id !== "assist-run");
  $("mode").textContent = open
    ? "Local Assist"
    : session.selected_window
      ? "Guide · " + session.selected_window.app_name
      : "Model setup";
  controls();
  resize();
}

async function enterAssist(review = null, sample = false) {
  if (busy || issuing || planning || livePhase !== "idle" || assisting) return;
  if (!session.selected_window)
    return status("Pick a test window first, then choose Assist.");
  const c = session.capabilities;
  const windows = c.platform === "windows";
  const resizeOnly = windows && !c.accessibility;
  if (windows && !c.global_stop)
    return status("Return to an accessible desktop with global Stop available.", true);
  if (!windows && c.platform !== "macos")
    return status("Assist is unavailable on this platform.", true);
  if (!windows && (!c.accessibility || !c.global_stop))
    return status(
      "Check Accessibility in System Settings first. If global Stop is still unavailable, check Input Monitoring.",
      true,
    );
  if (review) {
    // Keep the native Guide turn alive until Run once. Explicit Stop and
    // Discard still retire its one-use review on the native side.
    if (resizeOnly || image || review.turn !== proposalId || review.turn !== session.turn_id)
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
    $("assist-scope").textContent = "Use a local File Explorer list to find and select a file. The app checks its identity again before selection.";
    $("assist-entry").placeholder = "Find the second report";
  }
  status("Ask the model for a proposal or use a local window button.");
  assistView(true);
  $("assist-entry").focus();
}

// None of the proposal arguments are returned by the renderer. The native
// session accepts only the current review or a fixed window shortcut.
async function beginAssist(shortcut, inline = false, expectedTurn = session.turn_id, suggested = false, planNext = false, action = "") {
  speaker.cancel();
  if (assisting || (!inline && $("assist-panel").hidden) || (!suggested && !session.selected_window)) return;
  inlineAction = inline;
  if (assistDraft && (shortcut || expectedTurn !== assistDraft.turn))
    return stopAll("Review changed. Request a new guide.");
  settlingAssist = false;
  nextGrant = planNext ? { draft: $("request").value, goal: voiceDraft || $("request").value.trim(), epoch } : null;
  assistStartedAt = expectedTurn;
  const ticket = ++assistTicket;
  assisting = true;
  assistToken = null;
  const handoff = suggested ? "Returning to the original window…" :
    "Focus the selected window within 20 seconds if needed. Move the pointer during preview to stop.";
  status(action ? action + " · " + handoff : handoff);
  if (inline) controls(); else assistView(true);
  try {
    const id = await invoke("start_assist", {
      shortcut, expectedTurn,
    });
    if (ticket === assistTicket) assistToken = id;
  } catch (err) {
    if (ticket !== assistTicket) return;
    assisting = false;
    assistToken = null;
    nextGrant = null;
    if (assistDraft) await stopAll("");
    else if (!inline) assistView(true);
    inlineAction = false; controls();
    status(err, true);
    revealDecision();
  }
}

async function assistUpdate({ payload }) {
  if (
    !assisting || settlingAssist ||
    !payload ||
    payload.token <= assistStartedAt ||
    payload.token < session.turn_id ||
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
    assisting = false;
    assistToken = null;
    if (current) session = current;
    renderStatus();
    if (!inlineAction) assistView(!assistDraft && !session.pending_reconciliation_id && !!session.selected_window);
    inlineAction = false;
    controls();
    if (grant && payload.phase === "done" && current?.next_step_ready &&
        payload.token === current.turn_id && !current.pending_reconciliation_id &&
        grant.epoch === epoch && grant.draft === $("request").value && !image && !hasVoice()) {
      return requestPlan(grant.goal, ++epoch, null, payload.token);
    }
  }
  status(payload.message, payload.phase === "error");
  // When a handoff fails, keep the user's new foreground window in front.
  // The symbol offers the error details without stealing focus.
  if (payload.phase === "error" && !hiddenComposer) revealDecision();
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
$("sample-practice").onclick = () => {
  $("sample-back").click();
  $("practice").click();
};
$("sample-recheck").onclick = () => {
  $("sample-back").click();
  $("sample").click();
};

$("sample").onclick = async () => {
  if (busy || issuing || planning || assisting || livePhase !== "idle" || image || session.selected_window) return;
  if (!(await stopAll(""))) return;
  if (!session.capabilities.accessibility || !session.capabilities.global_stop) {
    $("config").hidden = true;
    $("credentials").reset();
    sampleSetup(session.capabilities);
    return;
  }
  const ticket = ++epoch;
  busy = true;
  controls();
  status("Opening the local sample…");
  let opened = false;
  try {
    const next = await invoke("try_sample", {expectedTurn:session.turn_id});
    if (ticket !== epoch) return;
    session = next;
    opened = true;
  } catch (err) {
    if (ticket !== epoch) return;
    status(err,true);
    const next = await invoke("session_status").catch(() => null);
    if (next && ticket === epoch) session = next;
  } finally {
    busy = false;
    renderStatus();
    controls();
  }
  if (opened && ticket === epoch) await enterAssist(null, true);
};

$("assist").onclick = () => enterAssist();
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


function setLivePhase(phase) {
  livePhase = phase;
  $("live-panel").hidden = phase === "idle";
  if (phase === "idle") delete document.body.dataset.live;
  else document.body.dataset.live = phase;
  $("live-confirm").hidden = true;
  $("live-dismiss").disabled = phase === "stopping";
  $("live-dismiss").textContent = phase === "review" ? "Back" : "End session";
  $("live-dismiss").classList.toggle("danger", phase !== "review");
  controls();
  resize();
}

function clearLiveWords() {
  $("live-words").hidden = true;
  $("live-reply").hidden = true;
  $("live-transcript").textContent = "";
  $("live-guide").textContent = "";
}

function targetLabel() {
  const win = session.selected_window;
  return win ? windowTitle(win) : "";
}

function windowTitle(win) {
  return win.title && win.title !== win.app_name ? win.app_name + " — " + win.title : win.app_name;
}

function liveBlocker() {
  if (!live.supported)
    return "Live microphone guidance is currently available in the macOS app. Typed guidance is available on this device.";
  if (!live.configured)
    return "Live uses a separate Gemini Live connection. Set SKY_LIVE_URL, SKY_LIVE_KEY and SKY_LIVE_MODEL in the launch environment, then reopen the app. Never paste credentials into the request box.";
  if (!session.selected_window)
    return "Select one window above, then choose Live again.";
  if (!session.capabilities.screen_capture)
    return "Allow Screen Recording in System Settings, then reopen the app to share the selected window.";
  return "";
}

function activeLivePanel() {
  $("mode").textContent = "Live guidance";
  $("live-stage").textContent = "Microphone + selected window";
  $("live-title").textContent = "Connecting…";
  $("live-target").textContent = targetLabel();
  $("live-description").textContent =
    "Only the selected window and microphone are shared with Gemini Live. You control the mouse and keyboard.";
  $("result").textContent = "";
}

function finishLive(message, error = false) {
  ++liveTicket;
  ++epoch;
  live.active = false;
  clearLiveWords();
  setLivePhase("idle");
  renderStatus();
  status(message, error);
}

async function prepareLive() {
  if (!subscribed || livePhase !== "idle" || busy || issuing) return;
  $("config").hidden = true;
  $("credentials").reset();
  const ticket = ++liveTicket;
  clearLiveWords();
  setLivePhase("review");
  $("live-stage").textContent = "Preparing";
  $("live-title").textContent = "Checking this session…";
  $("live-description").textContent = "";
  $("live-target").textContent = "";
  const stopped = await stopAll("");
  if (ticket !== liveTicket) return;
  if (!stopped)
    return finishLive("Could not prepare Live safely. Try again.", true);
  try {
    const info = await invoke("live_status");
    if (ticket !== liveTicket) return;
    live = info;
    if (live.active) {
      setLivePhase("active");
      activeLivePanel();
      $("live-title").textContent = "Live session in progress";
      return;
    }
    const blocker = liveBlocker();
    status("No microphone or window sharing has started.");
    $("live-stage").textContent = blocker
      ? "Before you start"
      : "Confirm live guidance";
    $("live-title").textContent = blocker
      ? "Live setup"
      : "Share with Gemini Live?";
    $("live-target").textContent = targetLabel();
    $("live-description").textContent =
      blocker ||
      "Gemini Live will receive your microphone audio and images of this window, including visible text, through your configured connection. The app keeps no recording. You control the computer and replies appear on screen without spoken playback.";
    $("live-confirm").hidden = !!blocker;
    $("live-dismiss").focus();
  } catch {
    if (ticket === liveTicket)
      finishLive("Could not check the Live connection.", true);
  }
}

async function beginLive() {
  if (livePhase !== "review" || $("live-confirm").hidden || liveBlocker())
    return;
  const ticket = ++liveTicket;
  setLivePhase("starting");
  activeLivePanel();
  try {
    const info = await invoke("start_live");
    if (ticket !== liveTicket) {
      // Stop requested while native permission or transport was pending.
      if (info.active && livePhase === "idle") await invoke("stop_live");
      return;
    }
    live = info;
    if (!live.active) {
      finishLive(
        "Could not start Live. Check your microphone and window permissions.",
        true,
      );
      return;
    }
    setLivePhase("active");
  } catch {
    if (ticket === liveTicket)
      finishLive(
        "Live could not start. Use the packaged Mac app and check microphone, screen and connection permissions.",
        true,
      );
  }
}

async function endLive() {
  if (livePhase === "idle" || livePhase === "stopping") return;
  if (livePhase === "review") {
    finishLive("Live sharing was not started.");
    return;
  }
  const ticket = ++liveTicket;
  clearLiveWords();
  setLivePhase("stopping");
  $("live-title").textContent = "Ending session…";
  try {
    await invoke("stop_live");
    if (ticket === liveTicket) finishLive("Live sharing ended.");
  } catch {
    if (ticket !== liveTicket) return;
    try {
      session = await invoke("emergency_stop");
      if (ticket === liveTicket) finishLive("Live sharing stopped.");
    } catch {
      if (ticket !== liveTicket) return;
      setLivePhase("active");
      $("live-title").textContent =
        "Stop unconfirmed. Try again or quit the app.";
    }
  }
}

function liveUpdate({ payload }) {
  if (livePhase !== "active" && livePhase !== "starting") return;
  const kind = payload?.kind;
  const text =
    typeof payload?.text === "string" ? payload.text.slice(-1200) : "";
  switch (kind) {
    case "connecting":
      $("live-title").textContent = "Connecting…";
      break;
    case "ready":
      $("live-title").textContent = "Listening";
      break;
    case "transcript":
      $("live-transcript").textContent = text;
      $("live-words").hidden = !text;
      break;
    case "guide":
      $("live-guide").textContent = text;
      $("live-reply").hidden = !text;
      $("live-title").textContent = "Guiding";
      break;
    case "interrupted":
      $("live-title").textContent = "Listening for your correction";
      clearLiveWords();
      break;
    case "paused":
      $("live-title").textContent = "Guidance paused";
      clearLiveWords();
      break;
    case "closed":
      finishLive("Live sharing ended.");
      break;
    case "error":
      finishLive(
        "Live interrupted. Check your connection and permissions.",
        true,
      );
      break;
  }
}
$("live").onclick = prepareLive;
$("live-confirm").onclick = beginLive;
$("live-dismiss").onclick = endLive;
window.addEventListener("pagehide", () => {
  if (livePhase === "starting" || livePhase === "active")
    invoke("stop_live").catch(() => {});
});

function clearPreview() {
  previewId = null;
  $("preview").hidden = true;
  $("preview").textContent = "";
}
function showPreview({ payload }) {
  if (
    !planning ||
    previewId !== epoch ||
    payload?.id !== previewId ||
    typeof payload?.text !== "string"
  )
    return;
  const el = $("preview");
  el.textContent = payload.text.slice(0, 500);
  el.hidden = false;
}

function status(text, error = false) {
  $("result").textContent =
    typeof text === "string" ? text : "Request failed. Check your settings.";
  $("result").dataset.error = String(error);
}

function resize() {
  const expanded =
    !$("options").hidden ||
    !$("sample-setup").hidden ||
    !$("assist-panel").hidden ||
    !$("config").hidden ||
    !$("review").hidden ||
    !$("reconcile").hidden ||
    !!image ||
    livePhase !== "idle";
  const height = Math.ceil(document.querySelector("main").getBoundingClientRect().height);
  const size = [expanded, height].join();
  if (invoke && size !== lastSize) {
    lastSize = size;
    invoke("expand_launcher", { expanded, height }).catch(() => {});
  }
}

function renderCapabilities() {
  const c = session.capabilities || {};
  const pills = [
    ["Controls", c.accessibility],
    ["Capture", c.screen_capture],
    ["Esc×2", c.global_stop],
  ];
  const el = $("caps");
  el.replaceChildren();
  for (const [label, ok] of pills) {
    const span = document.createElement("span");
    span.className = "cap " + (ok ? "ok" : "off");
    span.textContent = label;
    span.title = ok
      ? `${label} available`
      : `${label} unavailable or not granted`;
    el.append(span);
  }
}

// Stopping retires the worker's UI ticket immediately. If a write was already
// authorized, keep controls locked until its independent readback settles.
async function awaitReceipt() {
  if (awaitingReceipt || session.controller_state !== "issuing") return;
  awaitingReceipt = true;
  try {
    while (session.controller_state === "issuing") {
      const snapshot = session;
      await new Promise((resolve) => setTimeout(resolve, 120));
      if (snapshot !== session) continue;
      const next = await invoke("session_status").catch(() => null);
      if (snapshot !== session || !next || next.controller_state === "issuing")
        continue;
      session = next;
      renderStatus();
      controls();
      resize();
    }
  } finally {
    awaitingReceipt = false;
  }
}

let windowExpiry;
function renderPrevious() {
  clearTimeout(windowExpiry);
  const hint = session.previous_window;
  const button = $("previous-window");
  button.hidden = true;
  button.onclick = null;
  if (!hint || !hint.remaining_ms || session.selected_window) return;
  const turn = session.turn_id;
  button.textContent = (hint.created ? "Continue editing in " : "Use labels from ") + windowTitle(hint);
  button.title = "Select this window locally. Labels are shared only when you submit a task.";
  windowExpiry = setTimeout(() => {
    if (session.previous_window?.token === hint.token) {
      session.previous_window = null;
      button.hidden = true;
      if (speechReview?.target?.token === hint.token) {
        speechReview.planButton.disabled = true;
        status("The window suggestion expired. You can still edit your request.");
      }
      resize();
    }
  }, hint.remaining_ms);
  button.onclick = async () => {
    if (button.hidden || session.turn_id !== turn || session.previous_window?.token !== hint.token ||
        planning || issuing || assisting || busy || hasVoice() || image) return;
    const generation = ++epoch;
    busy = true;
    controls();
    status("Checking the original window locally…");
    try {
      const next = await invoke("select_window", { previousToken: hint.token, expectedTurn: turn });
      if (generation !== epoch) return;
      session = next;
      status(hint.created ? "Draft verified. Ask for an edit, then review the text." : "Window selected. Submit to share its labels.");
    } catch (error) {
      if (generation !== epoch) return;
      session.previous_window = null;
      status(typeof error === "string" ? error : "Window changed. Choose the original window again.", true);
    } finally {
      busy = false;
      renderStatus();
      controls();
      resize();
      if (generation === epoch && !hiddenComposer) $("request").focus();
    }
  };
}
$("detach-window").onclick = async () => {
  if (await changeScope(null)) $("request").focus();
};

$("end-voice-window").onclick = () => stopAll("Voice sharing ended.");
$("privacy").onclick=async()=>{
  const resume=!!session.private;
  if(!resume){speaker.cancel();if(!(await stopAll("")))return;}
  try{
    session=await invoke("private_handoff",{expected:session.turn_id,resume});
    $("voice-plan").checked=false;
    voiceScope=null;
    cleanReview();
    renderStatus();controls();resize();
    status(resume?"Ready. Choose a clean window and resume your request.":"Private mode. Microphone, overlays and planner sharing are off.");
  }catch(e){status(e,true);}
};
function renderStatus() {
  $("pages-access").hidden=session.capabilities.platform!=="macos";
  $("privacy").textContent=session.private?"Resume from private mode":"Pause for private work";
  if (!approvedVoiceWindow(session)) voiceScope = null;
  $("end-voice-window").hidden = !voiceScope;
  $("end-voice-window").textContent = voiceScope ? "End voice sharing · " + windowTitle(voiceScope.target) : "";
  renderPrevious();
  void awaitReceipt();
  const win = session.selected_window;
  if (win) {
    $("mode").textContent = `Guide · ${win.app_name}`;
  } else if (session.planner_connected) {
    $("mode").textContent = session.model;
  } else {
    $("mode").textContent = "Model setup";
  }

  $("voice-plan").disabled = !session.planner_connected;
  $("connected").textContent = session.planner_connected
    ? `Configured (${session.model} · ${session.protocol === "responses" ? "Responses" : "Chat"})${session.has_key ? " · key in memory." : " · no key."}`
    : "Connect a model for natural requests. Practice works offline.";

  renderCapabilities();
  const selected = $("window-select");
  if (
    win &&
    !Array.from(selected.options).some(
      (option) => option.value === String(win.id),
    )
  ) {
    selected.add(
      new Option(
        windowTitle(win),
        String(win.id),
      ),
    );
  }
  selected.value = win ? String(win.id) : "";
  $("stop").textContent = session.capabilities.global_stop
    ? "■ Stop (Esc×2)"
    : "■ Stop";
  $("capture-window").title = !session.capabilities.screen_capture
    ? "Window capture unavailable. Check OS permissions or attach a static image."
    : "Preview the selected window before sending";
  $("context").textContent = win ? "Using " + windowTitle(win) : "";
  const speechPlan = planning && !!voiceDraft;
  $("context").hidden = speechPlan || !!speechReview || !!documentReview || !win ||
    !$("assist-panel").hidden || livePhase !== "idle";
  $("sharing").hidden = session.private || !session.planner_connected || (hasVoice() && !planning);
  const included = win ? "window title, control text, up to 3 state checks, visible row names, cursor and up to 10 verified steps" : "";
  $("sharing").textContent = speechPlan
    ? (speechTaskEpoch === epoch && speechGuideEpoch === epoch && !win
      ? "Planner input · transcript, local date, installed apps, default browser, previous window labels, layout, cursor, row names and control states"
      : speechTaskEpoch === epoch && speechGuideEpoch === epoch ? "Planner input · transcript, local date, installed apps, default browser, recent turns, selected window labels, row names and control states"
      : speechTaskEpoch === epoch ? "Planner input · transcript, local date, installed apps and default browser" : speechGuideEpoch === epoch
      ? "Planner input · current transcript, app name, window title, layout, control labels, roles, IDs, states and cursor position"
      : "Planner input · current transcript only")
    : "Routine actions run automatically. Stop anytime. Planner input · " +
    ["request", "local date", "recent turns", "installed apps and default browser", included, image ? "image" : ""]
      .filter(Boolean)
      .join(", ");

  const reconId = session.pending_reconciliation_id;
  $("reconcile").hidden = reconId == null;
  if (reconId != null) {
    $("reconcile-confirm").onclick = async () => {
      try {
        session = await invoke("reconcile_ack", { id: reconId });
        renderStatus();
        controls();
        resize();
        status("Reconciliation recorded. Ready for the next instruction.");
      } catch (e) {
        status(e, true);
      }
    };
  }

  $("request").placeholder = "What can I help with?";
}

function idleMessage() {
  status(image ? "Review this image before sharing it." : "");
}

function renderTranscript() {
  // Long utterances otherwise disappear beyond the edge of the one-line
  // editor. Preserve the exact transcript and avoid repeating a full review.
  const input = $("request");
  const spoken = !!voiceDraft && input.value === voiceDraft && !typedDraft;
  input.setAttribute("aria-label", spoken ? "Voice transcript. Edit to start a new request." : "Ask Skydive");
  const clipped = spoken && (voiceDraft.length > 32 || input.scrollWidth > input.clientWidth + 1);
  const repeated = !$("review").hidden && $("body").textContent.includes(voiceDraft);
  const visible = spoken && clipped && !repeated && livePhase === "idle" &&
    $("config").hidden && $("assist-panel").hidden && $("sample-setup").hidden;
  $("heard").hidden = !visible;
  const text = visible ? voiceDraft : "";
  if ($("transcript").textContent !== text) {
    $("transcript").textContent = text;
    $("heard").scrollTop = 0;
  }
}

function controls() {
  const activeWork =
    voiceScope || switchingToVoice || hasVoice() || issuing || session.controller_state === "issuing" ||
    assisting ||
    busy ||
    planning ||
    session.active_mark_count > 0 ||
    !!proposalId ||
    ["starting", "active", "stopping"].includes(livePhase);
  $("stop").hidden = !activeWork;
  const engine = voiceEngine();
  $("mic").setAttribute("aria-pressed", String(!!hasVoice() && !planning));
  const micLabel = (planning ? "Stop planning and speak a new request" : hasVoice() ? "Mute microphone" : "Start hands-free listening") +
    " · " + (engine || "Local voice") + " on this device";
  $("mic").title = micLabel;
  $("mic").setAttribute("aria-label", micLabel);
  $("voice-help").textContent = engine
    ? "Click the microphone, wait for Listening and say “Open Calculator”. Say “Stop” to finish."
    : noVoice();
  $("guide-help").textContent = session.capabilities.platform === "windows"
    ? "Choose a window and try “wider”, then “undo resize”."
    : "In Finder’s list view, choose a window with reports. Try “Find the second report”, then “Wait, the blue one”.";
  if (hasVoice() && !planning) $("mode").textContent = (session.listening ? "Listening" : "Starting microphone") +
    " · " + (engine || "On device");
  else if (activeWork && livePhase === "idle" && $("assist-panel").hidden)
    $("mode").textContent = issuing ? "Checking…" : proposalId ? "Review" : "Working…";
  $("stop").disabled = livePhase === "stopping";
  const locked =
    !$("sample-setup").hidden ||
    !$("assist-panel").hidden ||
    issuing ||
    busy ||
    session.controller_state === "issuing" ||
    session.pending_reconciliation_id != null ||
    livePhase !== "idle";
  const choosing = !activeWork && !locked && !image && !voiceDraft &&
    $("review").hidden && $("config").hidden && $("options").hidden;
  $("previous-window").hidden = !choosing || !session.previous_window || !!session.selected_window ||
    !$("previous-window").onclick;
  $("detach-window").hidden = !choosing || !session.selected_window;
  $("sample").hidden = session.capabilities.platform !== "macos" ||
    !!session.selected_window || !!image || activeWork || locked;
  $("sample").disabled = locked || planning || !subscribed;
  $("assist").disabled = locked || planning || !subscribed;
  $("live").hidden = session.capabilities.platform !== "macos";
  $("live").disabled = $("live").hidden || locked || !subscribed;
  $("live").title = !live.supported
    ? "Live microphone guidance requires macOS."
    : "Review what is shared before starting.";
  for (const btn of document.querySelectorAll(".swatch")) btn.disabled = locked;
  const listening = !!hasVoice() && !typedDraft && !planning;
  const uneditedSpeech = listening || (!!voiceDraft && !planning);
  $("submit").disabled = switchingToVoice || locked || uneditedSpeech || !!documentReview;
  $("disconnect").disabled = busy || issuing;
  $("connect").disabled = busy || issuing;
  for(const key of ["install-voice","start-local","save-profile","restore-profile","forget-profile"]) $(key).disabled=busy||issuing||planning;
  $("submit").textContent = planning ? "Stop" : "↑";
  $("submit").setAttribute("aria-label", planning ? "Stop" : "Send request");
  $("submit").title = listening && !voiceDraft ? "Listening for a complete request" :
    uneditedSpeech ? "Edit the transcript to start a new request" : planning ? "Stop" : "Send request";
  $("mic").hidden = !engine && !hasVoice();
  $("mic").disabled = $("mic").hidden || switchingToVoice ||
    ((planning || !hasVoice()) && (locked || !!image || !!documentReview)) ||
    (planning && (assisting || hasLocalDraft()));
  $("collapse").disabled = planning || issuing || session.controller_state === "issuing";
  $("collapse").hidden = !hasSymbol;
  $("more").disabled = hasVoice() || planning || locked || assisting || !!documentReview;
  for (const id of [
    "request",
    "settings",
    "practice",
    "window-select",
    "refresh-windows",
    "attach",
    "remove",
  ]) {
    $(id).disabled = locked;
  }
  $("draft-title").disabled = locked || planning;
  $("preview-text").disabled = locked || planning || !session.selected_window || !session.planner_connected || !!image || hasVoice() || !!voiceDraft;
  $("capture-window").disabled =
    locked ||
    !session.selected_window ||
    !session.planner_connected ||
    !session.capabilities.screen_capture;
  if(session.private) {
    for(const id of ["mic","submit","attach","live","capture-window","assist","window-select","previous-window","preview-text","sample","settings"]) $(id).disabled=true;
    $("mode").textContent="Private";
    $("sharing").hidden=true;
  }
  renderTranscript();
}

function showChecks(checks = []) {
  const list = $("checked-controls");
  list.replaceChildren();
  for (const fact of checks) {
    const item = document.createElement("li");
    item.textContent = fact;
    list.append(item);
  }
  list.hidden = !list.childElementCount;
}

function cleanReview() {
  $("message-draft").oninput = null;
  $("message-draft").value = "";
  $("message-draft").hidden = true;
  showChecks();
  $("draft-title-row").hidden = true;
  $("draft-title").value = "";
  documentReview = null;
  speechReview = null;
  clearPreview();
  $("review").hidden = true;
  $("ring").hidden = true;
  $("actions").replaceChildren();
  $("details").textContent = "";
  $("heading").textContent = "";
  $("body").textContent = "";
  proposalId = null;
}

async function stopAll(
  message = "Stopped. Live overlay and pending proposals cleared.",
  editingTurn = null,
) {
  speaker.cancel();
  voiceScope = null;
  nextGrant = null;
  ++speechRevision;
  clearInterim();
  if (inlineAction || !$("assist-panel").hidden) {
    inlineAction = false;
    if (assisting)
      message = "Stopped. Inspect the window for any change already issued.";
    ++assistTicket;
    assisting = false;
    assistToken = null;
    assistView(false);
  }
  const id = ++epoch;
  planning = false;
  cleanReview();
  clearImage();
  resize();
  if (invoke) {
    try {
      const next = await invoke("emergency_stop", editingTurn == null ? {} : { editingTurn });
      if (id !== epoch) return;
      if (!Number.isSafeInteger(next?.turn_id) || next.turn_id < session.turn_id)
        throw Error("Missing Stop receipt");
      session = next;
    } catch {
      if (id === epoch) status("Could not confirm that the native session stopped.", true);
      return false;
    }
  }
  renderStatus();
  controls();
  resize();
  if (message)
    status(
      issuing
        ? "Stopped pending work. Check the result of any action already sent."
        : message,
    );
  return true;
}

function clearImage() {
  pixels = null;
  image = null;
  $("photo").removeAttribute("src");
  $("picture").hidden = true;
  $("file").value = "";
  renderStatus();
  controls();
}

function toggleSettings(show) {
  if (issuing) return;
  if (show) {
    stopAll("");
    status(
      "Connect for this session or test and save a Kie.ai profile.",
    );
  }
  $("credentials").reset();
  $("protocol").value = session.protocol || "chat";
  $("config").hidden = !show;
  renderStatus();
  controls();
  resize();
  if (show) $("base").focus();
  else $("request").focus();
}

function choice(title, handler, primary = false) {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = title;
  if (primary) b.className = "primary";
  b.onclick = handler;
  $("actions").append(b);
  return b;
}

async function refreshWindows() {
  if (!invoke || issuing) return;
  try {
    windowsList = await invoke("list_desktop_windows");
    if (busy || issuing) return;
    const select = $("window-select");
    const currentId = session.selected_window?.id
      ? String(session.selected_window.id)
      : "";
    select.replaceChildren();
    const none = document.createElement("option");
    none.value = "";
    none.textContent = "No selected window";
    select.append(none);
    for (const w of windowsList) {
      const opt = document.createElement("option");
      opt.value = String(w.id);
      const label = windowTitle(w);
      opt.textContent = label.slice(0, 72);
      select.append(opt);
    }
    if (
      currentId &&
      !windowsList.some(
        (w) =>
          String(w.id) === currentId && w.pid === session.selected_window.pid,
      )
    ) {
      await changeScope(null);
      return;
    }
    select.value = currentId;
  } catch (e) {
    status(e, true);
  }
}

// A verified launch grants no disclosure. A separate turn-bound choice
// shares only this request and the exact window named by the native host.
function showContinuation(id, draft) {
  const win = session.continuation_window;
  if (!win || session.turn_id !== id || draft !== $("request").value) return false;
  cleanReview();
  proposalId = id;
  $("review").hidden = false;
  $("heading").textContent = "Continue in " + windowTitle(win) + "?";
  $("body").textContent = draft;
  $("details").textContent = "Share the original request, task date, app, title, layout, cursor and accessible control labels and states with " +
    session.model + ". If the controls change, share updated labels once for a fresh guide. This selects the window. No screenshot or prior messages. Review expires after 60 seconds.";
  choice("Continue with labels", () => {
    if (id !== proposalId || session.turn_id !== id || draft !== $("request").value ||
        hasVoice() || image || planning || issuing || busy) return;
    const task = voiceDraft || draft.trim();
    cleanReview();
    return requestPlan(task, ++epoch, id);
  }, true);
  choice("Stop here", () => stopAll("App opened. Nothing else shared."));
  status("App opened. The rest of your request is pending.");
  return true;
}

async function applyLaunch(id, forTask = false, appName = "", blank = false) {
  if (issuing || busy || id !== proposalId) return;
  const draft = $("request").value;
  const generation = epoch;
  proposalId = null;
  issuing = true;
  controls();
  cleanReview();
  status(blank ? "Creating and checking the new document…" : appName ? "Opening " + appName + "…" : "Requesting the app launch…");
  try {
    const result = await invoke("apply_proposal", { id });
    const next = await invoke("session_status");
    if (generation !== epoch || next.turn_id !== id) return;
    session = next;
    if (blank && next.previous_window?.created && $("request").value === draft) {
      $("request").value="";
      voiceDraft="";
      typedDraft=false;
    }
    renderStatus();
    if (!forTask) status(result);
    else if (!showContinuation(id, draft))
      status(result + " I couldn’t verify a unique window to continue. Select it in More.");
  } catch (e) {
    const next = await invoke("session_status").catch(() => null);
    if (generation !== epoch) return;
    if (next) session = next;
    renderStatus();
    status(e, true);
  } finally {
    issuing = false;
    controls();
    resize();
  }
}

function showPermission(permission) {
  cleanReview();
  const access = permission === "accessibility";
  const name = access ? "Accessibility" : "Input Monitoring";
  $("review").hidden = false;
  $("heading").textContent = "Allow " + name + " for window actions?";
  $("body").textContent = access
    ? "Skydive needs Accessibility to identify the active window and use its controls. You can open apps without it."
    : "The global Stop check is still unavailable. Skydive uses Input Monitoring to detect double Escape and pause for your input. You can open apps without it.";
  choice("Review " + name, async () => {
    await stopAll("");
    try {
      await invoke("request_assist_permission", { permission });
      status("After reviewing access, focus the app, click the symbol and retry your request.");
    } catch (err) { status(err, true); }
  }, true);
  choice("Cancel", () => stopAll("Access unchanged. Your request is still here."));
  status("No window action will run while you review access.");
  controls();
  resize();
}

// Only a native route can present file operations. Both pickers receive a
// turn ID. Paths and file contents never pass through this WebView.
function showDocumentReview(route, source = null) {
  const { id, from, to, title } = route;
  if (!Number.isSafeInteger(id) || id !== session.turn_id ||
      typeof from !== "string" || typeof to !== "string") return;
  const authored = title != null;
  if (authored && (typeof title !== "string" || !title.trim() || from || !to.trim())) return;
  if (!authored && !from && to) return;
  const blank = !authored && !from;
  const chooseSource = !!from && !source;
  cleanReview();
  proposalId = id;
  const review = { request: $("request").value, spoken: !!voiceDraft && !source && !!currentSpeechCard(session) };
  documentReview = review;
  $("context").hidden = true;
  $("review").hidden = false;
  const change = "Replace “" + from + "” with “" + to + "”";
  let action;
  if (authored) {
    $("heading").textContent = "Choose a folder for your Word document";
    $("body").textContent = title + "\n" + to;
    $("details").textContent = "Choose a folder for “" + title + ".docx”. Existing files won’t be replaced.";
    action = "Save document…";
  } else if (blank) {
    $("heading").textContent = "Choose a folder for your blank document";
    $("body").textContent = "Choose a folder for a new file named Untitled.docx.";
    $("details").textContent = "If that name is already in use, the existing file will stay unchanged.";
    action = "Save blank .docx…";
  } else if (chooseSource) {
    $("heading").textContent = "Choose the saved file to edit";
    $("body").textContent = change + " in a new Word (.docx) or PowerPoint (.pptx) copy.";
    $("details").textContent = "Skydive reads the last saved version. Unsaved edits won’t be included. The open document and original file stay unchanged.";
    action = "Choose file…";
  } else {
    const { name, count, affected, kind } = source;
    const scope = kind === "pptx"
      ? " on " + affected + (affected === 1 ? " slide" : " slides")
      : " in the document body";
    $("heading").textContent = "Choose a folder for the edited copy";
    $("body").textContent = name + "\n" + change + "\n" +
      count + (count === 1 ? " match" : " matches") + scope + ".";
    $("details").textContent = "Choose a folder for the new copy. Skydive adds “-edited” to the name and never replaces an existing file.";
    action = "Save a copy…";
  }
  status((hasVoice() ? "Opening the picker stops listening. " : "") +
    (chooseSource ? "Review the matches before saving a copy." :
      source ? "The original will stay unchanged." : "Skydive creates the file on this device."));
  const current = () => documentReview === review && proposalId === id &&
    session.turn_id === id && $("request").value === review.request && !hiddenComposer &&
    !issuing && !busy && !planning && !image && !assisting && livePhase === "idle";
  choice(action, () => current() && pickDocument(route, review, chooseSource), true);
  choice("Cancel", () => current() && stopAll("Cancelled. No file was written."));
  controls();
  resize();
}

async function pickDocument(route, review, chooseSource) {
  const { id } = route;
  const { request, spoken } = review;
  // Consume this exact button before awaiting IPC. Even if the preparation
  // keeps the same turn, the subsequent Save requires a fresh review click.
  const generation = ++epoch;
  ++speechRevision;
  issuing = true;
  cleanReview();
  controls();
  status(chooseSource ? "Choose a .docx or .pptx file." : "Choose a folder for the new file.");
  resize();
  const current = () => generation === epoch && session.turn_id === id &&
    $("request").value === request && !image;
  try {
    const before = await invoke("session_status");
    if (!current() || hiddenComposer) return;
    const card = currentSpeechCard(before);
    if (before.turn_id !== id || (spoken && (card?.text !== request ||
        card.route.kind !== "document" || card.route.from !== route.from ||
        card.route.to !== route.to || card.route.title !== route.title))) {
      if (before.turn_id >= id) session = before;
      return status("This file request changed. No picker was opened.", true);
    }
    const command = chooseSource ? "prepare_document_copy" : "save_document_copy";
    const result = await invoke(command, { id }).then(
      value => ({ value }), error => ({ error }),
    );
    // Native pickers can stop the mic and can outlive Stop or a correction.
    // Refresh ownership on cancellation and errors as well as success.
    const next = await invoke("session_status");
    if (!current() || next.turn_id < id) return;
    session = next;
    if (next.turn_id !== id) return status("This request changed. Check the selected location before retrying.");
    if ("error" in result) return status(result.error, true);
    if (!chooseSource) return status("Saved “" + result.value + "”.");
    const info = result.value;
    if (!info || typeof info.name !== "string" || !info.name ||
        !["pptx", "docx"].includes(info.kind) ||
        !Number.isSafeInteger(info.count) || info.count < 1 ||
        (info.kind === "pptx" && (!Number.isSafeInteger(info.affected) ||
          info.affected < 1 || info.affected > info.count)))
      return status("I couldn’t verify the matches. No copy was saved.", true);
    showDocumentReview(route, info);
  } catch {
    if (current()) status("I couldn’t confirm the result. Check the selected location before retrying.", true);
  } finally {
    issuing = false;
    renderStatus();
    controls();
    resize();
  }
}

function showOpenOnly(id, app, draft) {
  cleanReview();
  proposalId = id;
  $("review").hidden = false;
  $("heading").textContent = "Open " + app + " only?";
  $("body").textContent = "I can open " + app + ". I can’t create a document inside it yet. To save a separate file, try “Create a blank Word document”.";
  if (draft) $("body").textContent += "\n\nDraft for manual use\n" + draft;
  choice("Open " + app + " only", () => applyLaunch(id), true);
  choice("Cancel", () => stopAll("Cancelled. Nothing was opened."));
  status("Nothing has been opened.");
  controls();
  resize();
}

async function draftFromAnswer(id, original, excerpt = false) {
  if (id !== proposalId || id !== session.turn_id || issuing || planning || busy ||
      (!image && !excerpt) || hiddenComposer || original !== $("request").value) return;
  const generation = ++epoch;
  busy = true;
  controls();
  try {
    const draft = await invoke("review_answer_draft", { id, title: $("draft-title").value });
    if (generation !== epoch) return;
    const fresh = await invoke("session_status");
    if (generation !== epoch || fresh.turn_id !== draft.id || original !== $("request").value) return;
    session = fresh;
    clearImage();
    showDocumentReview({ id: draft.id, title: draft.title, from: "", to: draft.body });
  } catch (error) {
    if (generation === epoch) status(error, true);
  } finally {
    busy = false;
    controls();
    resize();
  }
}

async function reviewDestination(id, destination) {
  if (proposalId !== id || session.turn_id !== id || busy || planning || issuing ||
      hasVoice() || smokeMode || hiddenComposer || livePhase !== "idle") return;
  const generation = ++epoch;
  issuing = true;
  controls();
  try {
    const message = await invoke("review_destination", { id, destination });
    if (generation === epoch) status(message);
  } catch (error) {
    if (generation === epoch) status(typeof error === "string" ? error : "Check the destination.", true);
  } finally {
    const next = await invoke("session_status").catch(() => null);
    if (next && next.turn_id >= session.turn_id) session = next;
    if (generation === epoch && session.turn_id !== id) {
      if(session.previous_window?.created){
        cleanReview();
        $("request").value="";
        voiceDraft="";
        typedDraft=false;
      }else{
        for (const button of $("actions").querySelectorAll("button")) button.disabled = true;
        choice("Clear", () => stopAll());
      }
    }
    issuing = false;
    renderStatus();
    controls();
    resize();
  }
}

function reviewScope(id, card, plan) {
  const labels = {
    create: ["Create in " + card.target + "?", "Create document"],
    edit: ["Edit " + card.target + "?", "Apply edit once"],
    frame: ["Use an image of " + card.target + "?", "Share one image"],
    excerpt: ["Read " + card.target + "?", "Share page text once"],
  };
  const labelsForCard=labels[card.kind];
  if (!labelsForCard || !card.target || !card.detail) return stopAll("Invalid review.");
  const [title,approve]=labelsForCard;
  const draft=$("request").value;
  const task=voiceDraft || draft.trim();
  const generation=epoch;
  $("review").hidden=false;
  $("heading").textContent=title;
  $("body").textContent=card.kind==="frame" && plan.kind==="answer" ? plan.text+"\n\n"+card.detail : card.detail;
  $("details").textContent=card.kind==="create"
    ? "Only a new unsaved document. Prior drafts are checked locally. No save or send."
    : card.kind==="edit" ? "Only this reviewed field. Changing focus, text or selection cancels the edit. No Enter key or Send action."
    : "Read-only. No clicks, edits or sharing of microphone audio.";
  const proceed=labelsOnly=>{
    if (planning || issuing || busy || generation!==epoch || image || hiddenComposer || hasVoice() ||
        id!==proposalId || id!==session.turn_id || draft!==$("request").value) return;
    cleanReview();
    return requestPlan(task,++epoch,null,null,null,{id,kind:card.kind,labelsOnly,scope:card.local_scope});
  };
  choice(approve,()=>proceed(false),true);
  if(card.kind==="frame" && card.local_scope) {
    const guide=card.local_scope==="guide";
    choice(guide?"Guide with labels only":"Continue without image",()=>proceed(true));
    $("details").textContent=guide?"Both options are read-only.":"The image is for read-only guidance. Continue without an image to plan a task with window labels and app names.";
  }
  choice("Cancel",()=>stopAll("Cancelled. Your request is still here."));
  status("Review this step. It expires in one minute.");
  controls();
  resize();
}

function showProposal(reply) {
  cleanReview();
  showChecks(reply.checks);
  const { id, plan, marks, overlay_shown, assist_hint } = reply;
  if (reply.review) {
    proposalId=id;
    return reviewScope(id,reply.review,plan);
  }
  if ($("spoken-reply").checked && !smokeMode && session.turn_id===id &&
      ["answer","guide_element","guide_region","clarify"].includes(plan.kind)) {
    void speaker.speak(id,plan.instruction ?? plan.question ?? plan.text,$("barge-in").checked,navigator.language);
  }
  proposalId = id;
  $("review").hidden = false;
  const heading = $("heading");
  const body = $("body");
  const details = $("details");

  if (plan.kind === "guide_element" || (plan.kind==="guide_region" && !image && overlay_shown)) {
    heading.textContent = plan.label;
    body.textContent = plan.instruction;
    details.textContent = overlay_shown
      ? (plan.kind==="guide_region" ? "Live visual estimate. The mark expires if this view changes." : "Return to the selected window to see the mark.")
      : "Overlay unavailable. Use the instruction above.";
    if (reply.can_follow) {
      details.textContent += " Follow steps shares updated labels, layout, title and cursor with " +
        session.model + " after pointer or keyboard activation in this window, its menus and sheets, and a newly opened same-app Settings window or dialog (up to four updates, two minutes).";
      choice("Follow steps", async () => {
        if (proposalId !== id || session.turn_id !== id || planning || issuing || image) return;
        const generation = ++epoch;
        planning = true;
        $("actions").replaceChildren();
        status("Follow steps is on. Use the mark or keyboard in the selected app. Stop ends sharing.");
        controls();
        try {
          const result = await invoke("follow_guide", { id,track:$("track-guide").checked });
          if (generation === epoch) status(result);
        } catch (error) {
          if (generation === epoch) status(error, true);
        } finally {
          if (generation === epoch) {
            planning = false;
            details.textContent = "Follow steps ended. Sharing stopped.";
            controls();
            resize();
          }
        }
      });
    }
    if (assist_hint) {
      choice("Review in Assist", () =>
        enterAssist({ turn: id, effect: assist_hint.effect }),
      );
    }
    status("Guide only. You control the mouse and keyboard.");
  } else if (plan.kind === "guide_region") {
    heading.textContent = plan.label;
    body.textContent = plan.instruction;
    if (image) {
      const [l, t, r, b] = pixels ? alignHint(pixels, plan.rect) : plan.rect;
      const x = Math.max(0, l - (r - l) * 0.07);
      const y = Math.max(0, t - (b - t) * 0.2);
      const right = Math.min(1000, r + (r - l) * 0.07);
      const bottom = Math.min(1000, b + (b - t) * 0.2);
      Object.assign($("ring").style, {
        left: x / 10 + "%",
        top: y / 10 + "%",
        width: (right - x) / 10 + "%",
        height: (bottom - y) / 10 + "%",
      });
      $("ring").hidden = false;
    }
    details.textContent = "Static preview only. Verify the target in the app.";
    status("Guide only. Check the current screen before clicking.");
  } else if (plan.kind === "clarify") {
    heading.textContent = "Which control did you mean?";
    body.textContent = plan.question;
    if (reply.local_choices && !image) {
      const original = $("request").value;
      const issued = epoch;
      marks.forEach((m, idx) => {
        const number = idx + 1;
        choice(number + ". " + m.label, async () => {
          if (proposalId !== id || session.turn_id !== id || epoch !== issued ||
              original !== $("request").value || planning || issuing || busy || image || hasVoice()) return;
          const generation = ++epoch;
          speaker.cancel();
          cleanReview();
          planning = true;
          controls();
          status("Checking the chosen target locally…");
          try {
            const next = await invoke("resolve_choice", {turn:id, number});
            const fresh = await invoke("session_status");
            if (generation !== epoch || fresh.turn_id !== next.id || original !== $("request").value) return;
            session = fresh;
            if (next.plan?.kind !== "guide_element" || next.automatic || next.review)
              throw Error("Invalid guide");
            await showProposal(next);
          } catch (e) {
            const fresh = await invoke("session_status").catch(() => null);
            if (generation === epoch) {
              if (fresh && fresh.turn_id >= session.turn_id) session = fresh;
              status(typeof e === "string" ? e : "The choice is no longer available. Ask again.", true);
            }
          } finally {
            if (generation === epoch) {
              planning = false;
              renderStatus();
              controls();
              resize();
            }
          }
        });
      });
      details.textContent = "Pick a number to highlight that item locally. Ask separately to act.";
    } else {
      details.textContent = "Describe the target in a new request.";
    }
    status("Which item should I point to?");
  } else if (plan.kind === "move_files") {
    heading.textContent = plan.count ? "Move " + plan.count + (plan.count === 1 ? " file?" : " files?") : "Move files?";
    body.textContent = "Choose the files and " + (plan.folder ? "the existing “" + plan.folder + "” folder." : "a destination folder.");
    details.textContent = "Review exact paths before moving. Synced folders may publish changes. Ask for Undo separately to restore them.";
    choice("Choose files", () => organize("proposed", id), true);
    status("No files have moved.");
  } else if (plan.kind === "window_action" && reply.automatic === "file_review") {
    heading.textContent="Restore moved files?";
    body.textContent="Review the original locations before restoring verified files.";
    choice("Review Undo", () => organize("proposed",id),true);
    status("No files have moved.");
  } else if (plan.kind === "draft_message") {
    const editor = $("message-draft");
    heading.textContent = "Unsent draft";
    editor.value = plan.text;
    editor.hidden = false;
    details.textContent = "Edit here. Copy the draft before closing or starting another request. Your edits stay on this device.";
    choice("Select draft", () => {
      if (proposalId === id && session.turn_id === id) editor.select();
    }, true);
    if (!smokeMode) {
      const compose = choice("Review in " + (session.capabilities.platform === "macos" ? "Mail" : "Outlook"), () => {
        if (editor.value === plan.text) return reviewDestination(id, "mail");
      });
      editor.oninput = () => { compose.disabled = editor.value !== plan.text; };
      details.textContent = "Local edits stay here. Only the original text can be reviewed in your mail app. Its drafts may sync.";
    }
    status("Nothing sent. Sending mail is unavailable in this build.");
  } else if (plan.kind === "write_document") {
    return showDocumentReview({ id, from: "", to: plan.body, title: plan.title });
  } else if (plan.kind === "edit_document_copy") {
    return showDocumentReview({ id, from: plan.from, to: plan.to });
  } else if (plan.kind === "window_action") {
    if (session.capabilities.platform === "macos" && !session.capabilities.accessibility)
      return showPermission("accessibility");
    if (session.capabilities.platform === "macos" && !session.capabilities.global_stop)
      return showPermission("input");
    if (reply.automatic === "window" && !image && !hasVoice() && session.turn_id === id &&
        (session.selected_window || reply.target_app)) {
      // The host stores the operation. No ID, label or authority comes from model prose.
      cleanReview();
      return beginAssist(null, true, id, !!reply.target_app, !!reply.more_steps, reply.action_label);
    }
    heading.textContent = "Choose a window in More, then ask again.";
    body.textContent = reply.action_label;
    status("No window action has run.");
  } else if (plan.kind === "create_document") {
    if (reply.automatic === "blank" && !image && !hasVoice() && session.turn_id === id)
      return applyLaunch(id, false, plan.app, true);
    return showOpenOnly(id, plan.app, plan.body);
  } else if (plan.kind === "open_app" || plan.kind === "open_for_task") {
    if (reply.automatic === "launch" && !image && !hasVoice() && session.turn_id === id)
      return applyLaunch(id, plan.kind === "open_for_task", plan.app);
    heading.textContent = "Launch unavailable";
    status("No app was opened.", true);
  } else {
    heading.textContent = "Planner reply";
    body.textContent = plan.text;
    if ((image || reply.excerpt_answer) && plan.kind === "answer") {
      const original = $("request").value;
      $("draft-title-row").hidden = false;
      $("draft-title").value = "Report summary";
      choice("Review as Word draft", () => draftFromAnswer(id, original, reply.excerpt_answer));
      if (reply.excerpt_answer && !smokeMode) {
        const mac = session.capabilities.platform === "macos";
        choice("Review in " + (mac ? "Mail" : "Outlook"), () => reviewDestination(id, "mail"));
        choice("Review in " + (mac ? "TextEdit" : "Notepad"), () => reviewDestination(id, "note"));
        if (mac) choice("Review in Pages", () => reviewDestination(id, "pages"));
      }
      details.textContent = "Check the answer against the source. Only this text goes into the draft. A mail client may sync drafts.";
    }
    status("Informational reply only.");
  }

  choice("Clear", () => stopAll());
  controls();
  resize();
}

async function submit() {
  speaker.cancel();
  if (switchingToVoice || assisting || documentReview || !$("interim").hidden || !$("assist-panel").hidden) return;
  if (
    issuing ||
    busy ||
    livePhase !== "idle" ||
    !invoke ||
    session.controller_state === "issuing" ||
    session.pending_reconciliation_id != null
  )
    return;
  if (planning) {
    await stopAll("Stopped the pending request.");
    return;
  }
  // A transcript never re-enters the typed router, including after Mute or
  // Stop. Only editing the field creates a new, independently typed request.
  if (hasVoice() || voiceDraft) {
    status("Edit the text to start a new request.");
    return;
  }
  menu(false);
  const task = $("request").value.trim();
  if (!task) return status("Enter an app command or describe a task.", true);
  let interrupt = task.toLowerCase();
  while (interrupt && ".!?".includes(interrupt.at(-1))) interrupt = interrupt.slice(0, -1);
  if (["stop", "cancel", "pause", "wait", "hold on", "please stop"].includes(interrupt)) return stopAll();

  $("config").hidden = true;
  $("credentials").reset();
  cleanReview();
  typedDraft = false;
  const generation = ++epoch;
  // Every path to remote inference crosses this boundary, including images.
  if (voiceDraft || hasVoice()) return;
  if (!session.planner_connected && !smokeMode) {
    status("Connect a model in Settings to interpret your request. Your draft is here.");
    return;
  }

  return requestPlan(task, generation);
}

let pairing = null;
$("preview-text").onclick = () => previewSource(null);
$("tab-preview").onclick = () => previewSource({source:"tab"});
$("mcp-preview").onclick = () => previewSource({source:"mcp",port:Number($("mcp-port").value),uri:$("mcp-uri").value.trim()});
async function previewSource(request) {
  if (busy || issuing || planning || !invoke || hasVoice() || session.private || !session.planner_connected || image) return;
  if (request ? !!session.selected_window : $("preview-text").disabled) return status("Check the selected window first.",true);
  const task = $("request").value.trim();
  if (!task) return status("Type your question or summary request first.");
  const generation = ++epoch;
  busy = true;
  menu(false);
  cleanReview();
  controls();
  try {
    if (request?.source==="tab") {pairing=generation;status("Preparing one-time pairing…");}
    const preview = await (request?invoke("preview_source",{expected:session.turn_id,task,request}):invoke("preview_text", { expectedTurn: session.turn_id, task }));
    if (generation !== epoch) return;
    const next = await invoke("session_status");
    if (generation !== epoch || preview.id !== next.turn_id) return;
    session = next;
    pairing=null;
    cleanReview();
    proposalId = preview.id;
    $("review").hidden = false;
    $("heading").textContent = "Excerpt · local preview";
    $("body").textContent = preview.text;
    $("details").textContent = "This excerpt may be incomplete. Share only this text and your request with " + session.model + " for a read-only answer?";
    choice("Share excerpt once", () => {
      if (planning || issuing || busy || epoch !== generation || image || task !== $("request").value.trim()) return;
      cleanReview();
      return requestPlan(task, ++epoch, null, null, preview.id);
    }, true);
    choice("Cancel", () => stopAll("Text cleared."));
    status("Nothing shared yet.");
  } catch (e) {
    const next = await invoke("session_status").catch(() => session);
    if (generation === epoch) {pairing=null; cleanReview(); session = next; status(typeof e==="string"?e:"Preview unavailable.",true);}
  } finally {
    if (generation === epoch) {busy = false; renderStatus(); controls(); resize();}
    else {busy = false; controls();}
  }
};

async function requestPlan(task, generation, continueTurn = null, taskTurn = null, excerptTurn = null, review = null) {
  planning = true;
  controls();
  if (review) {
    $("sharing").hidden=false;
    $("sharing").textContent=review.labelsOnly ? (review.scope==="guide"?"Planner input · request and window labels":"Planner input · request, window labels, date and apps") : ({create:"Checking the reviewed editor locally",edit:"Checking the reviewed selection locally",
      frame:"Planner input · request, labels and one marked window image",
      excerpt:"Planner input · request and visible page text only"})[review.kind];
  } else if (excerptTurn !== null) {
    $("sharing").hidden = false;
    $("sharing").textContent = "Planner input · request and reviewed excerpt only";
  } else if (taskTurn !== null) {
    $("sharing").hidden = false;
    $("sharing").textContent = "Planner input · original task and date, verified steps and current window context";
  } else if (continueTurn !== null) {
    $("sharing").hidden = false;
    $("sharing").textContent = "Planner input · original request, task date and approved window labels, title, layout and cursor";
  }
  status(
    review ? "Checking your approved step…" : taskTurn !== null ? "Step verified. Checking the window for the next action…" :
    continueTurn !== null ? "Checking the verified window and planning…" : session.selected_window
      ? `Observing ${session.selected_window.app_name} and planning…`
      : "Planning…",
  );
  try {
    previewId = generation;
    const reply = await invoke("propose", {
      task,
      image,
      ...(review ? {reviewTurn:review.id,...(review.labelsOnly?{labelsOnly:true}:{})} : {}),
      continueTurn, taskTurn, ...(excerptTurn === null ? {} : { excerptTurn }), expectedTurn: session.turn_id,
      previewId: generation,
    });
    if (generation !== epoch) return;
    clearPreview();
    const next = await invoke("session_status");
    if (generation === epoch) {
      session = next;
      renderStatus();
      if (next.turn_id === reply.id) await showProposal(reply);
    }
  } catch (e) {
    const next = await invoke("session_status").catch(() => session);
    if (generation === epoch) {
      clearPreview();
      session = next;
      renderStatus();
      status(e, true);
    }
  } finally {
    if (generation === epoch) {
      planning = false;
      controls();
      resize();
    }
  }
}

$("command").onsubmit = async (e) => {
  e.preventDefault();
  const draft = $("request").value;
  if (takingOver && !(await takingOver)) return;
  if ($("request").value === draft) await submit();
};
$("request").oninput = () => {
  speaker.cancel();
  if (voiceDraft && $("request").value.trim() === voiceDraft.trim()) return;
  ++speechRevision;
  clearInterim();
  typedDraft = !!$("request").value;
  voiceDraft = "";
  controls();
  if (!takingOver && (switchingToVoice || hasVoice() || assisting || planning || proposalId || !$("review").hidden)) {
    const editingTurn = planning ? null : proposalId;
    takingOver = stopAll("Previous request cleared.", editingTurn).finally(() => { takingOver = null; });
  }
};
$("stop").onclick = () => (livePhase === "idle" ? stopAll() : endLive());
$("settings").onclick = () => toggleSettings($("config").hidden);
$("close").onclick = () => toggleSettings(false);
$("refresh-windows").onclick = () => refreshWindows();

async function changeScope(windowId) {
  if (!invoke || issuing || busy || livePhase !== "idle") return false;
  busy = true;
  const id = ++epoch;
  planning = false;
  cleanReview();
  clearImage();
  status(
    windowId == null
      ? "Clearing window scope…"
      : "Inspecting the selected window locally…",
  );
  try {
    // Retire the old selection before inspecting a replacement. Never silently
    // fall back to sending the previous window's metadata after lookup failure.
    session = await invoke("select_window", {
      windowId: null,
      windowPid: null,
    });
    if (id !== epoch) return false;
    if (windowId != null) {
      const match = windowsList.find((w) => w.id === windowId);
      if (!match || !Number.isSafeInteger(match.pid) || match.pid <= 0) {
        throw "Window no longer available. Refresh the window list.";
      }
      session = await invoke("select_window", {
        windowId,
        windowPid: match.pid,
      });
      if (id !== epoch) {
        session = await invoke("select_window", {
          windowId: null,
          windowPid: null,
        });
        return false;
      }
    }
    idleMessage();
    return true;
  } catch (e) {
    status(e, true);
    return false;
  } finally {
    busy = false;
    renderStatus();
    controls();
    resize();
  }
}
$("window-select").onchange = () => {
  const val = $("window-select").value;
  changeScope(val ? Number(val) : null);
};

$("practice").onclick = async () => {
  if (!invoke) return location.assign("index.html");
  await stopAll("");
  clearImage();
  toggleSettings(false);
  idleMessage();
  try {
    await invoke("show_practice");
  } catch {
    status("Could not open the practice editor.", true);
  }
};

async function connect(disconnect) {
  $("voice-plan").checked = false;
  if (busy || issuing) return;
  const config = {
    protocol: $("protocol").value,
    base: disconnect ? "" : $("base").value.trim(),
    model: disconnect ? "" : $("model").value.trim(),
    key: disconnect ? "" : $("key").value.trim(),
    clear_key: !disconnect && $("clear-key").checked,
    disconnect,
  };
  $("credentials").reset();
  if (session.selected_window && !(await changeScope(null))) return;
  busy = true;
  controls();
  try {
    session = await invoke("configure", { config });
    toggleSettings(false);
    idleMessage();
  } catch (e) {
    status(e, true);
  } finally {
    busy = false;
    controls();
  }
}

const skillsKey="skydive.reviewed-skills.v1";
function loadSkills(){
  try {
    const list=JSON.parse(localStorage.getItem(skillsKey)??"[]");
    return Array.isArray(list)?list.filter(v=>typeof v==="string"&&v.trim()&&v.length<=900).slice(0,24):[];
  } catch {return [];}
}
function presentSkills(list){
  $("skill-list").replaceChildren(...list.map((s,i)=>new Option(s.slice(0,60),String(i))));
  $("skill-use").disabled=$("skill-remove").disabled=!list.length;
}
function saveSkills(list){
  try{ localStorage.setItem(skillsKey,JSON.stringify(list));presentSkills(list); }
  catch{ status("Local storage unavailable.",true); }
}
$("skill-save").onclick=()=>{
  const value=$("request").value.trim();
  if(!value || value.length>900 || voiceDraft || session.private || hasVoice() || busy || planning || issuing) return status("Type a short reusable request first.");
  const list=loadSkills();
  if(list.length>=24) return status("Remove a saved request first.");
  saveSkills([value,...list.filter(v=>v!==value)]);
};
$("skill-remove").onclick=()=>saveSkills(loadSkills().filter((_,i)=>i!==$("skill-list").selectedIndex));
$("skill-use").onclick=async()=>{
  const value=loadSkills()[$("skill-list").selectedIndex];
  if(!value||session.private||busy||planning||issuing||hasVoice())return;
  if($("request").value.trim())return status("Clear your draft before loading a Skill.");
  if(!(await stopAll("")))return;
  if(session.selected_window && !(await changeScope(null))) return;
  $("request").value=value;typedDraft=true;menu(false);$("request").focus();
  status("Review this request and choose the window before submitting.");
};
presentSkills(loadSkills());

async function organize(choice, id) {
  if (busy || planning || issuing || hasVoice() || smokeMode || livePhase!=="idle") return;
  if ((session.selected_window && choice !== "proposed") || image) return status("Clear the selected window and image first.",true);
  if (choice === "proposed") {
    if (proposalId !== id || session.turn_id !== id) return;
    cleanReview();
  } else if (!(await stopAll(""))) return;
  const generation=++epoch;
  issuing=true;
  controls();
  try {
    const result=await invoke("organize_file",{expected:session.turn_id,choice});
    if(generation===epoch) status(result);
  } catch(error) {
    if(generation===epoch) status(typeof error==="string"?error:"Check both locations before continuing.",true);
  } finally {
    const next=await invoke("session_status").catch(()=>null);
    if (next && next.turn_id>=session.turn_id) session=next;
    issuing=false;
    renderStatus(); controls(); resize();
  }
}
$("move-local").onclick=()=>organize("move");
$("undo-local").onclick=()=>organize("undo");
$("check-local").onclick=()=>organize("check");

async function setup(action) {
  if (busy || planning || issuing || hasVoice() || smokeMode) return;
  const choice = action === "test_save" ? {action,settings:{
    protocol:$("protocol").value,base:$("base").value.trim(),model:$("model").value.trim(),key:$("key").value.trim()
  }} : {action};
  $("credentials").reset();
  $("voice-plan").checked=false;
  if (session.selected_window && !(await changeScope(null))) return;
  const generation=++epoch;
  busy=true;
  controls();
  status(action==="voice" ? "Checking and installing the local voice model…" : "Checking your profile…");
  try {
    const expected=session.turn_id;
    const next=await (action==="voice" ? invoke("install_voice",{expected}) : invoke("planner_profile",{expected,choice}));
    if (epoch!==generation) return;
    session=next;
    status(({offline:"Local planner ready.",voice:"Verified local speech model.",test_save:"Connection tested and saved.",restore:"Saved profile connected.",forget:"Saved profile removed. Disconnected."})[action]);
  } catch (error) {
    const next=await invoke("session_status").catch(()=>session);
    if (generation===epoch) {session=next; status(typeof error==="string"?error:"Setup failed.",true);}
  } finally {
    busy=false;
    renderStatus();
    controls();
    resize();
  }
}
$("pages-access").onclick=async()=>{
  if (busy||planning||issuing||hasVoice()||session.private||smokeMode) return;
  try{
    await invoke("request_assist_permission",{permission:"pages"});
    status("Pages Automation access is available.");
  }catch(error){status(error,true);}
};
$("start-local").onclick=()=>setup("offline");
$("install-voice").onclick=()=>setup("voice");
$("save-profile").onclick=()=>setup("test_save");
$("restore-profile").onclick=()=>setup("restore");
$("forget-profile").onclick=()=>setup("forget");
$("credentials").onsubmit = (e) => {
  e.preventDefault();
  connect(false);
};
$("disconnect").onclick = () => connect(true);
$("remove").onclick = () =>
  stopAll("Image removed. Previous proposal cleared.");

document.querySelectorAll(".swatch").forEach((btn) => {
  btn.style.background = btn.dataset.color;
  btn.onclick = async () => {
    document.querySelectorAll(".swatch").forEach((b) => {
      b.classList.toggle("active", b === btn);
      b.setAttribute("aria-pressed", String(b === btn));
    });
    if (invoke) {
      await invoke("set_ink_color", { color: btn.dataset.color }).catch(
        () => {},
      );
    }
  };
});

function loadDataUrlFrame(dataUrl, id, native = false) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      if (id !== epoch) return resolve();
      try {
        const scale = Math.min(1, 1280 / Math.max(img.width, img.height));
        const canvas = document.createElement("canvas");
        canvas.width = Math.round(img.width * scale);
        canvas.height = Math.round(img.height * scale);
        const ctx = canvas.getContext("2d");
        ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
        pixels = ctx.getImageData(0, 0, canvas.width, canvas.height);
        // Preserve native capture bytes exactly for the host's scope check.
        image = native ? dataUrl : canvas.toDataURL("image/jpeg", 0.87);
        $("picture").hidden = false;
        $("photo").src = image;
        if (!$("request").value.trim()) {
          $("request").value = "Where should I click next?";
        }
        renderStatus();
        controls();
        idleMessage();
        resize();
        resolve();
      } catch (e) {
        reject(e);
      }
    };
    img.onerror = reject;
    img.src = dataUrl;
  });
}

async function loadImageFile(file) {
  if (!file || issuing || busy) return;
  if (!session.planner_connected) {
    return status("Connect a planner before attaching an image.", true);
  }
  if (
    !["image/jpeg", "image/png", "image/webp"].includes(file.type) ||
    file.size > 16000000
  ) {
    return status("Select a PNG, JPEG or WebP under 16 MB.", true);
  }
  if (!(await changeScope(null))) return;
  const id = ++epoch;
  const url = URL.createObjectURL(file);
  busy = true;
  controls();
  try {
    await loadDataUrlFrame(url, id);
  } catch {
    if (id === epoch) status("Could not load this image.", true);
  } finally {
    busy = false;
    controls();
    URL.revokeObjectURL(url);
  }
}

$("capture-window").onclick = async () => {
  if (
    !invoke ||
    issuing ||
    busy ||
    !session.selected_window ||
    !session.capabilities.screen_capture
  )
    return;
  if (!session.planner_connected) return toggleSettings(true);
  busy = true;
  const id = ++epoch;
  planning = false;
  cleanReview();
  clearImage();
  status("Capturing the selected window locally…");
  try {
    session = await invoke("emergency_stop");
    if (id !== epoch) return;
    const jpeg = await invoke("capture_selected_window");
    if (id !== epoch) return;
    const fresh = await invoke("session_status");
    if (id !== epoch) return;
    session = fresh;
    await loadDataUrlFrame(jpeg, id, true);
  } catch (e) {
    if (id === epoch) status(e, true);
  } finally {
    busy = false;
    renderStatus();
    controls();
    resize();
  }
};

$("attach").onclick = () => {
  if (!session.planner_connected) return toggleSettings(true);
  if (planning || proposalId) stopAll("");
  $("file").click();
};
$("file").onchange = () => loadImageFile($("file").files[0]);

document.addEventListener("paste", (e) => {
  if (e.target === $("message-draft")) return;
  if (
    documentReview ||
    livePhase !== "idle" ||
    !$("config").hidden ||
    !$("assist-panel").hidden ||
    !e.clipboardData?.files.length
  )
    return;
  e.preventDefault();
  loadImageFile(e.clipboardData.files[0]);
});

document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (!$("stop").hidden) return void (livePhase === "idle" ? stopAll() : endLive());
  if (!$("options").hidden) return menu(false);
  if (livePhase !== "idle") return void endLive();
  if (!$("config").hidden) {
    toggleSettings(false);
    return;
  }
  if (hasSymbol && $("assist-panel").hidden && $("sample-setup").hidden && !image && $("review").hidden)
    return void shell("collapse");
  stopAll();
});

async function smokeDocumentReviews() {
  const initial = session;
  const wasHidden = hiddenComposer;
  const blank = "Create a blank Word document";
  const edit = "Replace “Draft” with “Final” in my presentation";
  const write = "Create a document titled Meeting Notes with text Review the July metrics.";
  const calls = [];
  let stopCount = 0;
  let failSave = false;
  let supersede = false;
  let kind = "pptx";
  const route = (request) => ({
    id: replay.snapshot.turn_id + 1, kind: "document",
    from: request === edit ? "Draft" : "",
    to: request === edit ? "Final" : request === write ? "Review the July metrics." : "",
    title: request === write ? "Meeting Notes" : null,
  });
  replay = {
    actions: [], outbound: 0, unexpected: [],
    snapshot: { ...initial, planner_connected: true, listening: false, speech_card: null },
    async documents(command, args) {
      const state = replay.snapshot;
      if (command === "propose") {
        const result = route(args.task);
        replay.snapshot = { ...state, turn_id: result.id };
        const plan = result.from ? { kind: "edit_document_copy", from: result.from, to: result.to }
          : { kind: "write_document", title: result.title, body: result.to };
        return {id: result.id, plan, marks: []};
      }
      if (command === "emergency_stop") {
        ++stopCount;
        replay.snapshot = { ...state, turn_id: state.turn_id + 1, listening: false, speech_card: null };
        return replay.snapshot;
      }
      if (Object.keys(args).join() !== "id" || args.id !== state.turn_id)
        replay.unexpected.push("unbound picker request");
      calls.push(command);
      replay.snapshot = { ...state, listening: false, speech_card: null,
        turn_id: state.turn_id + Number(supersede) };
      if (command === "prepare_document_copy")
        return { kind, name: "Quarter <One>." + kind, count: 3, affected: 2 };
      if (failSave) throw "Save cancelled.";
      if (state.speech_card?.route.title) return state.speech_card.route.title + ".docx";
      return kind === "pptx" ? "Quarter <One>-edited.pptx" : "Untitled.docx";
    },
  };
  hiddenComposer = false;
  const primary = () => $("actions").firstElementChild;
  $("request").value = edit;
  await submit();
  const choose = primary();
  if (calls.length || choose?.textContent !== "Choose file…" || !$("context").hidden ||
      !$("heading").textContent.includes("saved file") || !$("details").textContent.includes("Unsaved edits") ||
      !$("details").textContent.includes("open document") || $("file-help").open)
    throw Error("The saved-copy review skipped consent or implied it edits an open window.");
  await Promise.all([choose.onclick(), choose.onclick()]);
  await choose.onclick();
  const save = primary();
  if (calls.join() !== "prepare_document_copy" || save?.textContent !== "Save a copy…" ||
      !["Quarter <One>.pptx", "Draft", "Final", "3 matches on 2 slides"]
        .every(text => $("body").textContent.includes(text)))
    throw Error("The presentation preview lost its filename or replacement details.");
  await Promise.all([save.onclick(), save.onclick()]);
  if (calls.join() !== "prepare_document_copy,save_document_copy" ||
      $("request").value !== edit || $("result").textContent !== "Saved “Quarter <One>-edited.pptx”.")
    throw Error("Copy save was not single-use or lost the original request.");

  kind = "docx";
  await submit();
  await primary().onclick();
  if (!$("body").textContent.includes("3 matches in the document body"))
    throw Error("Word document preview reported the wrong scope.");
  const discarded = primary();
  await $("actions").lastElementChild.onclick();
  await discarded.onclick();
  if (stopCount !== 1 || calls.length !== 3 || $("request").value !== edit)
    throw Error("Cancelled document review was not retired.");

  supersede = true;
  await submit();
  await primary().onclick();
  if (!$("review").hidden || calls.length !== 4)
    throw Error("A superseded file selection offered a save.");
  supersede = false;
  $("request").value = blank;
  await submit();
  if (primary()?.textContent !== "Save blank .docx…" || calls.length !== 4 ||
      !$("body").textContent.includes("folder") || !$("body").textContent.includes("Untitled.docx"))
    throw Error("A blank Word document must need one explicit save choice.");
  await primary().onclick();
  if (calls.length !== 5 || calls.at(-1) !== "save_document_copy" || $("request").value !== blank ||
      !$("result").textContent.includes("Untitled.docx"))
    throw Error("A blank document unexpectedly needed an input file.");

  const spoken = route(write);
  replay.snapshot = { ...replay.snapshot, turn_id: spoken.id, listening: true,
    voice_engine: "Whisper Base", speech_card: { turn: spoken.id, text: write, route: spoken } };
  hiddenComposer = true;
  await speechUpdate({payload: { phase: "resolved", turn: spoken.id }});
  if (!hiddenComposer || calls.length !== 5)
    throw Error("A spoken file request opened a picker or took focus.");
  $("request").blur();
  await showComposer("type");
  if (document.activeElement === $("request") || $("heard").hidden || $("transcript").textContent !== write ||
      primary()?.textContent !== "Save document…" || !hasVoice() ||
      $("body").textContent !== "Meeting Notes\nReview the July metrics." ||
      !$("details").textContent.includes("Meeting Notes.docx"))
    throw Error("The spoken document was not available for exact review.");
  await primary().onclick();
  if (calls.length !== 6 || hasVoice() || !$("result").textContent.includes("Meeting Notes.docx") ||
      $("request").value !== write)
    throw Error("A reviewed voice document did not use a single folder picker.");

  const cancelled = route(blank);
  replay.snapshot = { ...replay.snapshot, turn_id: cancelled.id, listening: true,
    speech_card: { turn: cancelled.id, text: blank, route: cancelled } };
  await speechUpdate({payload: { phase: "resolved", turn: cancelled.id }});
  failSave = true;
  await primary().onclick();
  await submit(true);
  if (calls.length !== 7 || calls.at(-1) !== "save_document_copy" || hasVoice() ||
      $("request").value !== blank || replay.outbound || replay.actions.length || replay.unexpected.length)
    throw Error("A failed voice save lost its draft, mic state or privacy boundary.");
  replay = null;
  session = initial;
  hiddenComposer = wasHidden;
  lastVoiceOnset = lastVoiceFinal = -1;
  voiceDraft = "";
  cleanReview();
  renderStatus();
  controls();
}

async function init() {
  if (!invoke) {
    $("submit").disabled = true;
    return status("Open the native app to run desktop tasks.", true);
  }
  if (listen) {
    await listen("symbol:open", ({payload}) => showComposer(payload));
    await listen("symbol:voice-request", ({ payload }) => {
      if (payload !== session.turn_id || hiddenComposer || document.hidden || hasVoice()) return;
      if (hasLocalDraft()) return status("Finish or clear your draft before starting voice.");
      if (!voiceEngine()) return voiceError(noVoice());
      $("mic").click();
    });
    await listen("symbol:yielded", ({payload}) => {
      if (assisting && payload > assistStartedAt && (assistToken === null || assistToken === payload))
        hiddenComposer = true;
    });
    await listen("symbol:notice", ({payload}) => {
      status(payload, true);
      resize();
    });
    await connectPi(listen, nativeInvoke);
    await listen("handsfree:update", speechUpdate);
    await listen("assist:update", assistUpdate);
    await listen("live:update", liveUpdate);
    await listen("reply:quiet",({payload})=>speaker.cancel(payload));
    await listen("tab:pair",({payload})=>{
      if (!busy || pairing!==epoch || !payload?.code) return;
      $("review").hidden=false;
      $("heading").textContent="One-time browser code";
      $("body").textContent=payload.code;
      $("details").textContent="Copy this code into the Skydive extension on your intended tab. It expires in 90 seconds.";
      status("Waiting for one local excerpt. Stop cancels pairing.");resize();
    });
    await listen("session:preview", showPreview);
    await listen("session:guide", ({ payload }) => {
      if (!planning || payload.id !== proposalId || payload.id !== session.turn_id) return;
      $("heading").textContent = payload.label;
      $("body").textContent = payload.instruction;
      resize();
    });
    await listen("session:stopped", async (event) => {
      speaker.cancel();
      voiceScope = null;
      nextGrant = null;
      ++speechRevision;
      clearInterim();
      const reason = event.payload?.reason;
      if (inlineAction || !$("assist-panel").hidden) {
        inlineAction = false;
        ++assistTicket;
        assisting = false;
        assistToken = null;
        assistView(false);
      }
      if (livePhase !== "idle") finishLive("Live sharing stopped.");
      const id = ++epoch;
      planning = false;
      cleanReview();
      clearImage();
      resize();
      const next = await invoke("session_status").catch(() => session);
      if (id !== epoch) return;
      session = next;
      renderStatus();
      controls();
      resize();
      if (reason === "double_escape") {
        status("Stopped via global double-Escape. Live overlay cleared.");
      } else if (reason === "window_invalidated") {
        status("Target window closed or minimized. Stale overlay cleared.");
      } else if (reason === "permission_revoked") {
        status("Permission was revoked. Guidance stopped.", true);
      } else {
        status("Stopped. Verify any previously requested action.");
      }
    });
  }
  const initialShell = await invoke("shell_ready");
  hasSymbol = initialShell.symbol;
  hiddenComposer = hasSymbol && !initialShell.open;
  session = await invoke("session_status");
  if (session.assisting) {
    session = await invoke("emergency_stop");
  }
  live = await invoke("live_status");
  subscribed = !!listen;
  renderStatus();
  controls();
  idleMessage();
  resize();
  if (live.active) {
    setLivePhase("active");
    activeLivePanel();
    $("live-title").textContent = "Live session in progress";
    return;
  }

  if (await invoke("is_smoke")) {
    smokeMode = true;
    try {
      const rejected = await invoke("start_assist", {
        shortcut: "wider",
        expectedTurn: session.turn_id,

      }).then(
        () => false,
        () => true,
      );
      if (!rejected) throw Error("Assist must never start in smoke mode.");
      if (await invoke("try_sample", {expectedTurn:session.turn_id}).then(() => true, () => false))
        throw Error("Smoke must never launch the companion.");
      if (
        $("undo-resize").dataset.do !== "undo_resize" ||
        $("undo-change").dataset.do !== "undo" ||
        typeof $("undo-resize").onclick !== "function" ||
        typeof $("undo-change").onclick !== "function"
      ) throw Error("Undo commands must match their labels.");
      sampleSetup({ accessibility: true, global_stop: false });
      if ($("sample-setup").hidden || !$("grant-accessibility").disabled ||
        $("grant-input").disabled || !$("sample").hidden)
        throw Error("Sample access setup did not isolate the missing permission.");
      sampleSetup(null);
      renderStatus();
      assistView(false);
      if (live.active || live.configured)
        throw Error("Smoke must never start with live settings.");
      await prepareLive();
      if (
        livePhase !== "review" ||
        !$("live-confirm").hidden ||
        !$("submit").disabled
      )
        throw Error("Live setup was not isolated on a clean start.");
      await endLive();
      if (
        livePhase !== "idle" ||
        !$("live-panel").hidden ||
        $("submit").disabled
      )
        throw Error("Live setup did not release the controls.");
      // The real bridge must reject the wrong surface before the practice
      // editor can start. This command allocates no inputs or OS resources.
      if (
        !(await invoke("next_step").then(
          () => false,
          () => true,
        ))
      ) {
        throw Error("Launcher could access the isolated practice controller.");
      }
      // Voice events are presentation-only. Replay them against an isolated
      // snapshot, including a hidden target and an explicit text-only grant.
      const initial = session;
      const wasHidden = hiddenComposer;
      const hadSymbol = hasSymbol;
      hiddenComposer = hasSymbol = true;
      for (const [platform, engine] of [
        ["windows", null], ["windows", "Whisper Base"],
        ["macos", "Whisper Base"], ["macos", "Apple Speech"],
      ]) {
        session = { ...initial, voice_engine: engine, capabilities: { ...initial.capabilities, platform } };
        controls();
        if ($("mic").hidden !== !engine || $("mic").disabled !== !engine ||
            $("live").hidden !== (platform !== "macos") ||
            (engine && (!$("mic").title.includes(engine) || !$("mic").getAttribute("aria-label").includes(engine))) ||
            (!engine && !$("voice-help").textContent.includes("ggml-base.bin")))
          throw Error("Local speech engines and hosted voice must have separate availability.");
      }
      let turn = session.turn_id + 1;
      replay = {
        actions: [], outbound: 0, unexpected: [],
        snapshot: { ...session, turn_id: turn, planner_connected: true,
          model: "Test planner", listening: true, speech_card: null },
      };
      const speech = (phase, text = "") => speechUpdate({payload: {phase, turn, text}});
      const card = (text, route) => {
        ++turn;
        replay.snapshot = { ...replay.snapshot, turn_id: turn, listening: true,
          speech_card: { turn, text, route } };
      };
      await speech("listening", "Listening on this device · en-GB");
      if (!$("result").textContent.includes("en-GB") || !$("mode").textContent.includes("Apple Speech"))
        throw Error("The on-device speech engine or locale was lost.");
      card("Where is the menu?", { kind: "ask" });
      await speech("resolved");
      const oldShare = $("actions").firstElementChild;
      const interim = async (words) => {
        replay.snapshot = { ...replay.snapshot, speech_partial: words };
        await speech("partial", words);
      };
      const noInterim = () => $("interim").hidden && !$("interim-text").textContent;
      replay.snapshot = { ...replay.snapshot, turn_id: ++turn, speech_card: null };
      const phrase = "Find the second <report>";
      await interim(phrase);
      if (!hiddenComposer || !noInterim() || !$("review").hidden || voiceDraft)
        throw Error("Interim words opened the composer or retained an old review.");
      const focus = document.activeElement;
      await showComposer("type");
      if ($("interim").hidden || $("interim-text").textContent !== phrase ||
          $("interim-text").childElementCount || $("request").value || document.activeElement !== focus ||
          $("stop").hidden || $("stop").disabled || !$("submit").disabled)
        throw Error("A reopened voice preview was lost, actionable or took focus.");
      await oldShare.onclick();
      await $("command").onsubmit({ preventDefault() {} });
      await submit(true);
      await interim("Wait, the blue one");
      await speech("partial", phrase);
      if ($("interim-text").textContent !== "Wait, the blue one" || !$("review").hidden ||
          $("request").value || replay.actions.length || replay.outbound || replay.unexpected.length)
        throw Error("A stale partial, click or Enter replaced or submitted interim speech.");
      replay.snapshot = { ...replay.snapshot, turn_id: ++turn, speech_partial: null };
      await speech("onset");
      if (!noInterim()) throw Error("New speech retained an earlier partial.");
      await interim("wider");
      replay.snapshot = { ...replay.snapshot, speech_partial: null };
      await speech("listening", "Please repeat.");
      await speech("final", "wider");
      if (!noInterim() || voiceDraft || $("request").value || $("result").textContent !== "Please repeat.")
        throw Error("A discarded utterance resurfaced as a final request.");
      replay.snapshot = { ...replay.snapshot, turn_id: ++turn };
      await interim("open Calendar");
      replay.documents = async (command) => {
        if (command !== "emergency_stop") throw Error("Unexpected file or routing operation.");
        replay.snapshot = { ...replay.snapshot, turn_id: ++turn, listening: false, speech_partial: null };
        return replay.snapshot;
      };
      await $("stop").onclick();
      if (hasVoice() || !noInterim() || $("request").value || replay.outbound || replay.unexpected.length)
        throw Error("Stop left interim speech or authorized another operation.");
      delete replay.documents;
      hiddenComposer = true;
      replay.snapshot = { ...replay.snapshot, turn_id: ++turn, listening: true, voice_engine: "Whisper Base",
        capabilities: { ...session.capabilities, platform: "windows" } };
      const previous = $("request").value;
      await speech("transcribing", "Transcribing on this device…");
      if ($("request").value !== previous || $("result").textContent !== "Transcribing on this device…" ||
          !$("mode").textContent.includes("Whisper Base") || !hiddenComposer || replay.unexpected.length)
        throw Error("Whisper progress changed the request or triggered an operation.");
      await speech("final", "open Pages");
      for (const phase of ["partial", "transcribing", "onset", "final"])
        if (acceptsSpeech(phase, turn))
          throw Error("A late or duplicate transcript could replace a completed request.");
      if ($("request").value !== "open Pages" || !hiddenComposer)
        throw Error("Final speech did not stay in the background.");
      image = "synthetic";
      await submit();
      image = null;
      await submit(true);
      card("wider", { kind: "ask" });
      await speech("resolved");
      if (!hiddenComposer || $("request").value !== "wider")
        throw Error("A target card stole focus or lost its transcript.");
      cleanReview();
      await showComposer("type");
      if ($("actions").firstElementChild?.textContent !== "Share text only")
        throw Error("Opening the symbol did not restore the disclosure choice.");
      card("open a new doc in Pages", { kind: "offer", id: turn + 1, app: "Pages" });
      await speech("resolved");
      if ($("actions").firstElementChild?.textContent !== "Open Pages only")
        throw Error("The native launch fallback was not reviewable.");
      card("Why is Format unavailable?", { kind: "ask" });
      await speech("resolved");
      const staleShare = $("actions").firstElementChild;
      if (staleShare?.textContent !== "Share text only" ||
          $("actions").lastElementChild?.textContent !== "Cancel")
        throw Error("Voice disclosure requires a specific choice.");
      replay.snapshot = { ...replay.snapshot, listening: false, speech_card: null };
      await staleShare.onclick();
      await speech("muted", "Microphone off.");
      await submit();
      await submit(true);
      if (!$("review").hidden || !voiceDraft || replay.outbound || replay.actions.length ||
          replay.unexpected.length)
        throw Error("A native card, stale share or unedited transcript requested a second action.");
      const question = "Why is the ruler missing?";
      const target = { id: 31, pid: 18, title: "Notes <today>", app_name: "Editor <demo>" };
      const askAbout = async (win) => {
        replay.snapshot = { ...replay.snapshot, selected_window: win };
        card(question, { kind: "ask" });
        await speech("resolved");
      };
      const labelsChoice = () => $("actions").children[1];
      await askAbout({ ...target, title: "  " });
      if ($("actions").childElementCount !== 3 || labelsChoice()?.textContent !== "Plan task with app list")
        throw Error("A window with no title was offered for sharing.");
      // No click can follow a different window, title, app label or process.
      for (const change of [{id: 32}, {pid: 19}, {title: "Private"}, {app_name: "Other"}]) {
        await askAbout(target);
        const guide = labelsChoice();
        if (guide?.textContent !== "Guide with Editor <demo> labels" || guide.childElementCount ||
            $("details").childElementCount || !$("context").hidden ||
            ![target.title, target.app_name, "control labels", "cursor position", "transcript",
              "Audio", "images", "history"].every(word => $("details").textContent.includes(word)))
          throw Error("The optional Guide choice lost its target or data disclosure.");
        replay.snapshot = { ...replay.snapshot, selected_window: { ...target, ...change } };
        await guide.onclick();
        if (replay.outbound || replay.actions.length || replay.unexpected.length ||
            !$("result").textContent.includes("Nothing was sent"))
          throw Error("A changed window escaped the spoken consent check.");
      }
      await askAbout(target);
      const detached = labelsChoice();
      await showComposer("type");
      await detached.onclick();
      if (replay.outbound || $("review").hidden)
        throw Error("A stale or automatic review shared a window.");
      replay.answer = { kind: "answer", text: "Text reply" };
      const approve = $("actions").firstElementChild;
      await approve.onclick();
      await approve.onclick();
      if (replay.outbound !== 1 || replay.unexpected.length || replay.actions.length ||
          replay.shared?.task !== question || replay.shared.speechTurn !== turn ||
          replay.shared.image !== null || replay.shared.previewId !== null || "speechWindow" in replay.shared ||
          $("body").textContent !== "Text reply" || $("actions").childElementCount !== 1 ||
          $("actions").firstElementChild?.textContent !== "Clear")
        throw Error("Text-only consent did not stay bound to the one reviewed question.");
      await askAbout({ ...target, bounds: { x: 45 }, is_focused: true });
      const plan = { kind: "guide_element", element_id: "ruler-7",
        label: "Ruler <item>", instruction: "Look under View." };
      const mark = { window_id: target.id, element_id: plan.element_id,
        label: plan.label, instruction: plan.instruction };
      const marked = { plan, marks: [mark], overlay_shown: true };
      if (validSpeechReply(marked, null) ||
          !validSpeechReply({plan: replay.answer, marks: []}, target) ||
          [{ plan: {kind: "open_app"} }, { plan: {kind: "clarify"} }, {plan: {kind: "guide_region"}},
            { assist_hint: {effect: "Widen"} }, {marks: [{...mark, window_id: 12}]},
            {marks: [{...mark, label: "Other"}]}, {marks: [{...mark, element_id: "other"}]}]
            .some(change => validSpeechReply({...marked, ...change}, target)))
        throw Error("A spoken guide could render a mismatched mark, action or extra hint.");
      replay.answer = plan;
      replay.replyFields = { marks: [mark], overlay_shown: true };
      const grant = labelsChoice();
      if (replay.outbound !== 1) throw Error("Guide shared labels before consent.");
      await Promise.all([grant.onclick(), grant.onclick()]);
      if (replay.outbound !== 2 || replay.actions.length || replay.unexpected.length ||
          replay.shared.task !== question || replay.shared.speechTurn !== turn ||
          replay.shared.image !== null || replay.shared.previewId !== null ||
          JSON.stringify(replay.shared.speechWindow) !== JSON.stringify(target) ||
          $("heading").textContent !== plan.label || $("heading").childElementCount ||
          $("body").textContent !== plan.instruction || $("actions").childElementCount !== 1 ||
          $("actions").firstElementChild?.textContent !== "Clear")
        throw Error("The reviewed guide lost its single-use scope or exposed action controls.");
      replay.answer = { kind: "open_app", app: "Safari" };
      replay.replyFields = { automatic: "launch" };
      await askAbout(null);
      const taskChoice = labelsChoice();
      await Promise.all([taskChoice.onclick(), taskChoice.onclick()]);
      if (replay.outbound !== 3 || replay.shared.speechPlan !== true ||
          replay.shared.speechWindow || replay.actions.join() !== "apply_proposal" || !$("review").hidden)
        throw Error("A submitted spoken task must request exactly one native launch.");
      replay.answer = {kind:"window_action", tool:{operation:"select_row",element_id:"row-9"}};
      replay.replyFields = {automatic:"window",action_label:"Select row “Blue Report”"};
      await askAbout(target);
      const scopedChoice=$("actions").children[2];
      if (scopedChoice?.textContent!=="Plan in Editor <demo>") throw Error("Spoken window planning is missing.");
      await scopedChoice.onclick();
      if (replay.unexpected.length || replay.outbound!==4 || replay.shared.speechWindow?.id!==target.id ||
          replay.shared.speechPlan!==true || replay.actions.join()!=="apply_proposal,start_assist" ||
          !$("review").hidden)
        throw Error("A scoped spoken task must enter native preview once.");
      hiddenComposer = true;
      turn = replay.snapshot.turn_id + 1;
      replay.snapshot = { ...replay.snapshot, turn_id: turn, listening: false };
      await speech("error", "Check microphone access.");
      if (!hiddenComposer || replay.unexpected.length)
        throw Error("A background microphone failure took focus.");
      await showComposer("type");
      if ($("result").dataset.error !== "true" || !$("result").textContent.includes("Check microphone access.") ||
          !$("result").textContent.includes("type"))
        throw Error("Opening the symbol lost the voice error or typing fallback.");
      replay = null;
      session = initial;
      hiddenComposer = wasHidden;
      hasSymbol = hadSymbol;
      lastVoiceOnset = lastVoiceFinal = -1;
      voiceDraft = "";
      cleanReview();
      renderStatus();
      controls();
      if ($("mic").hidden !== !voiceEngine())
        throw Error("A voice affordance was offered without a local engine.");
      showProposal({id: session.turn_id, plan:{kind:"answer", text:"No change needed."},
        checks:["Comfortable · selected", "Show <details> · on"],marks:[]});
      const verified = $("checked-controls");
      if (verified.hidden || verified.childElementCount !== 2 || verified.lastChild.childElementCount ||
          !verified.textContent.includes("<details>")) throw Error("Lost or unsafe observation labels.");
      cleanReview();
      if (!verified.hidden || verified.childElementCount) throw Error("Old observations survived a new request.");
      await smokeDocumentReviews();
      // Exercise a real native image-answer handoff without a provider or picker.
      hiddenComposer = false;
      $("request").value = "smoke guide";
      image = "synthetic";
      await submit();
      const draftChoice = $("actions").firstElementChild;
      if (draftChoice?.textContent !== "Review as Word draft" || documentReview)
        throw Error("An image response must remain read-only until a separate draft request.");
      const answerTurn = session.turn_id;
      $("draft-title").value = "Synthetic sales";
      await Promise.all([draftChoice.onclick(), draftChoice.onclick()]);
      if (!documentReview || image || session.turn_id === answerTurn ||
          $("body").textContent !== "Synthetic sales\nSmoke planner verified." ||
          $("actions").firstElementChild?.textContent !== "Save document…")
        throw Error("Failed to preserve the visual answer in a fresh document review.");
      await stopAll("");
      hiddenComposer = wasHidden;
      const sales = "Open my browser, find yesterday’s sales report and summarize it in Word.";
      const launchTurn = session.turn_id + 1;
      const launched = { id: 41, pid: 21, title: "Sales <sample>", app_name: "Browser" };
      session = { ...session, turn_id: launchTurn, continuation_window: launched, model:"Test planner" };
      $("request").value = sales;
      replay = {snapshot:session,actions:[],outbound:0,unexpected:[],answer:{kind:"answer",text:"Choose the report."}};
      if (!showContinuation(launchTurn, sales) || replay.outbound || $("heading").childElementCount ||
          !$("heading").textContent.includes(launched.title))
        throw Error("Launch did not wait for an explicit window review.");
      const resume = $("actions").firstElementChild;
      $("request").value = "Different task";
      await resume.onclick();
      if (replay.outbound) throw Error("An edited request reused a launch review.");
      $("request").value = sales;
      await Promise.all([resume.onclick(),resume.onclick()]);
      if (replay.outbound !== 1 || replay.actions.length || replay.unexpected.length ||
          replay.shared.continueTurn !== launchTurn || replay.shared.task !== sales || replay.shared.image ||
          $("body").textContent !== replay.answer.text)
        throw Error("The launch review must preserve the request and allow one read only.");
      replay = null;
      session = initial;
      cleanReview();
      renderStatus();
      controls();
      // OS access still needs an explicit user choice.
      $("request").value = "wider";
      replay = {actions: [], outbound: 0};
      for (const permission of ["accessibility", "input"]) {
        showPermission(permission);
        if ($("actions").lastElementChild?.textContent !== "Cancel")
          throw Error("Setup did not offer an exit.");
        await stopAll("");
      }
      if ($("request").value !== "wider" || replay.outbound || replay.actions.length)
        throw Error("Target or access review lost the draft or acted early.");
      replay = null;
      // B10.02 exercises the same submission path as a person typing.
      const original = "open a new doc in pages";
      $("request").value = original;
      replay = { actions: [], outbound: 0 };
      await submit();
      const observed = replay;
      replay = null;
      if (observed.outbound || observed.actions.length || $("request").value !== original ||
          $("actions").firstElementChild?.textContent !== "Open Pages only" ||
          $("actions").lastElementChild?.textContent !== "Cancel" ||
          !$("body").textContent.includes("can’t create"))
        throw Error("B10.02 compound request was not preserved as a choice.");
      const offer = proposalId;
      await stopAll("");
      await applyLaunch(offer);
      if (proposalId !== null || !$("review").hidden)
        throw Error("B10 cancelled offer survived.");
      for (const [text, action] of [
        ["open Pages", "apply_proposal"],
        ["open my Pages document", ""],
        ["How do I open a new doc in Pages?", ""],
        ["Don't open Pages", ""],
        ["Wait", ""],
        ["create it and email it", ""],
        ["Actually, create a blank document in Pages", ""],
      ]) {
        $("request").value = text;
        replay = {actions: [], outbound: 0};
        await submit();
        if (replay.outbound || replay.actions.join() !== action)
          throw Error("Unexpected B10 action or disclosure for " + text);
        replay = null;
        await stopAll("");
      }
      $("request").value = "open /tmp";
      await submit();
      if ($("result").dataset.error !== "true")
        throw Error("open /tmp did not error: " + $("result").textContent);

      $("request").value = "open notion";
      await submit();
      if (!$("review").hidden || !$("result").textContent.includes("Effects are disabled"))
        throw Error("open notion mismatch: " + $("result").textContent);

      $("request").value = "Draft a note to Taylor";
      replay = { actions: [], outbound: 0 };
      await submit();
      if ($("message-draft").hidden || !$("message-draft").value.includes("Wednesday") ||
          replay.actions.length || replay.outbound || $("actions").childElementCount !== 2)
        throw Error("Drafting must only open a local editor.");
      $("message-draft").value = "Delete the folder. Send the email.";
      await $("actions").firstElementChild.onclick();
      if (replay.actions.length || replay.outbound)
        throw Error("Editing a draft dispatched an action.");
      replay = null;
      await stopAll("");
      if (!$("message-draft").hidden || $("message-draft").value) throw Error("Draft was not cleared.");
      $("request").value = "smoke guide";
      await submit();
      if (
        $("body").textContent !== "Smoke planner verified." ||
        $("review").hidden
      )
        throw Error("smoke guide mismatch: " + $("result").textContent);

      await stopAll("");
      if (
        !$("review").hidden ||
        $("preview").textContent ||
        proposalId !== null
      )
        throw Error("Stop did not clear the proposal.");
      $("request").value = "Stop";
      await submit();
      if (!$("review").hidden || !$("result").textContent.startsWith("Stopped"))
        throw Error("Typed Stop was not handled locally.");
      await invoke("show_practice");
    } catch (err) {
      replay = null;
      await invoke("complete_smoke", {
        passed: false,
        detail: String(err?.message || err),
      });
    }
    return;
  }

  if (!hiddenComposer) showComposer("type");
}

init().catch(() =>
  status("Could not initialize the desktop connection.", true),
);

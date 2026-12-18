import { bindAccessChecks } from "./access-checks.js";
import { connectPi, taskActivity } from "./pi-bridge.js";
import { bindAssistPanel } from "./assist-panel.js";
import { bindLivePanel } from "./live-panel.js";
import { bindSourcesPanel, windowTitle } from "./sources-panel.js";
import { bindSettingsPanel } from "./settings-panel.js";
import { bindConsentCards, createReview } from "./consent-cards.js";
import { bindVoiceUI, bindSpeaker } from "./voice-ui.js";

// Only the native session can mark a completed, bound task as routine.
// Execution authority, live window tracking, overlay rendering, and global Esc×2 live in Rust.
const $ = (id) => document.getElementById(id);
const nativeInvoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;
let smoke = null;
const invoke =
  nativeInvoke &&
  ((command, args) =>
    smoke ? smoke.invokeSmoke(nativeInvoke, command, args) : nativeInvoke(command, args));

// Keep a single view of the current native snapshot and cancellation epoch.
// Panel-specific timers, tickets, and grants stay private to their owners.
const state = {
  smokeMode: false,
  session: {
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
  },
  image: null,
  pixels: null,
  epoch: 0,
  planning: false,
  issuing: false,
  proposalId: null,
  documentReview: null,
  speechReview: null,
  scopeReview: null,
  busy: false,
  live: { supported: false, configured: false, active: false },
  livePhase: "idle",
  subscribed: false,
  assisting: false,
  hasSymbol: false,
  hiddenComposer: true,
  yieldedByAssist: false,
  openingComposer: false,
  speechRevision: 0,
  typedDraft: false,
  switchingToVoice: false,
  voiceDraft: "",
};
let previewId = null;
let awaitingReceipt = false;
let takingOver = null;
let lastSize = "";
const hasVoice = () =>
  state.session.listening || state.session.starting_voice || state.session.stopping_voice;

const ui = { state, $, invoke, status, renderStatus, controls, resize, hasVoice, stopAll };
const activity = taskActivity(ui);
const speaker = bindSpeaker(ui);
const review = createReview(ui, clearPreview);
const { cleanReview } = review;
const onTurnSettled = (turn) => voice.maybeResumeContinuous(turn);
const assist = bindAssistPanel(ui, {
  cleanReview,
  idleMessage,
  targetLabel,
  requestPlan,
  submit,
  speaker,
  revealDecision,
  onTurnSettled,
});
const livePanel = bindLivePanel(ui, { targetLabel });
const { liveUpdate, endLive, finishLive, resumeLive } = livePanel;
const sources = bindSourcesPanel(ui, {
  menu,
  idleMessage,
  openSettings: () => toggleSettings(true),
  review,
  requestPlan,
  muteForSelect: (turn) => {
    voice.revoke();
    return shell("mute", turn);
  },
});
const { clearImage, refreshWindows, changeScope, renderPrevious } = sources;
const { toggleSettings } = bindSettingsPanel(ui, { idleMessage, menu, changeScope });
const cards = bindConsentCards(ui, {
  speaker,
  assist,
  review,
  requestPlan,
  clearImage,
  onTurnSettled,
  revealDecision,
});
const { showProposal } = cards;
const voice = bindVoiceUI(ui, {
  speaker,
  shell,
  hasLocalDraft,
  retireAssist: assist.retireAssist,
  review,
  cards,
});
const {
  clearInterim,
  showInterim,
  voiceError,
  voiceEngine,
  noVoice,
  renderTranscript,
  renderSpeechCard,
  speechUpdate,
} = voice;

function menu(open) {
  $("options").hidden = !open;
  $("more").setAttribute("aria-expanded", String(open));
  if (open) refreshWindows();
  controls();
  resize();
}

async function shell(action, expectedTurn = state.session.turn_id) {
  if (action === "voice" || action === "mute") speaker.cancel();
  if (
    action === "collapse" &&
    (state.planning || state.issuing || state.session.controller_state === "issuing")
  )
    return false;
  try {
    const requested = action === "collapse" && hasLocalDraft() ? "collapse_protected" : action;
    await invoke("shell_action", { action: requested, expectedTurn });
    if (action === "collapse") {
      state.hiddenComposer = true;
      state.yieldedByAssist = false;
      ++state.speechRevision;
      voice.hideActivity();
    }
    if (action === "collapse" || action === "mute") clearInterim();
    return true;
  } catch (err) {
    if (action === "voice") voiceError(err);
    else status(err, true);
    return false;
  }
}

async function showComposer(kind) {
  state.hiddenComposer = false;
  state.yieldedByAssist = false;
  state.openingComposer = true;
  // A sleeping WebView may have missed every intermediate speech event.
  // Only a user opening the symbol may move focus to the composer.
  const revision = state.speechRevision;
  const generation = state.epoch;
  const current = await invoke("session_status").catch(() => null);
  state.openingComposer = false;
  if (state.hiddenComposer || revision !== state.speechRevision || generation !== state.epoch) return;
  if (current && current.turn_id >= state.session.turn_id) {
    state.session = current;
    clearInterim();
    if (!voice.restoreVoiceError() && !renderSpeechCard()) showInterim();
    renderStatus();
    controls();
  }
  if (Number.isSafeInteger(kind?.voice_turn)) {
    // A compact mic gesture opens the same composer as a direct mic click.
    // A queued gesture cannot restart listening after the turn changes.
    if (current && current.turn_id === kind.voice_turn) voice.requestVoice({ payload: kind.voice_turn });
  } else if (kind === "settings" && !state.busy && !state.assisting && !hasVoice() && state.livePhase === "idle") {
    menu(false);
    toggleSettings(true);
  } else if (
    !state.voiceDraft &&
    $("interim").hidden &&
    $("result").dataset.error !== "true" &&
    state.livePhase === "idle" &&
    $("assist-panel").hidden &&
    $("config").hidden
  ) {
    $("request").focus();
  }
  resize();
}

function revealDecision() {
  // The isolated replay models visibility via hiddenComposer. The real
  // smoke WebView stays hidden even during a simulated foreground request.
  if (state.hasSymbol && (state.hiddenComposer || (!smoke?.simulatingRequest() && document.hidden)))
    void shell("type");
}

function hasLocalDraft() {
  return (
    state.typedDraft ||
    takingOver ||
    state.image ||
    (state.documentReview && !state.documentReview.spoken) ||
    state.livePhase !== "idle" ||
    !$("config").hidden ||
    !$("assist-panel").hidden ||
    !$("sample-setup").hidden
  );
}

$("more").onclick = () => menu($("options").hidden);
$("collapse").onclick = () => shell("collapse");
$("quit").onclick = () => shell("quit");
$("options").addEventListener(
  "click",
  (e) => {
    const id = e.target.closest("button")?.id;
    if (id && !["access-request", "access-refresh", "refresh-windows", "quit", "privacy", "skill-save", "skill-remove"].includes(id))
      menu(false);
  },
  true,
);
$("options").addEventListener("toggle", resize, true);
new ResizeObserver(() => resize()).observe(document.querySelector("main"));

function targetLabel() {
  const win = state.session.selected_window;
  return win ? windowTitle(win) : "";
}

function clearPreview() {
  previewId = null;
  $("preview").hidden = true;
  $("preview").textContent = "";
}
function showPreview({ payload }) {
  if (
    !state.planning ||
    previewId !== state.epoch ||
    payload?.id !== previewId ||
    typeof payload?.text !== "string"
  )
    return;
  const el = $("preview");
  el.textContent = payload.text.slice(0, 500);
  el.hidden = false;
}

function status(text, error = false) {
  delete $("result").dataset.voiceTurn;
  $("result").textContent = typeof text === "string" ? text : "Request failed. Check your settings.";
  $("result").dataset.error = String(error);
}

function resize() {
  const expanded =
    !$("options").hidden ||
    !$("sample-setup").hidden ||
    !$("assist-panel").hidden ||
    !$("config").hidden ||
    !$("review").hidden ||
    $("activity").open ||
    !$("reconcile").hidden ||
    !!state.image ||
    state.livePhase !== "idle";
  const height = Math.ceil(document.querySelector("main").getBoundingClientRect().height);
  const size = [expanded, height].join();
  if (invoke && size !== lastSize) {
    lastSize = size;
    invoke("expand_launcher", { expanded, height }).catch(() => {});
  }
}

const renderCapabilities = bindAccessChecks(ui);

// Stopping retires the worker's UI ticket immediately. If a write was already
// authorized, keep controls locked until its independent readback settles.
async function awaitReceipt() {
  if (awaitingReceipt || state.session.controller_state !== "issuing") return;
  awaitingReceipt = true;
  try {
    while (state.session.controller_state === "issuing") {
      const snapshot = state.session;
      await new Promise((resolve) => setTimeout(resolve, 120));
      if (snapshot !== state.session) continue;
      const next = await invoke("session_status").catch(() => null);
      if (snapshot !== state.session || !next || next.controller_state === "issuing") continue;
      state.session = next;
      renderStatus();
      controls();
      resize();
    }
  } finally {
    awaitingReceipt = false;
  }
}

$("privacy").onclick = async () => {
  const resume = !!state.session.private;
  if (!resume) {
    speaker.cancel();
    if (!(await stopAll(""))) return;
  }
  try {
    state.session = await invoke("private_handoff", { expected: state.session.turn_id, resume });
    voice.revoke();
    cleanReview();
    renderStatus();
    controls();
    resize();
    status(
      resume
        ? "Ready. Choose a clean window and resume your request."
        : "Private mode. Microphone, overlays and planner sharing are off.",
    );
  } catch (e) {
    status(e, true);
  }
};
function renderStatus() {
  $("pages-access").hidden = state.session.capabilities.platform !== "macos";
  $("privacy").textContent = state.session.private ? "Resume from private mode" : "Pause for private work";
  voice.renderVoiceScope();
  renderPrevious();
  void awaitReceipt();
  const win = state.session.selected_window;
  if (win) {
    $("mode").textContent = `Guide · ${win.app_name}`;
  } else if (state.session.planner_connected) {
    $("mode").textContent = state.session.model;
  } else {
    $("mode").textContent = "Model setup";
  }

  $("connected").textContent = state.session.planner_connected
    ? `Configured (${state.session.model} · ${state.session.protocol === "responses" ? "Responses" : "Chat"})${state.session.has_key ? " · key in memory." : " · no key."}`
    : "Connect a model for natural requests. Practice works offline.";

  renderCapabilities();
  const selected = $("window-select");
  if (win && !Array.from(selected.options).some((option) => option.value === String(win.id))) {
    selected.add(new Option(windowTitle(win), String(win.id)));
  }
  selected.value = win ? String(win.id) : "";
  $("capture-window").title = !state.session.capabilities.screen_capture
    ? "Window capture unavailable. Check OS permissions or attach a static image."
    : "Preview the selected window before sending";
  $("context").textContent = win ? "Using " + windowTitle(win) : "";
  const speechPlan = state.planning && !!state.voiceDraft;
  $("context").hidden =
    speechPlan ||
    !!state.speechReview ||
    !!state.documentReview ||
    !win ||
    !$("assist-panel").hidden ||
    state.livePhase !== "idle";
  $("sharing").hidden =
    ["window", "launch", "continuation", "excerpt", "editor_access", "search"].includes(state.scopeReview) ||
    state.session.private ||
    !state.session.planner_connected ||
    (hasVoice() && !state.planning && !!state.speechReview);
  const included = win
    ? "window title, control text, up to 3 state checks, visible row names, cursor and up to 10 verified steps"
    : "";
  const typed = [included, state.image ? "image" : ""].filter(Boolean);
  const model = state.session.model;
  if (speechPlan) $("sharing").textContent = voice.speechDisclosure(win);
  else if (
    hasVoice() ||
    (voiceEngine() && !state.image && !win && (!$("request").value || state.voiceDraft))
  )
    $("sharing").textContent = voice.micDisclosure();
  else
    $("sharing").textContent =
      model + " receives your request, local date, platform, installed app names and default browser. " +
      "Typing also shares " + ["recent turns", ...typed].join(", ") + ". The model receives action results, capability and control states. Routine actions run automatically." + voice.searchDisclosure();

  const reconId = state.session.pending_reconciliation_id;
  $("reconcile").hidden = reconId == null;
  if (reconId != null) {
    $("reconcile-confirm").onclick = async () => {
      const origin = document.activeElement;
      try {
        state.session = await invoke("reconcile_ack", { id: reconId });
        renderStatus();
        controls();
        resize();
        if (origin === $("reconcile-confirm")) restoreDraftFocus(origin);
        status("Reconciliation recorded. Ready for the next instruction.");
        void onTurnSettled(state.session.turn_id);
      } catch (e) {
        status(e, true);
      }
    };
  }

  $("request").placeholder = "Ask or speak…";
}

function idleMessage() {
  status(state.image ? "Review this image before sharing it." : "");
}

// A local Stop or reconciliation can remove the focused control. Never
// reclaim focus from a newer choice or from an app outside the composer.
function restoreDraftFocus(origin) {
  if (
    state.hiddenComposer ||
    state.voiceDraft ||
    hasVoice() ||
    !document.hasFocus() ||
    document.hidden ||
    $("request").disabled ||
    !$("config").hidden ||
    !$("options").hidden ||
    (document.activeElement !== origin && document.activeElement !== document.body)
  )
    return;
  $("request").focus();
}

function controls() {
  const activeWork =
    voice.sharing ||
    state.switchingToVoice ||
    hasVoice() ||
    state.issuing ||
    state.session.controller_state === "issuing" ||
    state.assisting ||
    state.busy ||
    state.planning ||
    state.session.active_mark_count > 0 ||
    !!state.proposalId ||
    ["starting", "active", "stopping"].includes(state.livePhase);
  $("stop").hidden = !activeWork;
  const engine = voiceEngine();
  const stopping = !!state.session.stopping_voice;
  $("mic").setAttribute("aria-pressed", String(!!hasVoice() && !stopping && !state.planning));
  const micLabel =
    (stopping
      ? "Stopping microphone"
      : state.planning
        ? "Stop planning and speak a new request"
        : hasVoice()
          ? "Mute microphone"
          : "Start hands-free listening") +
    " · " +
    (engine || "Local voice") +
    " on this device" + (hasVoice() ? "" : ". " + voice.micDisclosure());
  $("mic").title = micLabel;
  $("mic").setAttribute("aria-label", micLabel);
  $("voice-help").textContent = engine
    ? "Click the microphone, describe your goal and pause when you finish."
    : noVoice();
  $("guide-help").textContent =
    "Ask for guidance to keep the window unchanged. To make a change, describe the outcome you want.";
  if (stopping) $("mode").textContent = "Stopping microphone…";
  else if (state.session.listening && state.speechReview && !state.planning)
    $("mode").textContent = "Mic on · Review your request";
  else if (hasVoice() && !state.planning)
    $("mode").textContent =
      (state.session.listening ? "Listening" : "Starting microphone") + " · " + (engine || "On device");
  else if (activeWork && state.livePhase === "idle" && $("assist-panel").hidden)
    $("mode").textContent = state.issuing ? "Checking…" : state.proposalId ? "Review" : "Working…";
  $("stop").disabled = state.livePhase === "stopping";
  const locked =
    !$("sample-setup").hidden ||
    !$("assist-panel").hidden ||
    state.issuing ||
    state.busy ||
    state.session.controller_state === "issuing" ||
    state.session.pending_reconciliation_id != null ||
    state.livePhase !== "idle";
  const choosing =
    !activeWork &&
    !locked &&
    !state.image &&
    !state.voiceDraft &&
    $("review").hidden &&
    $("config").hidden &&
    $("options").hidden;
  const createdWhileListening =
    !!state.session.previous_window?.created &&
    !!hasVoice() &&
    !state.session.stopping_voice &&
    !state.planning &&
    !state.speechReview &&
    !state.proposalId &&
    $("interim").hidden &&
    !locked &&
    !state.image &&
    !state.voiceDraft &&
    $("review").hidden &&
    $("config").hidden &&
    $("options").hidden;
  $("previous-window").hidden =
    (!choosing && !createdWhileListening) ||
    !state.session.previous_window ||
    !!state.session.selected_window ||
    !$("previous-window").onclick;
  if ($("quick-connect")) {
    $("quick-connect").hidden =
      state.session.planner_connected ||
      state.smokeMode ||
      state.session.private ||
      !choosing;
  }
  $("detach-window").hidden = !choosing || !state.session.selected_window;
  $("sample").hidden =
    state.session.capabilities.platform !== "macos" ||
    !!state.session.selected_window ||
    !!state.image ||
    activeWork ||
    locked;
  $("sample").disabled = locked || state.planning || !state.subscribed;
  $("assist").disabled = locked || state.planning || !state.subscribed;
  $("live").hidden = state.session.capabilities.platform !== "macos";
  $("live").disabled = $("live").hidden || locked || !state.subscribed;
  $("live").title = !state.live.supported
    ? "Live microphone guidance requires macOS."
    : "Review what is shared before starting.";
  for (const btn of document.querySelectorAll(".swatch")) btn.disabled = locked;
  const listening = !!hasVoice() && !state.typedDraft && !state.planning;
  const uneditedSpeech = listening || (!!state.voiceDraft && !state.planning);
  const deciding = !!state.documentReview || !!state.scopeReview;
  $("submit").disabled = state.switchingToVoice || locked || uneditedSpeech || deciding;
  $("disconnect").disabled = state.busy || state.issuing;
  $("connect").disabled = state.busy || state.issuing;
  for (const key of ["install-voice", "start-local", "save-profile", "restore-profile", "forget-profile"])
    $(key).disabled = state.busy || state.issuing || state.planning;
  $("submit").hidden = listening || !!state.voiceDraft;
  $("submit").textContent = state.planning ? "Stop" : "↑";
  $("submit").setAttribute("aria-label", state.planning ? "Stop" : "Send request");
  $("submit").title = deciding
    ? "Choose a review option or edit your request"
    : listening && !state.voiceDraft
      ? "Listening for a complete request"
      : uneditedSpeech
        ? "Edit the transcript to start a new request"
        : state.planning
          ? "Stop"
          : "Send request";
  $("mic").hidden = !engine && !hasVoice();
  $("mic").disabled =
    $("mic").hidden ||
    stopping ||
    state.switchingToVoice ||
    ((state.planning || !hasVoice()) && (locked || !!state.image || !!state.documentReview)) ||
    (state.planning && (state.assisting || hasLocalDraft()));
  $("collapse").disabled = state.planning || state.issuing || state.session.controller_state === "issuing";
  $("collapse").hidden = !state.hasSymbol;
  $("more").disabled = hasVoice() || state.planning || locked || state.assisting || !!state.documentReview;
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
  $("draft-title").disabled = locked || state.planning;
  $("preview-text").disabled =
    locked ||
    state.planning ||
    !state.session.selected_window ||
    !state.session.planner_connected ||
    !!state.image ||
    hasVoice() ||
    !!state.voiceDraft;
  $("capture-window").disabled =
    locked ||
    !state.session.selected_window ||
    !state.session.planner_connected ||
    !state.session.capabilities.screen_capture;
  if (state.session.private) {
    for (const id of [
      "mic",
      "submit",
      "attach",
      "live",
      "capture-window",
      "assist",
      "window-select",
      "previous-window",
      "preview-text",
      "sample",
      "settings",
    ])
      $(id).disabled = true;
    $("mode").textContent = "Private";
    $("sharing").hidden = true;
  }
  renderTranscript();
  voice.renderActivity();
}

async function stopAll(
  message = "Stopped. Live overlay and pending proposals cleared.",
  editingTurn = null,
) {
  const origin = document.activeElement;
  const leavingReview = origin === $("stop") || $("review").contains(origin);
  speaker.cancel();
  voice.revoke();
  if (assist.cancelAssist()) message = "Stopped. Inspect the window for any change already issued.";
  const id = ++state.epoch;
  state.planning = false;
  state.yieldedByAssist = false;
  activity.clear();
  cleanReview();
  clearImage();
  resize();
  if (invoke) {
    try {
      const next = await invoke("emergency_stop", editingTurn == null ? {} : { editingTurn });
      if (id !== state.epoch) return;
      if (!Number.isSafeInteger(next?.turn_id) || next.turn_id < state.session.turn_id)
        throw Error("Missing Stop receipt");
      state.session = next;
    } catch {
      if (id === state.epoch) status("Could not confirm that the native session stopped.", true);
      return false;
    }
  }
  renderStatus();
  controls();
  resize();
  if (leavingReview) restoreDraftFocus(origin);
  if (message)
    status(state.issuing ? "Stopped pending work. Check the result of any action already sent." : message);
  return true;
}

async function submit() {
  speaker.cancel();
  if (
    state.switchingToVoice ||
    state.assisting ||
    state.documentReview ||
    state.scopeReview ||
    !$("interim").hidden ||
    !$("assist-panel").hidden
  )
    return;
  if (
    state.issuing ||
    state.busy ||
    state.livePhase !== "idle" ||
    !invoke ||
    state.session.controller_state === "issuing" ||
    state.session.pending_reconciliation_id != null
  )
    return;
  if (state.planning) {
    await stopAll("Stopped the pending request.");
    return;
  }
  // A transcript never re-enters the typed router, including after Mute or
  // Stop. Only editing the field creates a new, independently typed request.
  if (hasVoice() || state.voiceDraft) {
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
  state.typedDraft = false;
  const generation = ++state.epoch;
  // Every path to remote inference crosses this boundary, including images.
  if (state.voiceDraft || hasVoice()) return;
  if (!state.session.planner_connected && !state.smokeMode) {
    status("Connect a model in Settings to interpret your request. Your draft is here.");
    return;
  }

  return requestPlan(task, generation);
}

async function requestPlan(
  task,
  generation,
  continueTurn = null,
  taskTurn = null,
  excerptTurn = null,
  review = null,
  continueActions = false,
  resumeGoal = null,
) {
  if (resumeGoal === null && !review && continueTurn === null && taskTurn === null) activity.clear();
  state.planning = true;
  controls();
  if (resumeGoal !== null) {
    $("sharing").hidden = false;
    $("sharing").textContent = "Original request · verified steps · app inventory";
  } else if (excerptTurn !== null || review?.kind === "excerpt") {
    $("sharing").hidden = false;
    $("sharing").textContent = "Planner input · excerpt, reviewed request and local task date only";
  } else if (review) {
    $("sharing").hidden = false;
    $("sharing").textContent = review.labelsOnly
      ? review.scope === "guide"
        ? "Planner input · request and window labels"
        : "Planner input · request, window labels, date and apps"
      : {
          create: "Checking the reviewed editor locally",
          edit: "Checking the reviewed selection locally",
          window: "Checking the reviewed window locally",
          frame: "Planner input · request, labels and one marked window image",
        }[review.kind];
  } else if (taskTurn !== null) {
    $("sharing").hidden = false;
    $("sharing").textContent =
      "Planner input · original task and date, verified steps and current window context";
  } else if (continueTurn !== null) {
    $("sharing").hidden = false;
    $("sharing").textContent =
      "Planner input · original request, task date and approved window labels, title, layout and cursor";
  }
  status(
    resumeGoal !== null ? "Step verified. Working on the remaining request…" : review
      ? "Checking your approved step…"
      : taskTurn !== null
        ? "Step verified. Checking the window for the next action…"
        : continueTurn !== null
          ? "Checking the verified window and planning…"
          : state.session.selected_window
            ? `Observing ${state.session.selected_window.app_name} and planning…`
            : "Planning…",
  );
  let retryVoice = false;
  try {
    previewId = generation;
    const reply = await invoke("propose", {
      task,
      image: state.image,
      ...(review ? { reviewTurn: review.id, ...(review.labelsOnly ? { labelsOnly: true } : {}) } : {}),
      continueTurn,
      ...(continueActions ? { continueActions: true } : {}),
      ...(resumeGoal !== null ? { resumeGoal } : {}),
      taskTurn,
      ...(excerptTurn === null ? {} : { excerptTurn }),
      expectedTurn: state.session.turn_id,
      previewId: generation,
    });
    if (generation !== state.epoch) return;
    clearPreview();
    const next = await invoke("session_status");
    if (generation === state.epoch) {
      state.session = next;
      renderStatus();
      if (next.turn_id === reply.id) {
        if (review?.kind === "window" && reply.automatic === "window")
          $("sharing").textContent = "Local window change · no image or control labels sent";
        await showProposal(reply, task);
      }
    }
  } catch (e) {
    const next = await invoke("session_status").catch(() => state.session);
    if (generation === state.epoch) {
      clearPreview();
      state.session = next;
      renderStatus();
      status(e, true);
      retryVoice = !!state.voiceDraft;
    }
  } finally {
    if (generation === state.epoch) {
      state.planning = false;
      controls();
      resize();
      if (retryVoice) void onTurnSettled(state.session.turn_id);
    }
  }
}

// Holding Enter must not cycle the form from Send to Stop and back to Send.
$("command").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && event.repeat) event.preventDefault();
});
$("command").onsubmit = async (e) => {
  e.preventDefault();
  const draft = $("request").value;
  if (takingOver && !(await takingOver)) return;
  if ($("request").value === draft) await submit();
};
$("request").oninput = () => {
  speaker.cancel();
  voice.clearVoiceError();
  if (state.voiceDraft && $("request").value.trim() === state.voiceDraft.trim()) return;
  ++state.speechRevision;
  clearInterim();
  const disclosureChanged = state.voiceDraft || state.typedDraft !== !!$("request").value;
  state.typedDraft = !!$("request").value;
  state.voiceDraft = "";
  if (disclosureChanged) renderStatus();
  controls();
  if (
    !takingOver &&
    (state.switchingToVoice ||
      hasVoice() ||
      state.assisting ||
      state.planning ||
      state.proposalId ||
      !$("review").hidden)
  ) {
    const editingTurn = state.planning ? null : state.proposalId;
    takingOver = stopAll("Previous request cleared.", editingTurn).finally(() => {
      takingOver = null;
    });
  }
};
$("stop").onclick = () => (state.livePhase === "idle" ? stopAll() : endLive());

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

document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (!$("stop").hidden) return void (state.livePhase === "idle" ? stopAll() : endLive());
  if (!$("options").hidden) {
    menu(false);
    $("more").focus();
    return;
  }
  if (state.livePhase !== "idle") return void endLive();
  if (!$("config").hidden) {
    toggleSettings(false);
    return;
  }
  if (
    state.hasSymbol &&
    $("assist-panel").hidden &&
    $("sample-setup").hidden &&
    !state.image &&
    $("review").hidden
  )
    return void shell("collapse");
  stopAll();
});

async function init() {
  if (!invoke) {
    $("submit").disabled = true;
    return status("Open the native app to run desktop tasks.", true);
  }
  if (listen) {
    await listen("symbol:open", ({ payload }) => showComposer(payload));
    await listen("symbol:voice-request", voice.requestVoice);
    await listen("symbol:yielded", assist.yielded);
    await listen("symbol:notice", ({ payload }) => {
      status(payload, true);
      resize();
    });
    await connectPi(listen, nativeInvoke, activity.update);
    await listen("handsfree:update", (event) => {
      if (event.payload?.phase === "onset") activity.clear();
      return speechUpdate(event);
    });
    await listen("handsfree:activity", voice.activityUpdate);
    await listen("assist:update", assist.assistUpdate);
    await listen("live:update", liveUpdate);
    await listen("reply:quiet", ({ payload }) => speaker.cancel(payload));
    await listen("tab:pair", sources.showPairing);
    await listen("session:preview", showPreview);
    await listen("session:guide", ({ payload }) => {
      if (!state.planning || payload.id !== state.proposalId || payload.id !== state.session.turn_id)
        return;
      $("heading").textContent = payload.label;
      $("body").textContent = payload.instruction;
      resize();
    });
    await listen("session:stopped", async (event) => {
      speaker.cancel();
      activity.clear();
      voice.revoke();
      const reason = event.payload?.reason;
      assist.cancelAssist();
      if (state.livePhase !== "idle") finishLive("Live sharing stopped.");
      const id = ++state.epoch;
      state.planning = false;
      state.yieldedByAssist = false;
      cleanReview();
      clearImage();
      resize();
      const next = await invoke("session_status").catch(() => state.session);
      if (id !== state.epoch) return;
      state.session = next;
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
  state.hasSymbol = initialShell.symbol;
  state.hiddenComposer = state.hasSymbol && !initialShell.open;
  state.session = await invoke("session_status");
  if (state.session.assisting) {
    state.session = await invoke("emergency_stop");
  }
  state.live = await invoke("live_status");
  state.subscribed = !!listen;
  renderStatus();
  controls();
  idleMessage();
  resize();
  if (resumeLive()) return;

  if (await invoke("is_smoke")) {
    state.smokeMode = true;
    try {
      smoke = await import("./launcher-smoke.js");
      await smoke.runLauncherSmoke(ui, { submit, showComposer, voice, review, assist, livePanel, cards });
    } catch (err) {
      smoke = null;
      await invoke("complete_smoke", {
        passed: false,
        detail: String(err?.message || err),
      });
    }
    return;
  }

  if (!state.hiddenComposer) showComposer("type");
}

init().catch(() => status("Could not initialize the desktop connection.", true));

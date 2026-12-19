// Hosted microphone and window sharing has a separate opt-in lifecycle.
export function bindLivePanel(
  { state, $, invoke, status, renderStatus, controls, resize, stopAll },
  { targetLabel },
) {
  let liveTicket = 0;
  function setLivePhase(phase) {
    state.livePhase = phase;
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

  function liveBlocker() {
    if (!state.live.supported)
      return "Live microphone guidance is currently available in the macOS app. Typed guidance is available on this device.";
    if (!state.live.configured)
      return "Live uses a separate Gemini Live connection. Set SKY_LIVE_URL, SKY_LIVE_KEY and SKY_LIVE_MODEL in the launch environment, then reopen the app. Never paste credentials into the request box.";
    if (!state.session.selected_window) return "Select one window above, then choose Live again.";
    if (!state.session.capabilities.screen_capture)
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

  function resumeLive() {
    if (!state.live.active) return false;
    setLivePhase("active");
    activeLivePanel();
    $("live-title").textContent = "Live session in progress";
    return true;
  }

  function finishLive(message, error = false) {
    ++liveTicket;
    ++state.epoch;
    state.live.active = false;
    clearLiveWords();
    setLivePhase("idle");
    renderStatus();
    status(message, error);
  }

  async function prepareLive() {
    if (!state.subscribed || state.livePhase !== "idle" || state.busy || state.issuing) return;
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
    if (!stopped) return finishLive("Could not prepare Live safely. Try again.", true);
    try {
      const info = await invoke("live_status");
      if (ticket !== liveTicket) return;
      state.live = info;
      if (resumeLive()) return;
      const blocker = liveBlocker();
      status("No microphone or window sharing has started.");
      $("live-stage").textContent = blocker ? "Before you start" : "Confirm live guidance";
      $("live-title").textContent = blocker ? "Live setup" : "Share with Gemini Live?";
      $("live-target").textContent = targetLabel();
      $("live-description").textContent =
        blocker ||
        "Gemini Live will receive your microphone audio and images of this window, including visible text, through your configured connection. The app keeps no recording. You control the computer and replies appear on screen without spoken playback.";
      $("live-confirm").hidden = !!blocker;
      $("live-dismiss").focus();
    } catch {
      if (ticket === liveTicket) finishLive("Could not check the Live connection.", true);
    }
  }

  async function beginLive() {
    if (state.livePhase !== "review" || $("live-confirm").hidden || liveBlocker()) return;
    const ticket = ++liveTicket;
    setLivePhase("starting");
    activeLivePanel();
    try {
      const info = await invoke("start_live");
      if (ticket !== liveTicket) {
        // Stop requested while native permission or transport was pending.
        if (info.active && state.livePhase === "idle") await invoke("stop_live");
        return;
      }
      state.live = info;
      if (!state.live.active) {
        finishLive("Could not start Live. Check your microphone and window permissions.", true);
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
    if (state.livePhase === "idle" || state.livePhase === "stopping") return;
    if (state.livePhase === "review") {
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
        state.session = await invoke("emergency_stop");
        if (ticket === liveTicket) finishLive("Live sharing stopped.");
      } catch {
        if (ticket !== liveTicket) return;
        setLivePhase("active");
        $("live-title").textContent = "Stop unconfirmed. Try again or quit the app.";
      }
    }
  }

  function liveUpdate({ payload }) {
    if (state.livePhase !== "active" && state.livePhase !== "starting") return;
    const kind = payload?.kind;
    const text = typeof payload?.text === "string" ? payload.text.slice(-1200) : "";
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
        finishLive("Live interrupted. Check your connection and permissions.", true);
        break;
    }
  }
  if ($("live")) $("live").onclick = prepareLive;
  $("live-confirm").onclick = beginLive;
  $("live-dismiss").onclick = endLive;
  window.addEventListener("pagehide", () => {
    if (state.livePhase === "starting" || state.livePhase === "active") invoke("stop_live").catch(() => {});
  });

  return { liveUpdate, prepareLive, endLive, finishLive, resumeLive };
}

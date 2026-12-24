// Only refresh the capability report. A focus event must never replay a
// proposal, submit a draft, start capture or request a permission.
export function bindAccessChecks({ state, $, invoke, resize, hasVoice }) {
  let ticket = 0;
  const ready = () =>
    !state.hiddenComposer && !document.hidden && !state.smokeMode && !state.session.private &&
    !state.planning && !state.issuing && !state.assisting && !state.busy &&
    !hasVoice() && state.livePhase === "idle";

  function render() {
    const c = state.session.capabilities;
    $("caps").replaceChildren();
    for (const [label, ok, perm] of [
      ["Controls", c.accessibility, "accessibility"],
      ["Capture", c.screen_capture, "screen"],
      ["Global stop", c.global_stop, "input"],
    ]) {
      const span = document.createElement("span");
      span.className = "cap " + (ok ? "ok" : "off");
      span.textContent = label + (ok ? " · on" : " · off");
      span.title = ok
        ? label + " available"
        : label + " unavailable — click to open System Settings → Privacy & Security";
      if (!ok && c.platform === "macos") {
        span.style.cursor = "pointer";
        span.onclick = () => {
          if (!ready() || !state.subscribed || state.proposalId != null) return;
          void invoke("request_assist_permission", { permission: perm }).catch(() => {});
        };
      }
      $("caps").append(span);
    }
    $("caps").hidden = c.platform !== "macos" || state.session.private;
    $("mac-access").hidden = c.platform !== "macos" || state.session.private;
    const permission = !c.accessibility ? "Accessibility" : !c.global_stop ? "Input Monitoring" : null;
    const button = $("access-request");
    button.hidden = !permission;
    button.textContent = permission ? "Review " + permission : "";
    $("access-info").textContent = !c.accessibility
      ? "Allow Accessibility for this copy first. Then recheck. This can also enable Global stop."
      : !c.global_stop
        ? "Controls are available. If Global stop stays off after reopening, review Input Monitoring."
        : "Controls and interruption checks are available. Screen capture is separate.";
    button.onclick = async () => {
      if (!permission || !ready() || state.session.capabilities !== c ||
          c.platform !== "macos" || !state.subscribed || state.proposalId != null) return;
      const turn = state.session.turn_id;
      button.disabled = true;
      try {
        await invoke("request_assist_permission", { permission: c.accessibility ? "input" : "accessibility" });
      } catch {
        if (turn === state.session.turn_id)
          $("access-info").textContent = "Check " + permission + " in System Settings → Privacy & Security.";
      } finally {
        button.disabled = false;
        resize();
      }
    };
  }

  async function refresh() {
    if (!invoke || !ready() || !state.subscribed || state.session.capabilities.platform !== "macos") return;
    const request = ++ticket;
    const session = state.session;
    const next = await invoke("session_status").catch(() => null);
    if (request !== ticket || !ready() || session !== state.session) return;
    if (!next || next.turn_id !== session.turn_id || next.capabilities?.platform !== "macos" ||
        next.private || next.listening || next.assisting) {
      $("access-info").textContent = "Couldn’t refresh access. Reopen the request field and try again.";
      return;
    }
    session.capabilities = next.capabilities;
    render();
    resize();
  }

  $("access-refresh").onclick = refresh;
  window.addEventListener("focus", refresh);
  return render;
}

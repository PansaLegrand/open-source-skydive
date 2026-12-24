export function bindSettingsPanel(
  { state, $, invoke, status, renderStatus, controls, resize, hasVoice, stopAll },
  { idleMessage, changeScope },
) {
  function toggleSettings(show) {
    if (state.issuing) return;
    if (show) {
      stopAll("");
      status("Connect for this session or test and save an API profile in Keychain.");
    }
    $("credentials").reset();
    $("protocol").value = state.session.protocol || "chat";
    if ($("background-mode")) $("background-mode").checked = !!state.session.background_mode;
    $("config").hidden = !show;
    renderStatus();
    controls();
    resize();
    if (show) $("base").focus();
    else $("request").focus();
  }

  $("settings").onclick = () => toggleSettings($("config").hidden);
  $("close").onclick = () => toggleSettings(false);
  if ($("background-mode")) {
    $("background-mode").onchange = async () => {
      const enable = $("background-mode").checked;
      try {
        await invoke("shell_action", {
          action: enable ? "background_on" : "background_off",
          expectedTurn: state.session.turn_id,
        });
        state.session.background_mode = enable;
      } catch (err) {
        $("background-mode").checked = !enable;
        status(err, true);
      }
    };
  }
  if ($("quick-connect")) $("quick-connect").onclick = () => toggleSettings(true);
  if ($("provider-preset")) {
    const presets = {
      openai: { protocol: "responses", base: "https://api.openai.com/v1", model: "gpt-5" },
      openrouter: {
        protocol: "chat",
        base: "https://openrouter.ai/api/v1",
        model: "anthropic/claude-sonnet-4.5",
      },
      gemini: {
        protocol: "chat",
        base: "https://generativelanguage.googleapis.com/v1beta/openai",
        model: "gemini-2.5-flash",
      },
      deepseek: { protocol: "chat", base: "https://api.deepseek.com/v1", model: "deepseek-chat" },
      kie: { protocol: "responses", base: "https://api.kie.ai/v1", model: "gpt-6-sol" },
      local: { protocol: "chat", base: "http://127.0.0.1:11434/v1", model: "qwen2.5-vl" },
    };
    $("provider-preset").onchange = () => {
      const p = presets[$("provider-preset").value];
      if (!p) return;
      $("protocol").value = p.protocol;
      $("base").value = p.base;
      $("model").value = p.model;
      $("key").focus();
    };
  }

  async function connect(disconnect) {
    if (state.busy || state.issuing) return;
    const config = {
      protocol: $("protocol").value,
      base: disconnect ? "" : $("base").value.trim(),
      model: disconnect ? "" : $("model").value.trim(),
      key: disconnect ? "" : $("key").value.trim(),
      clear_key: !disconnect && $("clear-key").checked,
      disconnect,
    };
    $("credentials").reset();
    if (state.session.selected_window && !(await changeScope(null))) return;
    state.busy = true;
    controls();
    try {
      state.session = await invoke("configure", { config });
    } catch (e) {
      status(e, true);
      return;
    } finally {
      state.busy = false;
      controls();
    }
    // Re-enable the draft before closing the form attempts to focus it.
    toggleSettings(false);
    idleMessage();
  }

  async function setup(action) {
    if (state.busy || state.planning || state.issuing || hasVoice() || state.smokeMode) return;
    const choice =
      action === "test_save"
        ? {
            action,
            settings: {
              protocol: $("protocol").value,
              base: $("base").value.trim(),
              model: $("model").value.trim(),
              key: $("key").value.trim(),
            },
          }
        : { action };
    $("credentials").reset();
    if (state.session.selected_window && !(await changeScope(null))) return;
    const generation = ++state.epoch;
    state.busy = true;
    controls();
    status(
      action === "voice" ? "Checking and installing the local voice model…" : "Checking your profile…",
    );
    try {
      const expected = state.session.turn_id;
      const next = await (action === "voice"
        ? invoke("install_voice", { expected })
        : invoke("planner_profile", { expected, choice }));
      if (state.epoch !== generation) return;
      state.session = next;
      status(
        {
          offline: "Local planner ready.",
          voice: "Verified local speech model.",
          test_save: "Connection tested and saved.",
          restore: "Saved profile connected.",
          forget: "Saved profile removed. Disconnected.",
        }[action],
      );
    } catch (error) {
      const next = await invoke("session_status").catch(() => state.session);
      if (generation === state.epoch) {
        state.session = next;
        status(typeof error === "string" ? error : "Setup failed.", true);
      }
    } finally {
      state.busy = false;
      renderStatus();
      controls();
      resize();
    }
  }
  $("pages-access").onclick = async () => {
    if (
      state.busy ||
      state.planning ||
      state.issuing ||
      hasVoice() ||
      state.session.private ||
      state.smokeMode
    )
      return;
    try {
      await invoke("request_assist_permission", { permission: "pages" });
      status("Pages Automation access is available.");
    } catch (error) {
      status(error, true);
    }
  };
  $("start-local").onclick = () => setup("offline");
  $("install-voice").onclick = () => setup("voice");
  $("save-profile").onclick = () => setup("test_save");
  $("restore-profile").onclick = () => setup("restore");
  $("forget-profile").onclick = () => setup("forget");
  $("credentials").onsubmit = (e) => {
    e.preventDefault();
    connect(false);
  };
  $("disconnect").onclick = () => connect(true);

  return { toggleSettings };
}

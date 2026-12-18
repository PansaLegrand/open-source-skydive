export function bindSettingsPanel(
  { state, $, invoke, status, renderStatus, controls, resize, hasVoice, stopAll },
  { idleMessage, menu, changeScope },
) {
  function toggleSettings(show) {
    if (state.issuing) return;
    if (show) {
      stopAll("");
      status("Connect for this session or test and save a Kie.ai profile.");
    }
    $("credentials").reset();
    $("protocol").value = state.session.protocol || "chat";
    $("config").hidden = !show;
    renderStatus();
    controls();
    resize();
    if (show) $("base").focus();
    else $("request").focus();
  }

  $("settings").onclick = () => toggleSettings($("config").hidden);
  $("close").onclick = () => toggleSettings(false);
  if ($("quick-connect")) $("quick-connect").onclick = () => toggleSettings(true);
  if ($("sharing")) {
    $("sharing").title = "Click to expand or collapse details";
    $("sharing").onclick = () => {
      $("sharing").dataset.open = $("sharing").dataset.open === "true" ? "false" : "true";
      resize();
    };
  }
  if ($("provider-preset")) {
    const presets = {
      kie: { protocol: "responses", base: "https://api.kie.ai/v1", model: "gpt-6-sol" },
      openai: { protocol: "responses", base: "https://api.openai.com/v1", model: "gpt-5" },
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

  const skillsKey = "skydive.reviewed-skills.v1";
  function loadSkills() {
    try {
      const list = JSON.parse(localStorage.getItem(skillsKey) ?? "[]");
      return Array.isArray(list)
        ? list.filter((v) => typeof v === "string" && v.trim() && v.length <= 900).slice(0, 24)
        : [];
    } catch {
      return [];
    }
  }
  function presentSkills(list) {
    $("skill-list").replaceChildren(...list.map((s, i) => new Option(s.slice(0, 60), String(i))));
    $("skill-use").disabled = $("skill-remove").disabled = !list.length;
  }
  function saveSkills(list) {
    try {
      localStorage.setItem(skillsKey, JSON.stringify(list));
      presentSkills(list);
    } catch {
      status("Local storage unavailable.", true);
    }
  }
  $("skill-save").onclick = () => {
    const value = $("request").value.trim();
    if (
      !value ||
      value.length > 900 ||
      state.voiceDraft ||
      state.session.private ||
      hasVoice() ||
      state.busy ||
      state.planning ||
      state.issuing
    )
      return status("Type a short reusable request first.");
    const list = loadSkills();
    if (list.length >= 24) return status("Remove a saved request first.");
    saveSkills([value, ...list.filter((v) => v !== value)]);
  };
  $("skill-remove").onclick = () =>
    saveSkills(loadSkills().filter((_, i) => i !== $("skill-list").selectedIndex));
  $("skill-use").onclick = async () => {
    const value = loadSkills()[$("skill-list").selectedIndex];
    if (!value || state.session.private || state.busy || state.planning || state.issuing || hasVoice())
      return;
    if ($("request").value.trim()) return status("Clear your draft before loading a Skill.");
    if (!(await stopAll(""))) return;
    if (state.session.selected_window && !(await changeScope(null))) return;
    $("request").value = value;
    state.typedDraft = true;
    menu(false);
    $("request").focus();
    status("Review this request and choose the window before submitting.");
  };
  presentSkills(loadSkills());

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

  document.querySelectorAll(".swatch").forEach((btn) => {
    btn.style.background = btn.dataset.color;
    btn.onclick = async () => {
      document.querySelectorAll(".swatch").forEach((b) => {
        b.classList.toggle("active", b === btn);
        b.setAttribute("aria-pressed", String(b === btn));
      });
      if (invoke) {
        await invoke("set_ink_color", { color: btn.dataset.color }).catch(() => {});
      }
    };
  });

  return { toggleSettings };
}

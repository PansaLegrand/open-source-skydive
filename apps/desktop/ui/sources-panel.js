export function windowTitle(win) {
  return win.title && win.title !== win.app_name ? win.app_name + " — " + win.title : win.app_name;
}

export function bindSourcesPanel(
  { state, $, invoke, status, renderStatus, controls, resize, hasVoice, stopAll },
  { menu, idleMessage, openSettings, review, requestPlan, muteForSelect },
) {
  const { cleanReview, choice } = review;
  let windowsList = [];
  let windowExpiry;
  function renderPrevious() {
    clearTimeout(windowExpiry);
    const hint = state.session.previous_window;
    const button = $("previous-window");
    button.hidden = true;
    button.onclick = null;
    if (!hint || !hint.remaining_ms || state.session.selected_window) return;
    const turn = state.session.turn_id;
    button.textContent = (hint.created ? "Continue editing in " : "Use labels from ") + windowTitle(hint);
    button.title = "Select this window locally. Labels are shared only when you submit a task.";
    windowExpiry = setTimeout(() => {
      if (state.session.previous_window?.token === hint.token) {
        state.session.previous_window = null;
        button.hidden = true;
        if (state.speechReview?.target?.token === hint.token) {
          state.speechReview.planButton.disabled = true;
          status("The window suggestion expired. You can still edit your request.");
        }
        resize();
      }
    }, hint.remaining_ms);
    button.onclick = async () => {
      if (
        button.hidden ||
        state.session.turn_id !== turn ||
        state.session.previous_window?.token !== hint.token ||
        state.planning ||
        state.issuing ||
        state.assisting ||
        state.busy ||
        (hasVoice() && !hint.created) ||
        state.image
      )
        return;
      if (hasVoice() && !(await muteForSelect?.(turn))) return;
      const generation = ++state.epoch;
      state.busy = true;
      controls();
      status("Checking the original window locally…");
      try {
        const next = await invoke("select_window", { previousToken: hint.token, expectedTurn: turn });
        if (generation !== state.epoch) return;
        state.session = next;
        status(
          hint.created
            ? "Draft verified. Ask for an edit, then review the text."
            : "Window selected. Submit to share its labels.",
        );
      } catch (error) {
        if (generation !== state.epoch) return;
        state.session.previous_window = null;
        status(
          typeof error === "string" ? error : "Window changed. Choose the original window again.",
          true,
        );
      } finally {
        state.busy = false;
        renderStatus();
        controls();
        resize();
        if (generation === state.epoch && !state.hiddenComposer) $("request").focus();
      }
    };
  }
  $("detach-window").onclick = async () => {
    if (await changeScope(null)) $("request").focus();
  };
  if ($("refresh-windows")) $("refresh-windows").onclick = () => refreshWindows();

  function clearImage() {
    state.pixels = null;
    state.image = null;
    $("photo").removeAttribute("src");
    $("picture").hidden = true;
    $("file").value = "";
    renderStatus();
    controls();
  }

  async function refreshWindows() {
    if (!invoke || state.issuing) return;
    try {
      windowsList = await invoke("list_desktop_windows");
      if (state.busy || state.issuing) return;
      const select = $("window-select");
      const currentId = state.session.selected_window?.id ? String(state.session.selected_window.id) : "";
      if (
        currentId &&
        !windowsList.some((w) => String(w.id) === currentId && w.pid === state.session.selected_window.pid)
      ) {
        await changeScope(null);
        return;
      }
      if (!select) return;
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
        !windowsList.some((w) => String(w.id) === currentId && w.pid === state.session.selected_window.pid)
      ) {
        await changeScope(null);
        return;
      }
      select.value = currentId;
    } catch (e) {
      status(e, true);
    }
  }

  async function changeScope(windowId) {
    if (!invoke || state.issuing || state.busy || state.livePhase !== "idle") return false;
    state.busy = true;
    const id = ++state.epoch;
    state.planning = false;
    cleanReview();
    clearImage();
    status(windowId == null ? "Clearing window scope…" : "Inspecting the selected window locally…");
    try {
      // Retire the old selection before inspecting a replacement. Never silently
      // fall back to sending the previous window's metadata after lookup failure.
      state.session = await invoke("select_window", {
        windowId: null,
        windowPid: null,
      });
      if (id !== state.epoch) return false;
      if (windowId != null) {
        const match = windowsList.find((w) => w.id === windowId);
        if (!match || !Number.isSafeInteger(match.pid) || match.pid <= 0) {
          throw "Window no longer available. Refresh the window list.";
        }
        state.session = await invoke("select_window", {
          windowId,
          windowPid: match.pid,
        });
        if (id !== state.epoch) {
          state.session = await invoke("select_window", {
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
      state.busy = false;
      renderStatus();
      controls();
      resize();
    }
  }
  if ($("window-select")) {
    $("window-select").onchange = () => {
      const val = $("window-select").value;
      changeScope(val ? Number(val) : null);
    };
  }

  let pairing = null;
  if ($("preview-text")) $("preview-text").onclick = () => previewSource(null);
  if ($("tab-preview")) $("tab-preview").onclick = () => previewSource({ source: "tab" });
  if ($("mcp-preview"))
    $("mcp-preview").onclick = () =>
      previewSource({ source: "mcp", port: Number($("mcp-port").value), uri: $("mcp-uri").value.trim() });
  async function previewSource(request) {
    if (
      state.busy ||
      state.issuing ||
      state.planning ||
      !invoke ||
      hasVoice() ||
      state.session.private ||
      !state.session.planner_connected ||
      state.image
    )
      return;
    if (request ? !!state.session.selected_window : $("preview-text").disabled)
      return status("Check the selected window first.", true);
    const task = $("request").value.trim();
    if (!task) return status("Type your question or summary request first.");
    const generation = ++state.epoch;
    state.busy = true;
    menu(false);
    cleanReview();
    controls();
    try {
      if (request?.source === "tab") {
        pairing = generation;
        status("Preparing one-time pairing…");
      }
      const preview = await (request
        ? invoke("preview_source", { expected: state.session.turn_id, task, request })
        : invoke("preview_text", { expectedTurn: state.session.turn_id, task }));
      if (generation !== state.epoch) return;
      const next = await invoke("session_status");
      if (generation !== state.epoch || preview.id !== next.turn_id) return;
      state.session = next;
      pairing = null;
      cleanReview();
      state.proposalId = preview.id;
      state.scopeReview = "excerpt";
      $("review").hidden = false;
      $("heading").textContent = "Excerpt · local preview";
      $("body").textContent = preview.text;
      $("details").textContent =
        "This excerpt may be incomplete. Share only the excerpt, your request and the local task date with " +
        state.session.model +
        " for a read-only answer? The date gives context to words like “tomorrow”.";
      choice(
        "Share excerpt once",
        () => {
          if (
            state.planning ||
            state.issuing ||
            state.busy ||
            state.epoch !== generation ||
            state.image ||
            task !== $("request").value.trim()
          )
            return;
          cleanReview();
          return requestPlan(task, ++state.epoch, null, null, preview.id);
        },
        true,
      );
      choice("Cancel", () => stopAll("Text cleared."));
      status("Nothing shared yet.");
    } catch (e) {
      const next = await invoke("session_status").catch(() => state.session);
      if (generation === state.epoch) {
        pairing = null;
        cleanReview();
        state.session = next;
        status(typeof e === "string" ? e : "Preview unavailable.", true);
      }
    } finally {
      if (generation === state.epoch) {
        state.busy = false;
        renderStatus();
        controls();
        resize();
      } else {
        state.busy = false;
        controls();
      }
    }
  }

  function showPairing({ payload }) {
    if (!state.busy || pairing !== state.epoch || !payload?.code) return;
    $("review").hidden = false;
    $("heading").textContent = "One-time browser code";
    $("body").textContent = payload.code;
    $("details").textContent =
      "Copy this code into the Skydive extension on your intended tab. It expires in 90 seconds.";
    status("Waiting for one local excerpt. Stop cancels pairing.");
    resize();
  }

  $("remove").onclick = () => stopAll("Image removed. Previous proposal cleared.");

  function loadDataUrlFrame(dataUrl, id, native = false) {
    return new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => {
        if (id !== state.epoch) return resolve();
        try {
          const scale = Math.min(1, 1280 / Math.max(img.width, img.height));
          const canvas = document.createElement("canvas");
          canvas.width = Math.round(img.width * scale);
          canvas.height = Math.round(img.height * scale);
          const ctx = canvas.getContext("2d");
          ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
          state.pixels = ctx.getImageData(0, 0, canvas.width, canvas.height);
          // Preserve native capture bytes exactly for the host's scope check.
          state.image = native ? dataUrl : canvas.toDataURL("image/jpeg", 0.87);
          $("picture").hidden = false;
          $("photo").src = state.image;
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
    if (!file || state.issuing || state.busy) return;
    if (!state.session.planner_connected) {
      return status("Connect a planner before attaching an image.", true);
    }
    if (!["image/jpeg", "image/png", "image/webp"].includes(file.type) || file.size > 16000000) {
      return status("Select a PNG, JPEG or WebP under 16 MB.", true);
    }
    if (!(await changeScope(null))) return;
    const id = ++state.epoch;
    const url = URL.createObjectURL(file);
    state.busy = true;
    controls();
    try {
      await loadDataUrlFrame(url, id);
    } catch {
      if (id === state.epoch) status("Could not load this image.", true);
    } finally {
      state.busy = false;
      controls();
      URL.revokeObjectURL(url);
    }
  }

  if ($("capture-window"))
    $("capture-window").onclick = async () => {
    if (
      !invoke ||
      state.issuing ||
      state.busy ||
      !state.session.selected_window ||
      !state.session.capabilities.screen_capture
    )
      return;
    if (!state.session.planner_connected) return openSettings();
    state.busy = true;
    const id = ++state.epoch;
    state.planning = false;
    cleanReview();
    clearImage();
    status("Capturing the selected window locally…");
    try {
      state.session = await invoke("emergency_stop");
      if (id !== state.epoch) return;
      const jpeg = await invoke("capture_selected_window");
      if (id !== state.epoch) return;
      const fresh = await invoke("session_status");
      if (id !== state.epoch) return;
      state.session = fresh;
      await loadDataUrlFrame(jpeg, id, true);
    } catch (e) {
      if (id === state.epoch) status(e, true);
    } finally {
      state.busy = false;
      renderStatus();
      controls();
      resize();
    }
  };

  $("attach").onclick = () => {
    if (!state.session.planner_connected) return openSettings();
    if (state.planning || state.proposalId) stopAll("");
    $("file").click();
  };
  $("file").onchange = () => loadImageFile($("file").files[0]);

  document.addEventListener("paste", (e) => {
    if (e.target === $("message-draft")) return;
    if (
      state.documentReview ||
      state.livePhase !== "idle" ||
      !$("config").hidden ||
      !$("assist-panel").hidden ||
      !e.clipboardData?.files.length
    )
      return;
    e.preventDefault();
    loadImageFile(e.clipboardData.files[0]);
  });

  return { changeScope, clearImage, refreshWindows, renderPrevious, showPairing };
}

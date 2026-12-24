import { runSiteSearch } from "./search-review.js";
import { showEditorRecovery } from "./editor-recovery.js";
import { alignHint } from "./align.js";
import { clearSourceEvidence, showAnswer } from "./answer-review.js";
import { windowTitle } from "./sources-panel.js";

// All disclosure surfaces retire the same proposal and button set.
export function createReview({ state, $ }, clearPreview) {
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
    clearSourceEvidence($);
    showChecks();
    $("draft-title-row").hidden = true;
    $("draft-title").value = "";
    state.documentReview = null;
    state.speechReview = null;
    state.scopeReview = null;
    clearPreview();
    $("review").hidden = true;
    $("ring").hidden = true;
    $("actions").replaceChildren();
    $("details").textContent = "";
    $("heading").textContent = "";
    $("body").textContent = "";
    state.proposalId = null;
  }

  function choice(title, handler, primary = false) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = title;
    b.setAttribute("aria-describedby", "heading details");
    if (primary) b.className = "primary";
    b.onclick = handler;
    $("actions").append(b);
    return b;
  }

  return { cleanReview, choice, showChecks };
}

export function bindConsentCards(
  { state, $, invoke, status, renderStatus, controls, resize, hasVoice, stopAll },
  { speaker, assist, review, requestPlan, clearImage, onTurnSettled, revealDecision },
) {
  const { enterAssist, beginAssist } = assist;
  const { cleanReview, choice, showChecks } = review;

  // A verified launch grants no disclosure. A separate turn-bound choice
  // shares only this request and the exact window named by the native host.
  function showContinuation(id, draft, task = state.voiceDraft || draft.trim()) {
    const win = state.session.continuation_window;
    if (!win || state.session.turn_id !== id || draft !== $("request").value) return false;
    cleanReview();
    state.scopeReview = "continuation";
    state.proposalId = id;
    $("sharing").hidden = true;
    $("review").hidden = false;
    $("heading").textContent = "Continue in " + windowTitle(win) + "?";
    $("body").textContent = draft;
    const caps = state.session.capabilities;
    const canAct = caps.global_stop && caps.accessibility && caps.overlay && caps.window_listing;
    $("details").textContent =
      "Share the request, date, app, title, layout, cursor and control labels and states with " +
      state.session.model + ". Continue with labels gives guidance only, with one refresh if needed. " +
      (canAct ? "Run window steps can focus this window and share updated controls and results for up to ten actions. Text edits need review. " : "") +
      "No screenshot or prior messages. Expires in 60 seconds.";
    const resume = (act) => {
      if (
        state.scopeReview !== "continuation" ||
        state.hiddenComposer ||
        state.session.private ||
        id !== state.proposalId ||
        state.session.turn_id !== id ||
        draft !== $("request").value ||
        hasVoice() ||
        state.image ||
        state.planning ||
        state.issuing ||
        state.busy
      )
        return;
      cleanReview();
      return requestPlan(task, ++state.epoch, id, null, null, null, act);
    };
    choice("Continue with labels", () => resume(false), true);
    if (canAct)
      choice("Run window steps", () => resume(true));
    choice("Stop here", () => {
      if (state.scopeReview === "continuation" && id === state.proposalId)
        return stopAll("App opened. Nothing else shared.");
    });
    status("App opened. The rest of your request is pending.");
    return true;
  }

  async function applyLaunch(id, { appName = "", blank = false, reviewedTask = null, search = null, launchOnly = false, workspaceLabel = "" } = {}) {
    if (state.issuing || state.busy || id !== state.proposalId) return;
    const draft = $("request").value;
    const spoken = !!state.voiceDraft;
    const generation = state.epoch;
    state.proposalId = null;
    state.issuing = true;
    controls();
    cleanReview();
    status(
      workspaceLabel
        ? workspaceLabel
        : search
          ? "Searching " + search.host + " for “" + search.query + "” in Chrome… Move the pointer or press Stop to interrupt."
          : blank
            ? "Creating and checking the new document…"
            : appName
              ? "Opening " + appName + "…"
              : "Requesting the app launch…",
    );
    let shouldSettle = false;
    try {
      const result = await invoke("apply_proposal", reviewedTask === null ? { id } : { id, reviewedTask });
      const next = await invoke("session_status");
      if (generation !== state.epoch || next.turn_id !== id) return;
      state.session = next;
      if (blank && result?.review?.blocker?.kind === "pages_automation" &&
          result.id === id && result.plan?.app === appName && $("request").value === draft) {
        renderStatus();
        return showProposal(result, state.voiceDraft || draft.trim());
      }
      if (result?.more === true && result.verified === true && draft === $("request").value &&
          !state.image && !hasVoice() && !state.session.private && next.pending_reconciliation_id == null) {
        state.issuing = false;
        renderStatus();
        return requestPlan(state.voiceDraft || draft.trim(), ++state.epoch, null, null, null, null, false, id);
      }
      if (blank && next.previous_window?.created && $("request").value === draft) {
        $("request").value = "";
        state.voiceDraft = "";
        state.typedDraft = false;
      }
      renderStatus();
      if (typeof result?.verified === "boolean" && typeof result.text === "string") {
        $("review").hidden = false;
        $("heading").textContent = result.verified ? "Action verified" : "Task paused";
        $("body").textContent = result.text;
        if (!result.text) $("details").textContent = "Native result verified. Model reply unavailable.";
        if (result.verified && result.text && $("spoken-reply").checked && !state.smokeMode) {
          void speaker.speak(id, result.text, false, navigator.language);
        }
        status("");
        if (spoken && (appName || search || blank)) state.yieldedByAssist = true;
        shouldSettle = true;
        return;
      }
      const settleLaunch = () => {
        if (spoken && (appName || search || blank)) state.yieldedByAssist = true;
        shouldSettle = true;
      };
      if (launchOnly) {
        status(result);
        settleLaunch();
      } else if (search || reviewedTask === null) {
        status(result);
        settleLaunch();
      } else if (!showContinuation(id, draft, reviewedTask)) {
        status(result + " · No unique follow-up window. Choose one in More.");
        if (spoken) shouldSettle = true;
      }
    } catch (e) {
      const next = await invoke("session_status").catch(() => null);
      if (generation !== state.epoch) return;
      if (next) state.session = next;
      renderStatus();
      status(e, true);
      if (!spoken && state.hiddenComposer && state.yieldedByAssist) revealDecision?.();
      if (spoken) shouldSettle = true;
    } finally {
      state.issuing = false;
      controls();
      resize();
      if (shouldSettle && generation === state.epoch) void onTurnSettled?.(state.session.turn_id);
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
    choice(
      "Review " + name,
      async () => {
        await stopAll("");
        try {
          await invoke("request_assist_permission", { permission });
          status("After reviewing access, focus the app, click the symbol and retry your request.");
        } catch (err) {
          status(err, true);
        }
      },
      true,
    );
    choice("Cancel", () => stopAll("Access unchanged. Your request is still here."));
    status("No window action will run while you review access.");
    controls();
    resize();
  }

  // Only a native route can present file operations. Both pickers receive a
  // turn ID. Paths and file contents never pass through this WebView.
  function showDocumentReview(route, source = null) {
    const { id, from, to, title } = route;
    if (
      hasVoice() || !Number.isSafeInteger(id) ||
      id !== state.session.turn_id ||
      typeof from !== "string" ||
      typeof to !== "string"
    )
      return;
    const authored = title != null;
    if (authored && (typeof title !== "string" || !title.trim() || from || !to.trim())) return;
    if (!authored && !from && to) return;
    const blank = !authored && !from;
    const chooseSource = !!from && !source;
    cleanReview();
    state.proposalId = id;
    const review = {
      request: $("request").value,
    };
    state.documentReview = review;
    $("context").hidden = true;
    $("review").hidden = false;
    const change = "Replace “" + from + "” with “" + to + "”";
    let action;
    if (authored) {
      $("heading").textContent = "Choose a folder for your Word document";
      $("body").textContent = title + "\n" + to;
      $("details").textContent =
        "Choose a folder for “" + title + ".docx”. Existing files won’t be replaced.";
      action = "Save document…";
    } else if (blank) {
      $("heading").textContent = "Choose a folder for your blank document";
      $("body").textContent = "Choose a folder for a new file named Untitled.docx.";
      $("details").textContent = "If that name is already in use, the existing file will stay unchanged.";
      action = "Save blank .docx…";
    } else if (chooseSource) {
      $("heading").textContent = "Choose the saved file to edit";
      $("body").textContent = change + " in a new Word (.docx) or PowerPoint (.pptx) copy.";
      $("details").textContent =
        "Skydive reads the last saved version. Unsaved edits won’t be included. The open document and original file stay unchanged.";
      action = "Choose file…";
    } else {
      const { name, count, affected, kind } = source;
      const scope =
        kind === "pptx"
          ? " on " + affected + (affected === 1 ? " slide" : " slides")
          : " in the document body";
      $("heading").textContent = "Choose a folder for the edited copy";
      $("body").textContent =
        name + "\n" + change + "\n" + count + (count === 1 ? " match" : " matches") + scope + ".";
      $("details").textContent =
        "Choose a folder for the new copy. Skydive adds “-edited” to the name and never replaces an existing file.";
      action = "Save a copy…";
    }
    status(
      (chooseSource
          ? "Review the matches before saving a copy."
          : source
            ? "The original will stay unchanged."
            : "Skydive creates the file on this device."),
    );
    const current = () =>
      state.documentReview === review &&
      state.proposalId === id &&
      state.session.turn_id === id &&
      $("request").value === review.request &&
      !state.hiddenComposer &&
      !state.issuing &&
      !state.busy &&
      !state.planning &&
      !state.image &&
      !state.assisting &&
      state.livePhase === "idle";
    choice(action, () => current() && pickDocument(route, review, chooseSource), true);
    choice("Cancel", () => current() && stopAll("Cancelled. No file was written."));
    controls();
    resize();
  }

  async function pickDocument(route, review, chooseSource) {
    const { id } = route;
    const { request } = review;
    // Consume this exact button before awaiting IPC. Even if the preparation
    // keeps the same turn, the subsequent Save requires a fresh review click.
    const generation = ++state.epoch;
    ++state.speechRevision;
    state.issuing = true;
    cleanReview();
    controls();
    status(chooseSource ? "Choose a .docx or .pptx file." : "Choose a folder for the new file.");
    resize();
    const current = () =>
      generation === state.epoch &&
      state.session.turn_id === id &&
      $("request").value === request &&
      !state.image;
    try {
      const before = await invoke("session_status");
      if (!current() || state.hiddenComposer) return;
      // Only the native proposal can bind a file operation. A live
      // transcript, even one with the same words, is never authority.
      if (before.turn_id !== id || before.listening || before.starting_voice || before.stopping_voice) {
        if (before.turn_id >= id) state.session = before;
        return status("This file request changed. No picker was opened.", true);
      }
      const command = chooseSource ? "prepare_document_copy" : "save_document_copy";
      const result = await invoke(command, { id }).then(
        (value) => ({ value }),
        (error) => ({ error }),
      );
      // Native pickers can stop the mic and can outlive Stop or a correction.
      // Refresh ownership on cancellation and errors as well as success.
      const next = await invoke("session_status");
      if (!current() || next.turn_id < id) return;
      state.session = next;
      if (next.turn_id !== id)
        return status("This request changed. Check the selected location before retrying.");
      if ("error" in result) return status(result.error, true);
      if (!chooseSource) return status("Saved “" + result.value + "”.");
      const info = result.value;
      if (
        !info ||
        typeof info.name !== "string" ||
        !info.name ||
        !["pptx", "docx"].includes(info.kind) ||
        !Number.isSafeInteger(info.count) ||
        info.count < 1 ||
        (info.kind === "pptx" &&
          (!Number.isSafeInteger(info.affected) || info.affected < 1 || info.affected > info.count))
      )
        return status("Matches unverified. No copy saved.", true);
      showDocumentReview(route, info);
    } catch {
      if (current())
        status("Result unverified. Check the selected location before retrying.", true);
    } finally {
      state.issuing = false;
      renderStatus();
      controls();
      resize();
    }
  }

  function showOpenOnly(id, app, draft, reviewedTask = null) {
    cleanReview();
    const generation = state.epoch;
    const original = $("request").value;
    const compound = reviewedTask !== null;
    state.scopeReview = "launch";
    state.proposalId = id;
    $("sharing").hidden = true;
    $("review").hidden = false;
    $("heading").textContent = compound ? "Open " + app + " to continue?" : "Open " + app + " only?";
    if (compound) {
      $("body").textContent = reviewedTask;
      $("details").textContent =
        "This step only opens " + app + ". Sharing the next window is a separate choice.";
    } else {
      $("body").textContent = "Document creation unavailable · " + app;
      $("details").textContent = "Opening the app alone leaves the document request unfinished.";
      if (draft) $("body").textContent += "\n\nDraft for manual use\n" + draft;
    }
    // The subsequent disclosure can reuse the launch turn. Its buttons
    // must never revive the launch choice that was already consumed.
    const current = (button) =>
      button.parentElement === $("actions") &&
      state.scopeReview === "launch" &&
      state.epoch === generation &&
      state.proposalId === id &&
      state.session.turn_id === id &&
      $("request").value === original;
    const open = choice(
      "Open " + app + (compound ? "" : " only"),
      () => {
        if (
          !current(open) ||
          state.hiddenComposer ||
          state.planning ||
          state.assisting ||
          state.image ||
          state.session.private ||
          state.session.pending_reconciliation_id != null ||
          state.livePhase !== "idle" ||
          (compound && hasVoice())
        )
          return;
        return applyLaunch(id, { appName: app, reviewedTask });
      },
      true,
    );
    const cancel = choice("Cancel", () => current(cancel) && stopAll("Cancelled. Nothing was opened."));
    status(
      compound ? "Nothing has been opened. This choice expires in 30 seconds." : "Nothing has been opened.",
    );
    controls();
    resize();
  }

  async function draftFromAnswer(id, original, excerpt = false) {
    if (
      id !== state.proposalId ||
      id !== state.session.turn_id ||
      state.issuing ||
      state.planning ||
      state.busy ||
      (!state.image && !excerpt) ||
      state.hiddenComposer ||
      original !== $("request").value
    )
      return;
    const generation = ++state.epoch;
    state.busy = true;
    controls();
    try {
      const draft = await invoke("review_answer_draft", { id, title: $("draft-title").value });
      if (generation !== state.epoch) return;
      const fresh = await invoke("session_status");
      if (generation !== state.epoch || fresh.turn_id !== draft.id || original !== $("request").value)
        return;
      state.session = fresh;
      clearImage();
      showDocumentReview({ id: draft.id, title: draft.title, from: "", to: draft.body });
    } catch (error) {
      if (generation === state.epoch) status(error, true);
    } finally {
      state.busy = false;
      controls();
      resize();
    }
  }

  async function reviewDestination(id, destination) {
    if (
      state.proposalId !== id ||
      state.session.turn_id !== id ||
      state.busy ||
      state.planning ||
      state.issuing ||
      hasVoice() ||
      state.smokeMode ||
      state.hiddenComposer ||
      state.livePhase !== "idle"
    )
      return;
    const generation = ++state.epoch;
    state.issuing = true;
    controls();
    try {
      const message = await invoke("review_destination", { id, destination });
      if (generation === state.epoch) status(message);
    } catch (error) {
      if (generation === state.epoch)
        status(typeof error === "string" ? error : "Check the destination.", true);
    } finally {
      const next = await invoke("session_status").catch(() => null);
      if (next && next.turn_id >= state.session.turn_id) state.session = next;
      if (generation === state.epoch && state.session.turn_id !== id) {
        if (state.session.previous_window?.created) {
          cleanReview();
          $("request").value = "";
          state.voiceDraft = "";
          state.typedDraft = false;
        } else {
          clearSourceEvidence($);
          for (const button of $("actions").querySelectorAll("button")) button.disabled = true;
          choice("Clear", () => stopAll());
        }
      }
      state.issuing = false;
      renderStatus();
      controls();
      resize();
    }
  }

  function reviewScope(id, card, plan) {
    const readOnly = "Read-only. No clicks, edits or sharing of microphone audio.";
    const labels = {
      create: [
        "Create in " + card.target + "?",
        "Create document",
        "One unsaved document. The model receives your request, editor name and step results. Prior documents stay local. No save or send.",
      ],
      edit: [
        "Edit " + card.target + "?",
        "Apply edit once",
        "Only this reviewed field. Changing focus, text or selection cancels the edit. No Enter key or Send action.",
      ],
      window: [
        "Switch to " + card.target + "?",
        "Use this window",
        "This change runs locally. No image or control labels from this window are sent. Future window requests use this selection and may share its labels with your planner.",
      ],
      frame: ["Use an image of " + card.target + "?", "Share one image", readOnly],
      excerpt: [
        "Read " + card.target + "?",
        "Share page text once",
        "The local task date gives context to words like “tomorrow”. No images or microphone audio are shared.",
      ],
    };
    const labelsForCard = labels[card.kind];
    if (!Array.isArray(labelsForCard) || !card.target || !card.detail) return stopAll("Invalid review.");
    const [title, approve, details] = labelsForCard;
    const draft = $("request").value;
    const task = state.voiceDraft || draft.trim();
    const generation = state.epoch;
    $("review").hidden = false;
    $("heading").textContent = title;
    $("body").textContent =
      card.kind === "frame" && plan.kind === "answer" ? plan.text + "\n\n" + card.detail : card.detail;
    $("details").textContent = details;
    state.scopeReview = card.kind;
    if (card.kind === "window" || card.kind === "excerpt") $("sharing").hidden = true;
    const proceed = (labelsOnly) => {
      if (
        state.planning ||
        state.issuing ||
        state.busy ||
        generation !== state.epoch ||
        state.image ||
        state.hiddenComposer ||
        hasVoice() ||
        id !== state.proposalId ||
        id !== state.session.turn_id ||
        draft !== $("request").value
      )
        return;
      cleanReview();
      return requestPlan(task, ++state.epoch, null, null, null, {
        id,
        kind: card.kind,
        labelsOnly,
        scope: card.local_scope,
      });
    };
    choice(approve, () => proceed(false), true);
    if (card.kind === "frame" && card.local_scope) {
      const guide = card.local_scope === "guide";
      choice(guide ? "Guide with labels only" : "Continue without image", () => proceed(true));
      $("details").textContent = guide
        ? "Both options are read-only."
        : "The image is for read-only guidance. Continue without an image to plan a task with window labels and app names.";
    }
    choice("Cancel", () => stopAll("Cancelled. Your request is still here."));
    status("Review this step. It expires in one minute.");
    controls();
    resize();
  }

  function showProposal(reply, originalTask = null) {
    cleanReview();
    showChecks(reply.checks);
    const { id, plan, marks, overlay_shown, assist_hint } = reply;
    // A named app is only a proposal. The host must bind the reviewed
    // window and return an ordinary scoped tool before the preview.
    if (plan.kind === "window_action" && plan.tool?.app != null && reply.automatic === "window") {
      return stopAll("Unable to verify the window change. Request preserved.");
    }
    if (reply.review?.blocker)
      return showEditorRecovery(reply, originalTask, {
        state, $, invoke, status, controls, resize, hasVoice, stopAll, choice, cleanReview, requestPlan, applyLaunch,
      });
    if (reply.review) {
      if (
        reply.automatic === "consent" &&
        !reply.review.blocker &&
        !state.smokeMode &&
        !state.image &&
        !hasVoice() &&
        !state.issuing &&
        !state.busy &&
        !state.session.private &&
        state.session.turn_id === id &&
        ((!state.hiddenComposer && !document.hidden) || state.yieldedByAssist || !!state.voiceDraft)
      ) {
        const task = originalTask || state.voiceDraft || $("request").value.trim();
        if (task) {
          cleanReview();
          return requestPlan(task, ++state.epoch, null, null, null, {
            id,
            kind: reply.review.kind,
            labelsOnly: false,
            scope: reply.review.local_scope,
          });
        }
      }
      if (!state.voiceDraft && state.hiddenComposer && state.yieldedByAssist) revealDecision?.();
      state.proposalId = id;
      return reviewScope(id, reply.review, plan);
    }
    if (
      $("spoken-reply").checked &&
      !state.smokeMode &&
      state.session.turn_id === id &&
      ["answer", "guide_element", "guide_region", "clarify"].includes(plan.kind)
    ) {
      void speaker.speak(
        id,
        plan.instruction ?? plan.question ?? plan.text,
        $("barge-in").checked,
        navigator.language,
      );
    }
    state.proposalId = id;
    $("review").hidden = false;
    const heading = $("heading");
    const body = $("body");
    const details = $("details");

    if (plan.kind === "guide_element" || (plan.kind === "guide_region" && !state.image && overlay_shown)) {
      heading.textContent = plan.label;
      body.textContent = plan.instruction;
      details.textContent = overlay_shown
        ? plan.kind === "guide_region"
          ? "Live visual estimate. The mark expires if this view changes."
          : "Return to the selected window to see the mark."
        : "Overlay unavailable. Use the instruction above.";
      if (reply.can_follow) {
        details.textContent +=
          " Follow steps shares updated labels, layout, title and cursor with " +
          state.session.model +
          " after pointer or keyboard activation in this window, its menus and sheets, and a newly opened same-app Settings window or dialog (up to four updates, two minutes).";
        choice("Follow steps", async () => {
          if (
            state.proposalId !== id ||
            state.session.turn_id !== id ||
            state.planning ||
            state.issuing ||
            state.image
          )
            return;
          const generation = ++state.epoch;
          state.planning = true;
          $("actions").replaceChildren();
          status("Follow steps is on. Use the mark or keyboard in the selected app. Stop ends sharing.");
          controls();
          try {
            const result = await invoke("follow_guide", { id, track: $("track-guide").checked });
            if (generation === state.epoch) status(result);
          } catch (error) {
            if (generation === state.epoch) status(error, true);
          } finally {
            if (generation === state.epoch) {
              state.planning = false;
              details.textContent = "Follow steps ended. Sharing stopped.";
              controls();
              resize();
            }
          }
        });
      }
      if (assist_hint) {
        choice("Review in Assist", () => enterAssist({ turn: id, effect: assist_hint.effect }));
      }
      status("Guide only. You control the mouse and keyboard.");
      if (state.voiceDraft && !$("review-speech").checked && !reply.can_follow && !assist_hint && !state.image) {
        state.proposalId = null;
        controls();
        resize();
        void onTurnSettled?.(id);
        return;
      }
    } else if (plan.kind === "guide_region") {
      heading.textContent = plan.label;
      body.textContent = plan.instruction;
      if (state.image) {
        const [l, t, r, b] = state.pixels ? alignHint(state.pixels, plan.rect) : plan.rect;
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
      if (!state.voiceDraft && state.hiddenComposer && state.yieldedByAssist) revealDecision?.();
      heading.textContent = "Which control did you mean?";
      body.textContent = plan.question;
      if (reply.local_choices && !state.image) {
        const original = $("request").value;
        const issued = state.epoch;
        marks.forEach((m, idx) => {
          const number = idx + 1;
          choice(number + ". " + m.label, async () => {
            if (
              state.proposalId !== id ||
              state.session.turn_id !== id ||
              state.epoch !== issued ||
              original !== $("request").value ||
              state.planning ||
              state.issuing ||
              state.busy ||
              state.image ||
              hasVoice()
            )
              return;
            const generation = ++state.epoch;
            speaker.cancel();
            cleanReview();
            state.planning = true;
            controls();
            status("Checking the chosen target locally…");
            try {
              const next = await invoke("resolve_choice", { turn: id, number });
              const fresh = await invoke("session_status");
              if (
                generation !== state.epoch ||
                fresh.turn_id !== next.id ||
                original !== $("request").value
              )
                return;
              state.session = fresh;
              if (next.plan?.kind !== "guide_element" || next.automatic || next.review)
                throw Error("Invalid guide");
              await showProposal(next);
            } catch (e) {
              const fresh = await invoke("session_status").catch(() => null);
              if (generation === state.epoch) {
                if (fresh && fresh.turn_id >= state.session.turn_id) state.session = fresh;
                status(typeof e === "string" ? e : "The choice is no longer available. Ask again.", true);
              }
            } finally {
              if (generation === state.epoch) {
                state.planning = false;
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
      heading.textContent = plan.count
        ? "Move " + plan.count + (plan.count === 1 ? " file?" : " files?")
        : "Move files?";
      body.textContent =
        "Choose the files and " +
        (plan.folder ? "the existing “" + plan.folder + "” folder." : "a destination folder.");
      details.textContent =
        "Review exact paths before moving. Synced folders may publish changes. Ask for Undo separately to restore them.";
      choice("Choose files", () => organize("proposed", id), true);
      status("No files have moved.");
    } else if (plan.kind === "window_action" && reply.automatic === "file_review") {
      heading.textContent = "Restore moved files?";
      body.textContent = "Review the original locations before restoring verified files.";
      choice("Review Undo", () => organize("proposed", id), true);
      status("No files have moved.");
    } else if (plan.kind === "draft_message") {
      const editor = $("message-draft");
      heading.textContent = "Unsent draft";
      editor.value = plan.text;
      editor.hidden = false;
      details.textContent =
        "Edit here. Copy the draft before closing or starting another request. Your edits stay on this device.";
      choice(
        "Select draft",
        () => {
          if (state.proposalId === id && state.session.turn_id === id) editor.select();
        },
        true,
      );
      if (!state.smokeMode) {
        const compose = choice(
          "Review in " + (state.session.capabilities.platform === "macos" ? "Mail" : "Outlook"),
          () => {
            if (editor.value === plan.text) return reviewDestination(id, "mail");
          },
        );
        editor.oninput = () => {
          compose.disabled = editor.value !== plan.text;
        };
        details.textContent =
          "Local edits stay here. Only the original text can be reviewed in your mail app. Its drafts may sync.";
      }
      status("Nothing sent. Sending mail is unavailable in this build.");
    } else if (plan.kind === "write_document") {
      return showDocumentReview({ id, from: "", to: plan.body, title: plan.title });
    } else if (plan.kind === "edit_document_copy") {
      return showDocumentReview({ id, from: plan.from, to: plan.to });
    } else if (plan.kind === "window_action" && plan.tool?.operation === "request_search_scope") {
      return runSiteSearch(reply, originalTask, {
        state, $, invoke, status, controls, resize, hasVoice, stopAll, choice, applyLaunch,
      });
    } else if (
      plan.kind === "window_action" &&
      (plan.tool?.operation === "read_folder" || plan.tool?.operation === "export_excel")
    ) {
      if (
        reply.automatic === "workspace" &&
        !state.image &&
        !hasVoice() &&
        state.session.turn_id === id
      ) {
        const workspaceLabel =
          plan.tool.operation === "export_excel"
            ? "Creating and verifying " + plan.tool.filename + "…"
            : "Reading files in folder…";
        return applyLaunch(id, { workspaceLabel });
      }
      heading.textContent = "Workspace step expired";
      body.textContent = "Submit the request again to run this step.";
      status("Nothing changed.");
    } else if (plan.kind === "window_action") {
      if (state.session.capabilities.platform === "macos" && !state.session.capabilities.accessibility)
        return showPermission("accessibility");
      if (state.session.capabilities.platform === "macos" && !state.session.capabilities.global_stop)
        return showPermission("input");
      if (
        reply.automatic === "window" &&
        !state.image &&
        !hasVoice() &&
        state.session.turn_id === id &&
        (state.session.selected_window || reply.target_app)
      ) {
        // The host stores the operation. No ID, label or authority comes from model prose.
        cleanReview();
        return beginAssist(null, true, id, !!reply.target_app, !!reply.more_steps, reply.action_label);
      }
      heading.textContent = "Choose a window in More, then ask again.";
      body.textContent = reply.action_label;
      status("No window action has run.");
    } else if (plan.kind === "create_document") {
      if (reply.automatic === "blank" && !state.image && !hasVoice() && state.session.turn_id === id)
        return applyLaunch(id, { appName: plan.app, blank: true });
      if (reply.automatic === "blank")
        return stopAll("The document request changed. Please review it again.");
      return showOpenOnly(id, plan.app, plan.body);
    } else if (plan.kind === "open_app" || plan.kind === "open_for_task") {
      if (!state.image && !hasVoice() && state.session.turn_id === id) {
        if (plan.kind === "open_app" && reply.automatic === "launch" && !reply.launch_review)
          return applyLaunch(id, { appName: plan.app });
        if (plan.kind === "open_for_task" && reply.automatic === "handoff" &&
            !reply.launch_review && originalTask && originalTask === (state.voiceDraft || $("request").value.trim()) &&
            ((!state.hiddenComposer && (!document.hidden || !!state.voiceDraft)) || state.yieldedByAssist) && !state.session.private)
          return applyLaunch(id, { appName: plan.app, reviewedTask: originalTask });
        if (
          plan.kind === "open_for_task" &&
          reply.launch_review === true &&
          reply.automatic == null &&
          originalTask &&
          originalTask === (state.voiceDraft || $("request").value.trim())
        )
          return showOpenOnly(id, plan.app, null, originalTask);
      }
      heading.textContent = "Launch unavailable";
      status("No app was opened.", true);
    } else {
      showAnswer(reply, { $, state, choice, draftFromAnswer, reviewDestination });
      if (plan.kind === "answer" && state.voiceDraft && !reply.excerpt_answer && !state.image) {
        // A completed answer needs no decision or pending Stop control.
        state.proposalId = null;
        status("");
        controls();
        resize();
        void onTurnSettled?.(id);
        return;
      }
      status("");
    }

    choice("Clear", () => stopAll());
    controls();
    resize();
  }

  async function organize(choice, id) {
    if (
      state.busy ||
      state.planning ||
      state.issuing ||
      hasVoice() ||
      state.smokeMode ||
      state.livePhase !== "idle"
    )
      return;
    if ((state.session.selected_window && choice !== "proposed") || state.image)
      return status("Clear the selected window and image first.", true);
    if (choice === "proposed") {
      if (state.proposalId !== id || state.session.turn_id !== id) return;
      cleanReview();
    } else if (!(await stopAll(""))) return;
    const generation = ++state.epoch;
    state.issuing = true;
    controls();
    try {
      const result = await invoke("organize_file", { expected: state.session.turn_id, choice });
      if (generation === state.epoch) status(result);
    } catch (error) {
      if (generation === state.epoch)
        status(typeof error === "string" ? error : "Check both locations before continuing.", true);
    } finally {
      const next = await invoke("session_status").catch(() => null);
      if (next && next.turn_id >= state.session.turn_id) state.session = next;
      state.issuing = false;
      renderStatus();
      controls();
      resize();
    }
  }
  if ($("move-local")) $("move-local").onclick = () => organize("move");
  if ($("undo-local")) $("undo-local").onclick = () => organize("undo");
  if ($("check-local")) $("check-local").onclick = () => organize("check");

  return { showProposal, showPermission, applyLaunch, showContinuation };
}

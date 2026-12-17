import { display, unmount } from "./preview.js";

const $ = (id) => document.getElementById(id);
const request = $("request");
let view,
  brief,
  palettes,
  last,
  inspected,
  stopSent = false,
  sending = false,
  nextId = 0;
let drawn = -1;

function editLabel({ op, kind, points, palette }) {
  const role = kind === "title" ? "Title" : kind === "caption" ? "Caption" : "Body";
  switch (op) {
    case "create":
      return "Draft started";
    case "advance":
    case "resume":
      return "Slide added";
    case "select":
      return "Slide selected";
    case "size":
      return role + " set to " + points + " pt";
    case "replace_text":
      return role + " updated";
    case "reuse_style":
      return "Typography applied to later slides";
    case "restyle":
      return "Palette changed to " + palette;
    case "move_chart":
      return "Chart moved";
    case "undo":
      return "Last edit undone";
    default:
      return "Change verified";
  }
}

function selected() {
  const { pages, selected } = view.state;
  return pages.findIndex((p) => p.id === selected);
}

function focusPage() {
  const { pages } = view.state;
  const i = inspected ?? selected();
  const previewOnly = i !== selected();
  $("preview").hidden = !pages.length;
  $("empty").hidden = !!pages.length;
  $("position").textContent = !pages.length
    ? "Preview"
    : "Slide " + (i + 1) + " of " + (pages.length + view.state.pending) + (previewOnly ? " · Preview only" : " · Selected");
  $("follow").hidden = !previewOnly;
  $("follow").textContent = "Return to slide " + (selected() + 1);
  $("size").hidden = previewOnly;
  $("size").textContent = (pages.length ? view.state.palette.toUpperCase() + " · " : "") + "1280 × 720";
  if (pages.length) display($("preview"), pages[i], i, palettes[view.state.palette]);
  else unmount($("preview"));
  Array.from($("slides").children).forEach((button, index) => {
    if (index === i) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  });
  showStatus();
}

function draw() {
  const { pages, revision, pending } = view.state;
  if (drawn !== revision) {
    drawn = revision;
    inspected = undefined;
    const strip = $("slides");
    for (const thumb of strip.querySelectorAll(".mini")) unmount(thumb);
    strip.replaceChildren();
    const minis = pages.map((page, index) => {
      const button = document.createElement("button");
      const mini = document.createElement("div");
      mini.className = "mini";
      mini.setAttribute("aria-hidden", "true");
      const label = document.createElement("span");
      label.className = "number";
      const title = page.objects.find((o) => o.kind === "title")?.text ?? "";
      label.textContent = index + 1 + "   " + title;
      button.className = "thumb";
      button.setAttribute("aria-label", "Preview slide " + (index + 1) + ". " + title);
      button.title = "Preview only. To edit this slide, submit a selection request.";
      button.append(mini, label);
      button.onclick = () => {
        inspected = index === selected() ? undefined : index;
        focusPage();
      };
      strip.append(button);
      return mini;
    });
    minis.forEach((mini, i) => display(mini, pages[i], i, palettes[view.state.palette]));
    strip.children[selected()]?.scrollIntoView({ block: "nearest" });
    focusPage();
  }
  $("count").textContent = pages.length + (pending ? " / " + (pending + pages.length) : "");
  $("revision").textContent = revision ? "Revision " + revision : "New draft";
  $("no-pages").hidden = !!pages.length;
  $("hints").hidden = !!view.history.length;
  $("events").replaceChildren(
    ...view.history.toReversed().map((edit) => {
      const li = document.createElement("li");
      const note = document.createElement("small");
      note.textContent = "Revision " + edit.revision + (edit.number ? " · Slide " + edit.number : "");
      li.append(note, editLabel(edit));
      return li;
    }),
  );
}

function showStatus() {
  const { pages, paused, pending } = view.state;
  const count = pages.length;
  const status = view.locked
    ? "Check the draft"
    : view.saving
      ? "Exporting…"
      : view.queued
        ? "Correction queued"
        : view.stopping
          ? "Stopping…"
          : view.active
            ? pending
              ? "Creating slides"
              : "Working…"
            : paused
              ? "Paused"
              : count
                ? "Ready"
                : "Ready for a brief";
  document.body.dataset.phase = view.locked
    ? "blocked"
    : view.active
      ? "working"
      : paused
        ? "paused"
        : "idle";
  $("status").textContent =
    status + (pending ? " · " + count + " of " + (count + pending) + " slides" : "");
  const hint =
    inspected === undefined
      ? ""
      : "Preview only. Slide " +
        (selected() + 1) +
        " is still selected for edits. To switch, submit “Select slide " +
        (inspected + 1) +
        ".” ";
  $("message").textContent = hint + (view.message || "Requests run only when you submit.");
  $("file").hidden = !view.file;
  $("file").textContent = view.file || "";
}

function controls() {
  const busy = view.active || view.queued || sending;
  $("example").disabled = busy || view.stopping || view.locked || !!request.value.trim();
  $("submit").disabled = sending || view.locked || view.queued || view.saving || !request.value.trim();
  $("submit").querySelector("span").textContent = busy || view.stopping ? "Send correction" : "Submit";
  $("stop").disabled = !busy;
  $("export").disabled = !view.exportable || sending || !!request.value.trim();
  request.disabled = view.locked;
  request.placeholder =
    view.state.pages.length || busy
      ? "Describe a change, ask to undo, or continue…"
      : "Describe a presentation or load the example…";
}

window.initializeDraft = ({ model, brief: example, palettes: colors }) => {
  brief = example;
  palettes = colors;
  $("model").textContent = model;
};

window.renderDraft = (next) => {
  if (view && next.sequence <= view.sequence) return;
  const first = !view;
  view = next;
  if (!view.active && !view.queued) stopSent = false;
  if (last && view.rejected === last.id && !request.value) {
    request.value = last.task;
    last = null;
  }
  draw();
  showStatus();
  controls();
  if (first) request.focus();
};

async function send(payload) {
  try {
    return await window.presentation(payload);
  } catch {
    return false;
  }
}

async function submit() {
  if (!view || $("submit").disabled || document.hidden) return;
  const job = { id: ++nextId, type: "submit", task: request.value, revision: view.state.revision };
  last = job;
  sending = true;
  request.value = "";
  request.focus();
  controls();
  const accepted = await send(job);
  if (!accepted && last === job) {
    if (!request.value) request.value = job.task;
    $("message").textContent = "The draft changed. Check the selection before submitting again.";
    last = null;
  }
  sending = false;
  controls();
}

async function stop() {
  if (!view || stopSent || $("stop").disabled) return;
  stopSent = true;
  $("status").textContent = "Stopping…";
  await send({ type: "stop" });
  stopSent = false;
}
request.addEventListener("input", () => {
  if (!view) return;
  if (view.active || view.queued || sending) void stop();
  controls();
});
request.addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
    event.preventDefault();
    if (event.isTrusted && !event.repeat) void submit();
  }
});
document.addEventListener("keydown", (event) => {
  if (event.isTrusted && event.key === "Escape" && !event.repeat) void stop();
});
$("submit").onclick = (e) => {
  if (e.isTrusted) void submit();
};
$("stop").onclick = (e) => {
  if (e.isTrusted) void stop();
};
$("export").onclick = async (e) => {
  if (!e.isTrusted || $("export").disabled) return;
  $("export").disabled = true;
  const accepted = await send({ type: "export", revision: view.state.revision });
  if (!accepted) controls();
};
$("quit").onclick = (e) => {
  if (e.isTrusted) void send({ type: "quit" });
};
$("follow").onclick = () => {
  inspected = undefined;
  focusPage();
};
$("example").onclick = () => {
  if ($("example").disabled) return;
  request.value = brief;
  request.focus();
  request.scrollTop = 0;
  controls();
};

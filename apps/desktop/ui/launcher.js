import { alignHint } from "./align.js";
let pixels = null;
// The model can only propose. Actions come from a fixed set of local buttons.
const $ = (id) => document.getElementById(id);
const invoke = window.__TAURI__?.core?.invoke;
let connected = { planner: false, notion: false },
  image = null,
  epoch = 0;
let planning = false,
  issuing = false,
  proposalId = null;

function status(text, error = false) {
  $("result").textContent =
    typeof text === "string" ? text : "Request failed. Check your settings.";
  $("result").dataset.error = String(error);
}
function resize() {
  const expanded = !$("config").hidden || !$("review").hidden || !!image;
  if (invoke) invoke("expand_launcher", { expanded }).catch(() => {});
}
function idle() {
  $("mode").textContent = connected.planner
    ? "Planner connected"
    : "Local launcher";
  $("connected").textContent =
    (connected.planner ? "Planner connected. " : "No planner. ") +
    (connected.notion ? "Notion token configured." : "No Notion token.");
  status(
    image
      ? "Review the screenshot. Submit to share it and your question with the planner."
      : connected.planner
        ? "App launches run locally. Other requests go to your planner for review."
        : "Open apps locally. Connect a planner in Settings for tasks and image guidance.",
  );
  $("request").placeholder = connected.planner
    ? "Ask for a task or open an app…"
    : "Open Notion";
}
function controls() {
  $("submit").textContent = planning ? "Stop" : image ? "Send ↵" : "Run ↵";
  $("submit").disabled = issuing;
  for (const id of [
    "request",
    "settings",
    "practice",
    "example",
    "capture",
    "attach",
    "remove",
  ])
    $(id).disabled = issuing;
}
function clean() {
  $("review").hidden = true;
  $("ring").hidden = true;
  $("actions").replaceChildren();
  $("details").textContent = "";
  $("heading").textContent = "";
  $("body").textContent = "";
  proposalId = null;
}
function cancel() {
  if (issuing) return;
  ++epoch;
  planning = false;
  clean();
  controls();
  resize();
  if (invoke) invoke("supersede").catch(() => {});
}
function clearImage() {
  pixels = null;
  image = null;
  controls();
  $("photo").removeAttribute("src");
  $("picture").hidden = true;
  $("file").value = "";
}
function settings(show) {
  if (issuing) return;
  cancel();
  clearImage();
  $("credentials").reset();
  $("config").hidden = !show;
  idle();
  resize();
  if (show) $("base").focus();
  else $("request").focus();
}
function choice(title, handler, primary = false) {
  const b = document.createElement("button");
  b.textContent = title;
  if (primary) b.className = "primary";
  b.onclick = handler;
  $("actions").append(b);
}
async function apply(effect) {
  if (issuing || !proposalId) return;
  const id = proposalId;
  proposalId = null;
  issuing = true;
  controls();
  $("actions").replaceChildren();
  status(
    effect === "create"
      ? "Creating one private page and checking its contents…"
      : "Applying the reviewed action…",
  );
  try {
    const result = await invoke("apply_proposal", { id, effect });
    if (effect === "create") {
      $("details").textContent = result;
      status(
        "Private page and all paragraphs verified. Select the page URL below to copy it.",
      );
    } else status(result);
  } catch (e) {
    status(e, true);
  } finally {
    issuing = false;
    controls();
  }
}
async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    status("Copied. Paste into your new private page.");
  } catch {
    const box = document.createElement("textarea");
    box.value = text;
    document.body.append(box);
    box.select();
    const ok = document.execCommand("copy");
    box.remove();
    status(
      ok
        ? "Copied. Paste into your new private page."
        : "Select and copy the draft text manually.",
      !ok,
    );
  }
}
async function launch(text) {
  if (issuing) return;
  issuing = true;
  controls();
  status("Looking for the installed app…");
  try {
    status(await invoke("launch_application", { text }));
  } catch (e) {
    status(e, true);
  } finally {
    issuing = false;
    controls();
  }
}
function review(p, id) {
  clean();
  proposalId = id;
  $("review").hidden = false;
  const title = $("heading"),
    body = $("body"),
    detail = $("details");
  status("Review the proposal. Nothing has been changed.");
  if (p.kind === "page") {
    title.textContent = p.title;
    body.textContent = p.paragraphs.join("\n\n");
    choice("Open Notion", () => launch("open Notion"), !connected.notion);
    choice("Copy title", () => copy(p.title));
    choice("Copy body", () => copy(body.textContent));
    choice("Save in Documents", () => apply("save"));
    if (connected.notion) {
      detail.textContent =
        "Destination: Private in the workspace of your connected Notion token.";
      choice(
        "Create private page…",
        () => {
          $("actions").replaceChildren();
          detail.textContent =
            "Confirm one new private page with the exact title and text above. No sharing or overwriting.";
          choice("Confirm creation", () => apply("create"), true);
          choice("Back", () => review(p, id));
        },
        true,
      );
    } else
      detail.textContent =
        "No Notion token. Create a blank page under Private and paste the title and body, or connect a personal access token before planning for automatic creation.";
  } else if (p.kind === "open") {
    title.textContent = "Open " + p.app + "?";
    choice("Launch app", () => apply("open"), true);
  } else {
    title.textContent =
      p.kind === "point" ? "Look at the yellow mark" : "Planner reply";
    body.textContent = p.text;
    if (p.kind === "point") {
      const [l, t, r, b] = pixels ? alignHint(pixels, p.rect) : p.rect;
      const x = Math.max(0, l - (r - l) * 0.07),
        y = Math.max(0, t - (b - t) * 0.2);
      const right = Math.min(1000, r + (r - l) * 0.07),
        bottom = Math.min(1000, b + (b - t) * 0.2);
      Object.assign($("ring").style, {
        left: x / 10 + "%",
        top: y / 10 + "%",
        width: (right - x) / 10 + "%",
        height: (bottom - y) / 10 + "%",
      });
      $("ring").hidden = false;
    }
    status("Guidance only. Check the current screen before acting.");
  }
  choice("Dismiss", () => {
    cancel();
    clearImage();
    idle();
    resize();
  });
  resize();
}
async function submit() {
  if (issuing || !invoke) return;
  if (planning) {
    cancel();
    status("Stopped. Late replies will be discarded.");
    return;
  }
  const task = $("request").value.trim();
  if (!task) return status("Enter an app command or describe a task.", true);
  $("config").hidden = true;
  $("credentials").reset();
  clean();
  const generation = ++epoch;
  if (
    !image &&
    /^(open|start|launch)\s+/i.test(task) &&
    !/(\s(and|then|to create)\s|[,;])/i.test(task)
  ) {
    await launch(task);
    if ($("result").dataset.error !== "true") $("request").value = "";
    resize();
    return;
  }
  if (!connected.planner && task !== "test draft") {
    settings(true);
    status(
      "Add a trusted API root and model to use AI. App launches need no setup.",
      true,
    );
    return;
  }
  planning = true;
  controls();
  status(
    image
      ? "Locating the control in your screenshot…"
      : "Planning… No actions will run until you choose one.",
  );
  try {
    const id = await invoke("supersede");
    if (generation !== epoch) return;
    const proposal = await invoke("propose", { id, task, image });
    if (generation === epoch) review(proposal, id);
  } catch (e) {
    if (generation === epoch) status(e, true);
  } finally {
    if (generation === epoch) {
      planning = false;
      controls();
    }
  }
}
$("command").onsubmit = (e) => {
  e.preventDefault();
  submit();
};
$("request").oninput = () => {
  if (planning || proposalId) {
    cancel();
    idle();
  }
};
$("settings").onclick = () => settings($("config").hidden);
$("close").onclick = () => settings(false);
$("example").onclick = () => {
  cancel();
  clearImage();
  $("config").hidden = true;
  $("credentials").reset();
  $("request").value =
    "Open Notion and create a new project planning page titled “Open Source Skydive — Project Plan” for a macOS and Windows assistant. Today it launches apps, drafts pages, and marks controls on shared screenshots. Next, test guiding a live window with pencil marks, interruption and undo. Include a test for stale clicks and a 150 ms pause target. Do not invent other features. Screenshots are sent to the configured model only after explicit submission.";
  $("request").focus();
  idle();
  resize();
};
$("practice").onclick = async () => {
  if (!invoke) return location.assign("index.html");
  cancel();
  clearImage();
  idle();
  resize();
  try {
    await invoke("show_practice");
  } catch {
    status("Could not open the practice editor.", true);
  }
};
async function connect(disconnect) {
  const config = {};
  for (const key of ["base", "model", "key", "notion"])
    config[key] = disconnect ? "" : $(key).value.trim();
  $("credentials").reset();
  try {
    connected = await invoke("configure", { config, disconnect });
    settings(false);
  } catch (e) {
    status(e, true);
  }
}
$("credentials").onsubmit = (e) => {
  e.preventDefault();
  connect(false);
};
$("disconnect").onclick = () => connect(true);
$("remove").onclick = () => {
  cancel();
  clearImage();
  idle();
  resize();
};
function frame(source, w, h) {
  if (!w || !h) throw Error();
  const scale = Math.min(1, 1440 / Math.max(w, h));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(w * scale);
  canvas.height = Math.round(h * scale);
  canvas.getContext("2d").drawImage(source, 0, 0, canvas.width, canvas.height);
  cancel();
  pixels = canvas
    .getContext("2d")
    .getImageData(0, 0, canvas.width, canvas.height);
  image = canvas.toDataURL("image/jpeg", 0.87);
  $("picture").hidden = false;
  $("photo").src = image;
  if (!$("request").value.trim())
    $("request").value = "Where should I click next?";
  idle();
  controls();
  resize();
}
async function loadImage(file) {
  if (!file || issuing) return;
  cancel();
  clearImage();
  if (!connected.planner)
    return status("Connect a planner before attaching a screenshot.", true);
  if (
    !["image/jpeg", "image/png", "image/webp"].includes(file.type) ||
    file.size > 16000000
  )
    return status("Select a PNG, JPEG or WebP under 16 MB.", true);
  const before = epoch;
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    if (!issuing && epoch === before) frame(img, img.width, img.height);
  } catch {
    status("Could not load this screenshot.", true);
  } finally {
    URL.revokeObjectURL(url);
  }
}
$("attach").onclick = () =>
  connected.planner ? $("file").click() : settings(true);
$("file").onchange = () => loadImage($("file").files[0]);
document.addEventListener("paste", (e) => {
  if (!$("config").hidden || !e.clipboardData?.files.length) return;
  e.preventDefault();
  loadImage(e.clipboardData.files[0]);
});
$("capture").onclick = async () => {
  if (!connected.planner) return settings(true);
  cancel();
  clearImage();
  const before = epoch;
  let stream;
  try {
    stream = await navigator.mediaDevices.getDisplayMedia({
      video: true,
      audio: false,
    });
    const video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    video.srcObject = stream;
    await video.play();
    if (!issuing && epoch === before)
      frame(video, video.videoWidth, video.videoHeight);
  } catch {
    status(
      "Capture unavailable or cancelled. Paste or attach a screenshot instead.",
      true,
    );
  } finally {
    stream?.getTracks().forEach((t) => t.stop());
  }
};
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !issuing) {
    settings(false);
    status("Stopped. No pending action.");
  }
});
async function init() {
  if (!invoke) {
    $("submit").disabled = true;
    return status("Open the native app to run desktop tasks.", true);
  }
  connected = await invoke("connections");
  idle();
  if (await invoke("is_smoke")) {
    try {
      {
        $("request").value = "open /tmp";
        await submit();
        if ($("result").dataset.error !== "true") throw Error();
        $("request").value = "open notion";
        await submit();
        if ($("result").textContent !== "Simulated notion") throw Error();
        $("request").value = "test draft";
        await submit();
        if ($("heading").textContent !== "Smoke draft" || $("review").hidden)
          throw Error();
        cancel();
      }
      await invoke("show_practice");
    } catch {
      await invoke("complete_smoke", { passed: false });
    }
  }
}
init().catch(() =>
  status("Could not initialize the desktop connection.", true),
);

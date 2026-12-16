const $ = (s) => document.querySelector(s),
  all = (s) => Array.from(document.querySelectorAll(s));
const ratios = { wide: "16:9", portrait: "9:16", square: "1:1" };
const names = { wide: "Wide", portrait: "Portrait", square: "Square" };
const panel = $("#panel"),
  note = $("#note"),
  board = $("#board"),
  ink = $("#ink");
let seed = 925,
  rand = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
for (let n = 0; n < 225; n++) {
  let y = 247 + rand() * 176,
    x = rand() * 810,
    w = 5 + rand() * (y - 215) * 0.24;
  $("#ripples").insertAdjacentHTML(
    "beforeend",
    '<path d="M' +
      x +
      " " +
      y +
      "h" +
      w +
      '" stroke="' +
      (Math.abs(x - 428) < 55
        ? "#fff9d3"
        : rand() < 0.5
          ? "#fbf1d5"
          : "#106474") +
      '" opacity="' +
      (0.13 + rand() * 0.37) +
      '" stroke-width="' +
      (0.4 + rand() * 1.8) +
      '"/>',
  );
}
let color,
  mode,
  goal,
  value,
  pending,
  historyList,
  taskId = 0,
  timer,
  paused,
  banner,
  done,
  activeEl;
const remember = $("#keep"),
  key = "skydive-practice-ink-v1";
function recall() {
  try {
    const v = localStorage.getItem(key);
    return all("[data-color]").some((b) => b.dataset.color === v) ? v : null;
  } catch {
    remember.disabled = true;
    return null;
  }
}
function saveInk() {
  try {
    if (remember.checked) localStorage.setItem(key, color);
    else localStorage.removeItem(key);
  } catch {
    remember.checked = false;
    remember.disabled = true;
    $("#status").textContent =
      "Local preferences are unavailable in this browser.";
  }
}
remember.checked = !!recall();
remember.onchange = saveInk;
function setInk(v) {
  color = v;
  if (remember.checked) saveInk();
  document.body.style.setProperty("--ink", v);
  all("[data-color]").forEach((x) => {
    x.style.setProperty("--sw", x.dataset.color);
    x.setAttribute("aria-pressed", String(v === x.dataset.color));
  });
}
const path = (d, w, alpha, animate) =>
  '<path d="' +
  d +
  '" pathLength="1" class="' +
  (animate ? "plot" : "") +
  '" stroke-width="' +
  w +
  '" opacity="' +
  alpha +
  '"/>';
function place(animate = false) {
  let e = activeEl;
  if (!e || note.hidden || !e.isConnected || !e.getClientRects().length) {
    ink.innerHTML = "";
    return;
  }
  let b = board.getBoundingClientRect(),
    r = e.getBoundingClientRect(),
    cx = r.left - b.left + r.width / 2,
    cy = r.top - b.top + r.height / 2;
  let rx = r.width / 2 + (panel.hidden ? 9 : 6),
    ry = r.height / 2 + (panel.hidden ? 8 : 3),
    left = cx < b.width / 2,
    tiny = b.width < 540;
  let x = left
    ? Math.min(b.width - note.offsetWidth - 12, cx + rx + 68)
    : Math.max(12, cx - rx - note.offsetWidth - 68);
  let y = cy < 100 ? cy + 87 : cy < 210 ? cy + 100 : cy - 107;
  if (tiny && panel.hidden) y = cy + 95;
  if (!panel.hidden && b.width < 640) {
    note.style.maxWidth = Math.max(94, b.width - panel.offsetWidth - 47) + "px";
    x = left ? b.width - note.offsetWidth - 10 : 10;
    y = cy < 200 ? cy + 65 : cy - 115;
  }
  y = Math.max(13, Math.min(y, b.height - note.offsetHeight - 19));
  note.style.left = x + "px";
  note.style.top = y + "px";
  let sx = left ? x + 9 : x + note.offsetWidth - 9,
    sy = y > cy ? y + 6 : y + note.offsetHeight - 6;
  let tx = cx + (left ? 1 : -1) * rx * 0.53,
    ty = cy + (sy > cy ? 1 : -1) * (ry + 7);
  if (!panel.hidden) {
    tx = cx + (left ? 1 : -1) * (rx + 5);
    ty = cy + (sy > cy ? 8 : -8);
  }
  let mx = sx + (tx - sx) * (panel.hidden ? 0.75 : 0.2),
    my = sy + (ty - sy) * (panel.hidden ? 0.15 : 0.52),
    angle = Math.atan2(ty - my, tx - mx);
  let d = "M" + sx + " " + sy + "Q" + mx + " " + my + " " + tx + " " + ty;
  for (let a of [angle + 0.55, angle - 0.55])
    d +=
      "M" + tx + " " + ty + "l" + -15 * Math.cos(a) + " " + -15 * Math.sin(a);
  let marks = path(d, 3.5, 0.97, animate);
  for (let i = 0; i < 5; i++) {
    let curve = "";
    for (let j = 0; j <= 116; j++) {
      let t = j * 0.058 + i * 0.11 - 0.35,
        a =
          cx +
          (rx +
            Math.cos(4 * t + i) * 1.7 +
            i * 0.51 +
            Math.sin(j * 17 + i) * 0.78) *
            Math.cos(t),
        z =
          cy +
          (ry +
            Math.sin(3 * t + i) * 1.45 +
            i * 0.55 +
            Math.sin(29 * j + i) * 0.64) *
            Math.sin(t) +
          (a - cx) * 0.021;
      curve += (j ? "L" : "M") + a.toFixed(1) + " " + z.toFixed(1);
    }
    marks += path(curve, i === 1 ? 3.5 : 1.4, i === 1 ? 0.91 : 0.56, animate);
  }
  ink.innerHTML = marks;
}
function current() {
  if (panel.hidden) return $("#format");
  if (pending !== goal) return $('[data-id="' + goal + '"]');
  return $("#apply");
}
function render(extra = "") {
  const title = names[goal] + " " + ratios[goal];
  $("#art").className = "art " + value;
  $("#ratio").textContent = ratios[value];
  $("#format").setAttribute("aria-expanded", !panel.hidden);
  all(".choice").forEach((e) =>
    e.setAttribute("aria-pressed", e.dataset.id === pending),
  );
  for (let id of ["guide", "drive"]) {
    $("#" + id).classList.toggle("active", mode === id && !paused && !done);
    $("#" + id).setAttribute("aria-pressed", mode === id && !paused && !done);
  }
  $("#undo").disabled = !historyList.length;
  $("#stop").disabled = paused || done;
  const step = panel.hidden ? 0 : pending === goal ? 2 : 1;
  let lines = [
    "Open Format.",
    "Choose " + title + ".",
    "Apply the new format.",
  ];
  let message =
    mode === "guide"
      ? "Click the circled control to make the canvas " +
        names[goal].toLowerCase() +
        "."
      : "Applying " + title + " in the sample editor. Press Esc to stop.";
  if (done)
    message = "Canvas now set to " + title + ". You can undo the change.";
  if (paused) message = banner || "Paused. Pick Show me or Do it to continue.";
  $("#status").textContent = extra || message;
  note.style.maxWidth = "";
  note.hidden = done || paused;
  activeEl = note.hidden ? null : current();
  if (activeEl)
    note.innerHTML =
      "<small>" +
      (mode === "guide" ? "SHOW ME" : "DOING") +
      " &nbsp; " +
      (step + 1) +
      " / 3</small>" +
      lines[step];
  place(true);
}
// Keep all effects inside this document. A real OS adapter must own both the
// actual input and the independent readback. Never authorize them from WebView data.
const invoke = window.__TAURI__?.core?.invoke;
const preview = location.protocol === "file:" && !invoke;
let revision = 1,
  smoke = false,
  smokeArmed,
  verifiedCount = 0,
  sequence = Promise.resolve(),
  wake;
function halt() {
  ++taskId;
  clearTimeout(timer);
  wake?.();
  wake = undefined;
}
function readTarget(target) {
  if (target === 1) return panel.hidden ? 0 : 1;
  if (target === 2)
    return (
      ["wide", "portrait", "square"].findIndex(
        (name) =>
          $('[data-id="' + name + '"]').getAttribute("aria-pressed") === "true",
      ) + 2
    );
  return Object.values(ratios).indexOf($("#ratio").textContent) + 2;
}
async function play(token) {
  const valid = () => token === taskId && mode === "drive" && !done && !paused;
  while (valid()) {
    const el = current(),
      before = revision;
    const target = el.id === "format" ? 1 : el.id === "apply" ? 3 : 2;
    const expected = target === 1 ? 1 : Object.keys(ratios).indexOf(goal) + 2;
    if (!invoke && !preview) throw Error("Desktop bridge unavailable");
    const id = invoke ? await invoke("next_step") : 0;
    if (!valid()) return;
    if (
      invoke &&
      !(await invoke("arm_step", { id, revision: before, target, expected }))
    )
      throw Error("Controller busy");
    if (valid())
      await new Promise((resolve) => {
        wake = resolve;
        timer = setTimeout(resolve, smoke ? 90 : 1350);
        // Signal the smoke test only after Rust armed this step and Stop can wake it.
        if (smoke) smokeArmed?.();
      });
    wake = undefined;
    const currentTarget = () =>
      valid() &&
      revision === before &&
      current() === el &&
      el.getClientRects().length > 0;
    if (!currentTarget()) {
      if (invoke) await invoke("cancel_step", { id });
      if (valid()) continue;
      return;
    }
    if (
      invoke &&
      (await invoke("dispatch_step", { id, revision, target })) !== "permit"
    )
      throw Error("Stale operation");
    // Stop or a real user click may arrive while the native call is pending.
    if (!currentTarget()) {
      if (invoke)
        await invoke("observe_step", {
          id,
          revision: ++revision,
          target,
          result: 0,
        });
      if (valid()) continue;
      return;
    }
    advance(el, true);
    const result = readTarget(target);
    const ok = invoke
      ? (await invoke("observe_step", { id, revision, target, result })) ===
        "verified"
      : result === expected;
    if (!ok) throw Error("Unverified action");
    verifiedCount++;
    if (token !== taskId) return;
    if (target === 3) {
      done = true;
      render();
      return;
    }
  }
}
function runStep() {
  if (mode !== "drive" || paused || done) return;
  const token = taskId;
  sequence = sequence
    .then(() => play(token))
    .catch(() => {
      if (token === taskId)
        pause(
          "Could not verify the step. Check the canvas and reset the demo.",
        );
    });
}
function advance(el, automatic = false) {
  revision++;
  if (!automatic && mode === "drive") {
    halt();
    mode = "guide";
  }
  if (el === $("#format")) {
    panel.hidden = !panel.hidden;
    pending = value;
  } else if (el === $("#close")) {
    panel.hidden = true;
    pending = value;
  } else if (el === $("#apply")) {
    if (value !== pending) historyList.push(value);
    value = pending;
    panel.hidden = true;
    if (!automatic && value === goal) {
      done = true;
      halt();
    }
  } else pending = el.dataset.id;
  render();
}
function start(m, g) {
  halt();
  mode = m;
  goal = g;
  paused = false;
  done = false;
  banner = "";
  if (value === goal) {
    panel.hidden = true;
    pending = value;
    done = true;
  }
  render();
  runStep();
}
function pause(why = "") {
  halt();
  paused = true;
  done = false;
  banner = why;
  render();
}
function undo() {
  revision++;
  halt();
  if (!historyList.length) {
    pause("Nothing to undo. Choose a format to continue.");
    return;
  }
  goal = value;
  pending = value = historyList.pop();
  panel.hidden = true;
  pause("Undone. Restored " + names[value] + " " + ratios[value] + ".");
}
function reset() {
  revision++;
  halt();
  value = pending = "wide";
  goal = "portrait";
  panel.hidden = true;
  historyList = [];
  $(".bar").classList.remove("flip");
  setInk(recall() || "#ffe05c");
  start("guide", goal);
}
function command(text) {
  const t = text.toLowerCase().trim();
  if (/^(open|launch|start)\b/.test(t)) {
    pause(
      "This is the practice editor. Type that command in the desktop launcher to open a real app.",
    );
    return;
  }
  if (/\b(stop|pause|cancel|wait)\b/.test(t)) {
    pause();
    return;
  }
  if (/undo/.test(t)) {
    undo();
    return;
  }
  let recolor = all("[data-color]").find((e) =>
    t.includes(e.getAttribute("aria-label").toLowerCase()),
  );
  if (recolor) {
    setInk(recolor.dataset.color);
    place(true);
  }
  const formats = t.match(
    /\b(?:square|1:1|portrait|vertical|9:16|wide|horizontal|16:9)\b/g,
  );
  const last = formats?.at(-1) || "";
  const g = /square|1:1/.test(last)
    ? "square"
    : /portrait|vertical|9:16/.test(last)
      ? "portrait"
      : last
        ? "wide"
        : null;
  const m = /show|guide|teach/.test(t)
    ? "guide"
    : /do it|apply|make it|do this/.test(t)
      ? "drive"
      : null;
  if (m || g) {
    start(m || "guide", g || goal);
    return;
  }
  if (!recolor)
    pause("Try “Show me square”, “Use mint ink”, “Do it”, “Stop” or “Undo”.");
}
for (let b of all(".choice,#apply,#close,#format"))
  b.onclick = () => advance(b);
all("[data-color]").forEach(
  (e) =>
    (e.onclick = () => {
      setInk(e.dataset.color);
      place(true);
    }),
);
all("#presets button").forEach(
  (e) => (e.onclick = () => command(e.textContent)),
);
$("#guide").onclick = () => start("guide", goal);
$("#drive").onclick = () => start("drive", goal);
$("#stop").onclick = () => pause();
$("#reset").onclick = reset;
$("#undo").onclick = undo;
$("#move").onclick = () => {
  revision++;
  $(".bar").classList.toggle("flip");
  render();
};
$("form").onsubmit = (e) => {
  e.preventDefault();
  command($("#words").value);
  $("#words").value = "";
};
$("#words").oninput = () => {
  if (mode === "drive" && !done && !paused) pause("Paused while you type.");
};
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") pause();
});
function visibilityChanged(hidden) {
  if (hidden && mode === "drive" && !done) pause();
}
document.addEventListener("visibilitychange", () => {
  // Only the isolated --smoke-test editor uses scripted visibility below.
  // Desktop effects are disabled in that process. A user's editor always pauses.
  if (!smoke) visibilityChanged(document.hidden);
});
new ResizeObserver(() => {
  note.style.maxWidth = "";
  place();
}).observe(board);
window.addEventListener("resize", () => {
  note.style.maxWidth = "";
  place();
});
reset();

async function selfTest() {
  const check = (label, condition) => {
    if (!condition)
      throw Error(
        `Practice failed at ${label} (verified=${verifiedCount}, paused=${paused}, hidden=${document.hidden})`,
      );
  };
  try {
    smoke = true;
    check(
      "isolation",
      await invoke("session_status").then(
        () => false,
        () => true,
      ),
    );
    check(
      "first mark",
      !note.hidden && current() === $("#format") && ink.querySelector("path"),
    );
    $("#format").click();
    check("format", current().dataset.id === "portrait");
    $("#move").click();
    check("move", $(".bar").classList.contains("flip"));
    // Stop and visibility loss must both interrupt an armed operation before
    // dispatch. Inject the visibility transition at a deterministic point.
    for (const [label, interrupt] of [
      ["stop", () => $("#stop").click()],
      ["visibility loss", () => visibilityChanged(true)],
    ]) {
      const armed = new Promise((ready) => {
        smokeArmed = ready;
      });
      $("#drive").click();
      await Promise.race([
        armed,
        sequence.then(() => {
          throw Error("Practice stopped before the controller armed a step.");
        }),
      ]);
      smokeArmed = undefined;
      interrupt();
      await sequence;
      check(label, paused && pending === "wide" && verifiedCount === 0);
    }
    command("Show me portrait. Actually, square.");
    check("correction", goal === "square" && mode === "guide");
    $("#drive").click();
    await sequence;
    check(
      "square",
      done &&
        value === "square" &&
        $("#ratio").textContent === "1:1" &&
        verifiedCount === 2,
    );
    $("#undo").click();
    check("undo", value === "wide");
    reset();
    $("#drive").click();
    await sequence;
    check("portrait", done && value === "portrait" && verifiedCount === 5);
    await invoke("complete_smoke", { passed: true });
  } catch (err) {
    await invoke("complete_smoke", {
      passed: false,
      detail: String(err?.message || err),
    });
  }
}
if (invoke)
  invoke("is_smoke").then((enabled) => {
    if (enabled) selfTest();
  });

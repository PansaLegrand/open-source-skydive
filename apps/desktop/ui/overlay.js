// All geometry is local. Labels and instructions are data, never SVG markup.
const ink = document.getElementById("ink");
const labels = document.getElementById("labels");

function sketchOval(cx, cy, rx, ry, color, animate) {
  for (let i = 0; i < 4; i++) {
    let d = "";
    for (let j = 0; j <= 84; j++) {
      const t = j * 0.078 + i * 0.14 - 0.3;
      const x =
        cx +
        (rx +
          Math.cos(4 * t + i) * 1.4 +
          i * 0.45 +
          Math.sin(j * 13 + i) * 0.6) *
          Math.cos(t);
      const y =
        cy +
        (ry +
          Math.sin(3 * t + i) * 1.2 +
          i * 0.45 +
          Math.sin(19 * j + i) * 0.5) *
          Math.sin(t);
      d += (j ? "L" : "M") + x.toFixed(1) + " " + y.toFixed(1);
    }
    const width = i === 1 ? 3.2 : 1.5;
    for (const shadow of [true, false]) {
      const path = document.createElementNS(
        "http://www.w3.org/2000/svg",
        "path",
      );
      path.setAttribute("d", d);
      path.setAttribute("pathLength", "1");
      if (animate) path.classList.add("plot");
      path.setAttribute("stroke", shadow ? "#182221" : color);
      path.setAttribute("stroke-width", String(width + (shadow ? 2 : 0)));
      path.setAttribute("opacity", shadow ? "0.38" : i === 1 ? "0.96" : "0.62");
      ink.append(path);
    }
  }
}

let previousKey = null;
function render(payload) {
  const { origin_x = 0, origin_y = 0, scale = 1, marks = [] } = payload || {};
  ink.replaceChildren();
  labels.replaceChildren();
  if (
    !Array.isArray(marks) ||
    !marks.length ||
    ![origin_x, origin_y, scale].every(Number.isFinite) ||
    scale <= 0
  ) {
    previousKey = null;
    return;
  }

  const vw = window.innerWidth,
    vh = window.innerHeight;
  const boxes = marks.slice(0, 4).flatMap((mark) => {
    const bounds = mark?.bounds;
    if (
      !bounds ||
      ![bounds.x, bounds.y, bounds.width, bounds.height].every(
        Number.isFinite,
      ) ||
      bounds.width <= 0 ||
      bounds.height <= 0
    )
      return [];
    const x = (bounds.x - origin_x) / scale;
    const y = (bounds.y - origin_y) / scale;
    const w = bounds.width / scale,
      h = bounds.height / scale;
    if (x + w < 0 || y + h < 0 || x >= vw || y >= vh) return [];
    return [{ mark, x, y, w, h }];
  });
  const key = JSON.stringify(
    boxes.map(({ mark: m }) => [m.window_id, m.element_id, m.label, m.badge]),
  );
  const animate = key !== previousKey;
  previousKey = key;
  const occupied = [...boxes];
  const overlaps = (a, b) =>
    a.x < b.x + b.w + 9 &&
    a.x + a.w + 9 > b.x &&
    a.y < b.y + b.h + 9 &&
    a.y + a.h + 9 > b.y;
  for (const { mark, x, y, w, h } of boxes) {
    const color = /^#[0-9a-f]{6}$/i.test(mark.color) ? mark.color : "#ffe05c";
    sketchOval(
      x + w / 2,
      y + h / 2,
      Math.max(8, w / 2) + 7,
      Math.max(8, h / 2) + 6,
      color,
      animate,
    );
    if (mark.badge != null) {
      const badge = document.createElement("div");
      badge.className = "badge";
      badge.style.setProperty("--ink", color);
      badge.style.left = Math.max(4, Math.min(vw - 28, x - 14)) + "px";
      badge.style.top = Math.max(4, Math.min(vh - 28, y - 14)) + "px";
      badge.textContent = String(mark.badge);
      labels.append(badge);
    }
    if (mark.label || mark.instruction) {
      const pill = document.createElement("div");
      pill.className = "pill";
      pill.style.setProperty("--ink", color);
      const small = document.createElement("small");
      small.textContent =
        mark.badge != null
          ? "#" + mark.badge + " · " + (mark.label || "Option")
          : mark.label || "GUIDE";
      pill.append(small);
      if (mark.instruction) {
        const text = document.createElement("div");
        text.textContent = mark.instruction;
        pill.append(text);
      }
      labels.append(pill);
      const pw = pill.offsetWidth,
        ph = pill.offsetHeight;
      const candidates = [
        [x, y + h + 15],
        [x, y - ph - 15],
        [x + w + 15, y],
        [x - pw - 15, y],
      ];
      const placement = candidates
        .map(([px, py]) => ({
          x: Math.min(Math.max(8, px), vw - pw - 8),
          y: Math.min(Math.max(8, py), vh - ph - 8),
          w: pw,
          h: ph,
        }))
        .find(
          (candidate) => !occupied.some((rect) => overlaps(rect, candidate)),
        );
      // The launcher keeps the full instruction when there is no clear space.
      if (!placement) {
        pill.remove();
        continue;
      }
      pill.style.left = placement.x + "px";
      pill.style.top = placement.y + "px";
      occupied.push(placement);
    }
  }
}

// An initial frame may precede subscription. A later update (including hide)
// always wins if it races the native snapshot returned by overlay_ready.
async function subscribe() {
  let last = 0;
  const accept = (payload) => {
    if (
      !payload ||
      !Number.isSafeInteger(payload.sequence) ||
      payload.sequence <= last
    )
      return;
    last = payload.sequence;
    render(payload);
  };
  await window.__TAURI__.event.listen("overlay:marks", ({ payload }) =>
    accept(payload),
  );
  accept(await window.__TAURI__.core.invoke("overlay_ready"));
}
if (window.__TAURI__) subscribe().catch(() => render(null));

// All geometry is local. Labels and instructions are data, never SVG markup.
const ink = document.getElementById("ink");
const labels = document.getElementById("labels");
const SVG_NS = "http://www.w3.org/2000/svg";

function appendDualStroke(d, width, color, animate, primaryOpacity = "0.96") {
  for (const shadow of [true, false]) {
    const path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", d);
    path.setAttribute("pathLength", "1");
    if (animate) path.classList.add("plot");
    path.setAttribute("stroke", shadow ? "#141e1d" : color);
    path.setAttribute("stroke-width", String(width + (shadow ? 2.2 : 0)));
    path.setAttribute("opacity", shadow ? "0.42" : primaryOpacity);
    ink.append(path);
  }
}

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
    appendDualStroke(d, width, color, animate, i === 1 ? "0.96" : "0.62");
  }
}

// Hand-sketched rounded highlight box for wide inputs, URL bars, and rows so
// wide targets are framed tightly without ballooning vertically into neighbors.
function sketchRoundedBox(x, y, w, h, color, animate) {
  const padX = 5,
    padY = 4;
  const bx = x - padX,
    by = y - padY,
    bw = w + padX * 2,
    bh = h + padY * 2;
  const r = Math.min(10, bw / 4, bh / 2.2);
  for (let pass = 0; pass < 2; pass++) {
    const jx = pass === 0 ? 0 : 0.9;
    const jy = pass === 0 ? 0 : -0.7;
    const x0 = (bx + jx).toFixed(1),
      y0 = (by + jy).toFixed(1),
      x1 = (bx + bw - jx).toFixed(1),
      y1 = (by + bh - jy).toFixed(1),
      xr0 = (bx + r + jx).toFixed(1),
      xr1 = (bx + bw - r - jx).toFixed(1),
      yr0 = (by + r + jy).toFixed(1),
      yr1 = (by + bh - r - jy).toFixed(1);
    const d =
      `M${xr0} ${y0} L${xr1} ${y0} Q${x1} ${y0} ${x1} ${yr0} ` +
      `L${x1} ${yr1} Q${x1} ${y1} ${xr1} ${y1} ` +
      `L${xr0} ${y1} Q${x0} ${y1} ${x0} ${yr1} ` +
      `L${x0} ${yr0} Q${x0} ${y0} ${xr0} ${y0}`;
    appendDualStroke(
      d,
      pass === 0 ? 2.9 : 1.4,
      color,
      animate,
      pass === 0 ? "0.96" : "0.58",
    );
  }
}

function edgePoint(rect, from) {
  const cx = rect.x + rect.w / 2,
    cy = rect.y + rect.h / 2;
  const dx = from.x - cx,
    dy = from.y - cy;
  if (dx === 0 && dy === 0) return { x: cx, y: cy };
  const tx = dx === 0 ? Infinity : rect.w / 2 / Math.abs(dx);
  const ty = dy === 0 ? Infinity : rect.h / 2 / Math.abs(dy);
  const t = Math.min(tx, ty, 1);
  return { x: cx + dx * t, y: cy + dy * t };
}

// Curved flight arrow pointing into the primary guided target from the clearest
// in-viewport quadrant, stopping just outside the highlight border.
function drawCurvedArrow(box, vw, vh, occupied, overlaps, color, animate) {
  const reach = 64;
  const padded = {
    x: box.x - 10,
    y: box.y - 9,
    w: box.w + 20,
    h: box.h + 18,
  };
  const dirs = [
    [-1, -1],
    [1, -1],
    [-1, 1],
    [1, 1],
  ];
  let start = null;
  for (const [dx, dy] of dirs) {
    const sx = (dx < 0 ? padded.x : padded.x + padded.w) + dx * reach;
    const sy = (dy < 0 ? padded.y : padded.y + padded.h) + dy * reach * 0.62;
    if (sx < 14 || sy < 14 || sx > vw - 14 || sy > vh - 14) continue;
    const probe = { x: sx - 12, y: sy - 12, w: 24, h: 24 };
    if (!occupied.some((r) => overlaps(r, probe))) {
      start = { x: sx, y: sy };
      break;
    }
  }
  if (!start) return;
  const tip = edgePoint(padded, start);
  const dx = tip.x - start.x,
    dy = tip.y - start.y;
  const dist = Math.hypot(dx, dy);
  if (dist < 24) return;
  let nx = -dy / dist,
    ny = dx / dist;
  if (ny > 0 || (ny === 0 && nx > 0)) {
    nx = -nx;
    ny = -ny;
  }
  const bend = Math.min(dist * 0.2, 48);
  const ctrl = {
    x: (start.x + tip.x) / 2 + nx * bend,
    y: (start.y + tip.y) / 2 + ny * bend,
  };
  const shaft = `M${start.x.toFixed(1)} ${start.y.toFixed(1)} Q${ctrl.x.toFixed(1)} ${ctrl.y.toFixed(1)} ${tip.x.toFixed(1)} ${tip.y.toFixed(1)}`;
  appendDualStroke(shaft, 2.7, color, animate, "0.94");

  const angle = Math.atan2(tip.y - ctrl.y, tip.x - ctrl.x);
  const spread = Math.PI / 6.8,
    headLen = 12.5;
  const leftX = tip.x - Math.cos(angle - spread) * headLen,
    leftY = tip.y - Math.sin(angle - spread) * headLen;
  const rightX = tip.x - Math.cos(angle + spread) * headLen,
    rightY = tip.y - Math.sin(angle + spread) * headLen;
  const head = `M${leftX.toFixed(1)} ${leftY.toFixed(1)} L${tip.x.toFixed(1)} ${tip.y.toFixed(1)} L${rightX.toFixed(1)} ${rightY.toFixed(1)}`;
  appendDualStroke(head, 2.7, color, animate, "0.96");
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
  for (const box of boxes) {
    const { mark, x, y, w, h } = box;
    const color = /^#[0-9a-f]{6}$/i.test(mark.color) ? mark.color : "#ffe05c";
    const useRoundedBox = w / Math.max(h, 1) > 2.3 || w > 160;
    if (useRoundedBox) {
      sketchRoundedBox(x, y, w, h, color, animate);
    } else {
      sketchOval(
        x + w / 2,
        y + h / 2,
        Math.max(8, w / 2) + 7,
        Math.max(8, h / 2) + 6,
        color,
        animate,
      );
    }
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
      } else {
        pill.style.left = placement.x + "px";
        pill.style.top = placement.y + "px";
        occupied.push(placement);
      }
    }
    if (boxes.length === 1 && mark.badge == null) {
      drawCurvedArrow(box, vw, vh, occupied, overlaps, color, animate);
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
      payload.sequence < last
    )
      return;
    if (payload.sequence === last && !payload.moved) return;
    last = payload.sequence;
    render(payload);
  };
  await window.__TAURI__.event.listen("overlay:marks", ({ payload }) =>
    accept(payload),
  );
  accept(await window.__TAURI__.core.invoke("overlay_ready"));
}
if (window.__TAURI__) subscribe().catch(() => render(null));

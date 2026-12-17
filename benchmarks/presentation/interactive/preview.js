// Render the verified native canvas in logical pixels. CSS zoom scales
// the entire slide including its point sizes. No content becomes markup.
const WIDTH = 1280,
  HEIGHT = 720;

function svgNode(tag, attrs, text) {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
  if (text !== undefined) node.textContent = text;
  return node;
}

function chart({ width, height, labels, values }, palette) {
  const svg = svgNode("svg", {
    width,
    height,
    viewBox: `0 0 ${width} ${height}`,
    role: "img",
    "aria-label": labels.map((label, i) => label + " " + values[i]).join(", "),
  });
  const high = Math.max(0, ...values),
    low = Math.min(0, ...values);
  const y = (v) => 34 + ((high - v) / Math.max(1, high - low)) * (height - 94);
  const zero = y(0);
  const step = (width - 24) / values.length;
  const bar = step / 1.55;
  const number = new Intl.NumberFormat("en-US");
  svg.append(
    svgNode("line", {
      x1: 12,
      x2: width - 12,
      y1: zero,
      y2: zero,
      stroke: "#" + (palette.axis ?? palette.muted),
      "stroke-width": 1.5,
    }),
  );
  for (const [i, value] of values.entries()) {
    const mid = 12 + (i + 0.5) * step;
    const top = y(value);
    svg.append(
      svgNode("rect", {
        x: mid - bar / 2,
        y: Math.min(top, zero),
        width: bar,
        height: Math.abs(top - zero),
        fill: "#" + (i === values.length - 1 ? palette.accent : palette.muted),
      }),
    );
    const label = { x: mid, "text-anchor": "middle", fill: "#" + (palette.chartText ?? palette.dark) };
    svg.append(
      svgNode(
        "text",
        { ...label, y: top + (value < 0 ? 24 : -9), "font-size": (16 * 96) / 72 },
        number.format(value),
      ),
    );
    svg.append(svgNode("text", { ...label, y: height - 12, "font-size": (13 * 96) / 72 }, labels[i]));
  }
  return svg;
}

function slide(page, index, palette) {
  const dark = index === 0 && !page.objects.some((obj) => obj.kind === "chart");
  const ink = dark
    ? { title: palette.light, body: palette.subtitle, caption: palette.bright }
    : { title: palette.dark, body: palette.body, caption: palette.caption };
  const canvas = document.createElement("div");
  canvas.className = "slide";
  canvas.style.background = "#" + (dark ? palette.dark : palette.paper);
  for (const obj of page.objects) {
    const item = document.createElement("div");
    item.dataset.kind = obj.kind;
    item.dataset.id = obj.id;
    Object.assign(item.style, {
      left: obj.x + "px",
      top: obj.y + "px",
      width: obj.width + "px",
      height: obj.height + "px",
    });
    if (obj.kind === "chart") item.append(chart(obj, palette));
    else {
      item.textContent = obj.text;
      item.style.fontSize = obj.points + "pt";
      item.style.fontWeight = obj.kind === "title" ? "bold" : "normal";
      item.style.color = "#" + ink[obj.kind];
    }
    canvas.append(item);
  }
  return canvas;
}

const viewport = new ResizeObserver((entries) => {
  for (const { target, contentRect } of entries) {
    const canvas = target.firstElementChild;
    if (canvas) canvas.style.zoom = Math.min(contentRect.width / WIDTH, contentRect.height / HEIGHT);
  }
});

export function display(container, page, index, palette) {
  const canvas = slide(page, index, palette);
  canvas.style.zoom = Math.min(container.clientWidth / WIDTH, container.clientHeight / HEIGHT);
  container.replaceChildren(canvas);
  viewport.observe(container);
}

export function unmount(container) {
  viewport.unobserve(container);
  container.replaceChildren();
}

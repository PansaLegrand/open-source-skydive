// Refine a visual hint, never a click target. A bounded search prefers a single
// solid, button-shaped region and leaves ambiguous or low-contrast hints alone.
export function alignHint({ data, width, height }, rect) {
  const [l, t, r, b] = rect.map((v, i) =>
    Math.round((v * (i % 2 ? height : width)) / 1000),
  );
  const w = Math.max(8, r - l),
    h = Math.max(8, b - t);
  const left = Math.max(0, l - Math.max(24, w)),
    right = Math.min(width, r + Math.max(24, w));
  const top = Math.max(0, t - Math.max(48, 2 * h)),
    bottom = Math.min(height, b + Math.max(48, 2 * h));
  const cols = right - left,
    rows = bottom - top,
    count = cols * rows;
  if (count > 700000 || count < 64) return rect;
  const seen = new Uint8Array(count),
    queue = new Int32Array(count);
  let found = null;
  for (let i = 0; i < count; i++) {
    if (seen[i]) continue;
    const start =
      4 * ((top + Math.floor(i / cols)) * width + left + (i % cols));
    let end = 1,
      x0 = cols,
      x1 = 0,
      y0 = rows,
      y1 = 0;
    seen[i] = 1;
    queue[0] = i;
    function visit(j) {
      if (seen[j]) return;
      const offset =
        4 * ((top + Math.floor(j / cols)) * width + left + (j % cols));
      if (
        Math.abs(data[start] - data[offset]) +
          Math.abs(data[start + 1] - data[offset + 1]) +
          Math.abs(data[start + 2] - data[offset + 2]) >
        62
      )
        return;
      queue[end++] = j;
      seen[j] = 1;
    }
    for (let k = 0; k < end; k++) {
      const j = queue[k],
        x = j % cols,
        y = Math.floor(j / cols);
      x0 = Math.min(x0, x);
      x1 = Math.max(x1, x);
      y0 = Math.min(y0, y);
      y1 = Math.max(y1, y);
      if (x) visit(j - 1);
      if (x + 1 < cols) visit(j + 1);
      if (y) visit(j - cols);
      if (y + 1 < rows) visit(j + cols);
    }
    const cw = x1 - x0 + 1,
      ch = y1 - y0 + 1;
    if (
      !x0 ||
      !y0 ||
      x1 >= cols - 1 ||
      y1 >= rows - 1 ||
      cw < Math.max(18, w * 0.57) ||
      cw > w * 1.9 ||
      ch < Math.max(12, h * 0.48) ||
      ch > Math.max(h * 3, 64) ||
      end < 0.59 * cw * ch
    )
      continue;
    x0 += left;
    x1 += left;
    y0 += top;
    y1 += top;
    if (
      Math.abs(x0 + x1 - l - r) > 0.72 * cw ||
      Math.abs(y0 + y1 - t - b) > 1.6 * ch
    )
      continue;
    if (found) return rect;
    found = [x0, y0, x1 + 1, y1 + 1].map((v, j) =>
      Math.round((1000 * v) / (j % 2 ? height : width)),
    );
  }
  return found || rect;
}

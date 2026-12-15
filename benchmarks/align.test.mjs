import { test } from "node:test";
import assert from "node:assert/strict";
import { alignHint } from "../apps/desktop/ui/align.js";

function image(rectangles) {
  const width = 1000,
    height = 500,
    data = new Uint8Array(width * height * 4).fill(255);
  for (const [l, t, r, b] of rectangles) {
    for (let y = t; y < b; y++)
      data.fill(48, 4 * (width * y + l), 4 * (width * y + r));
  }
  return { width, height, data };
}
test("shifted estimate snaps to a solid button in a wide screenshot", () => {
  const frame = image([[785, 38, 980, 103]]);
  assert.deepEqual(alignHint(frame, [799, 33, 975, 110]), [785, 76, 980, 206]);
});
test("without a solid candidate the estimate is unchanged", () => {
  const rect = [800, 40, 950, 120];
  assert.deepEqual(alignHint(image([]), rect), rect);
});
test("two plausible buttons do not move the mark", () => {
  const rect = [400, 80, 580, 160];
  assert.deepEqual(
    alignHint(
      image([
        [390, 18, 590, 56],
        [390, 62, 590, 100],
      ]),
      rect,
    ),
    rect,
  );
});

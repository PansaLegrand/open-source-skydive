// Require exact receipts from the loopback lane. Neither the interactive
// paid session nor Keynote output can satisfy the offline gate.
export const sequence = [
  "pause verified 2",
  "art-direction verified 3",
  "enlarge verified 4",
  "refine verified 5",
  "stop-before-edit verified 5",
  "rewrite verified 6",
  "move verified 7",
  "undo verified 8",
  "style verified 9",
  "continue verified 12",
  "return verified 13",
  "decline-send verified 13",
];
export function assessPresentation(output, head, panel) {
  const lines = output.split(/\r?\n/).filter(Boolean);
  let r;
  try {
    r = JSON.parse(lines.pop());
  } catch {
    return { ok: false };
  }
  if (
    !head ||
    r?.head !== head ||
    r.complete !== true ||
    r.live !== false ||
    r.synthetic !== true ||
    r.keynote !== false ||
    r.native !== undefined ||
    r.panel !== panel ||
    r.interactive !== false ||
    r.model !== "loopback" ||
    r.metered !== 0 ||
    r.tokens !== null ||
    r.controls !== 17 ||
    r.pages !== 5 ||
    r.steps !== (panel ? 5 : sequence.length) ||
    r.calls !== r.steps ||
    r.revision !== (panel ? 8 : 13) ||
    typeof r.file !== "string" ||
    !/^local-results\/presentation\/deck-[a-zA-Z0-9]+\/Review\.pptx$/.test(
      r.file.replaceAll("\\", "/"),
    ) ||
    !lines.shift()?.startsWith("Presentation trial · ")
  )
    return { ok: false };
  const expected = panel ? [] : [...sequence, "Verified editable presentation · " + r.file];
  if (lines.length !== expected.length || lines.some((line, i) => line !== expected[i]))
    return { ok: false };
  return {
    ok: true,
    passed: r.steps,
    controls: r.controls,
    pages: r.pages,
    cases: panel
      ? ["interrupt", "enlarge", "refine", "restyle", "continue"]
      : sequence.map((v) => v.split(" ")[0]),
  };
}

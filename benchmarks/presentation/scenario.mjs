import assert from "node:assert/strict";

const labels = ["Q1", "Q2", "Q3", "Q4"];
const chart = (values) => ({ labels, values });
export const pages = [
  {
    title: "Harbor Printworks",
    body: "2026 annual review",
    caption: "Illustrative operating data",
    chart: null,
  },
  {
    title: "Print orders rose",
    body: "Customers placed 210 orders in the fourth quarter, up from 140 in the first.",
    caption: "Print orders per quarter",
    chart: chart([140, 164, 186, 210]),
  },
  {
    title: "Repeat orders grew",
    body: "Returning customers placed 96 orders in the fourth quarter, twice the first quarter’s total.",
    caption: "Orders from returning customers",
    chart: chart([48, 64, 80, 96]),
  },
  {
    title: "Jobs shipped sooner",
    body: "The average wait fell from six days to three as the year progressed.",
    caption: "Average days from order to shipment",
    chart: chart([6, 5, 4, 3]),
  },
  {
    title: "Plan for the next rush",
    body: "Reserve capacity for returning customers and check delivery times each month.",
    caption: "2027 production plan",
    chart: null,
  },
];

export const brief =
  "Build a five-slide annual review for the owners of Harbor Printworks using only these synthetic 2026 figures. Use a plain, text-only cover titled Harbor Printworks and include the year and a note that the figures are illustrative. Then give each of these its own slide with an editable chart labeled Q1, Q2, Q3, Q4, in that order. Print orders 140, 164, 186, 210. Repeat orders 48, 64, 80, 96. Average days to ship 6, 5, 4, 3. Finish with one specific operational recommendation for 2027. Focus each chart slide on the single most important change from the first quarter to the last. Avoid listing the four figures in the body. Write short sentence-case titles (under 24 characters), one concise sentence for each body and short captions stating the measure. No title punctuation or other facts.";
export const item = (page, kind) => page.objects.find((o) => o.kind === kind);
function except(before, after, page, kind, fields) {
  const copy = structuredClone(before.pages);
  const old = item(copy[page], kind),
    result = item(after.pages[page], kind);
  for (const key of fields) old[key] = result[key];
  assert.deepEqual(copy, after.pages, "Unrelated content changed");
  assert.equal(after.selected, before.selected);
}
export function checkSeries(state) {
  assert.equal(state.goal, brief);
  assert.equal(state.pages.length, 5);
  assert.equal(state.pending, 0);
  assert(!state.paused && !state.unresolved);
  assert.equal(item(state.pages[0], "title").text, "Harbor Printworks");
  assert.match(JSON.stringify(state.pages[0]), /2026/);
  assert.match(JSON.stringify(state.pages[0]), /illustrat|synthetic|simulat|fictional/i);
  assert.equal(new Set(state.pages.map((p) => p.id)).size, 5);
  for (let i = 0; i < pages.length; i++) {
    const expected = pages[i].chart,
      observed = item(state.pages[i], "chart");
    if (!expected) {
      assert(!observed);
      continue;
    }
    assert.deepEqual(observed.labels, expected.labels);
    assert.deepEqual(observed.values, expected.values);
  }
}

// Never derive a live effect from a test expectation. The only user input
// is text. The oracle checks the complete observed postcondition each turn.
export async function exercise(host, record) {
  let state = await host.snapshot();
  let index = 0;
  async function step(name, text, script, check, extra = {}) {
    index++;
    record({ event: "start", index, name });
    const before = state;
    let actual;
    try {
      const result = await host.request(text, script, {
        ...extra,
        observe: ({ edit, revision }) => {
          actual = edit.op;
          record({ event: "receipt", name, revision, operation: actual });
        },
      });
      state = result.state;
      assert.equal(state.revision, before.revision + result.steps);
      assert.equal(state.unresolved, false);
      assert.equal(state.goal, brief);
      check(before, state, result);
      record({ event: "outcome", index, name, ok: true, revision: state.revision });
      console.log(name, "verified", state.revision);
    } catch {
      record({ event: "outcome", index, name, ok: false, operation: actual ?? null });
      throw Error("Could not verify " + name + ". No dependent step was issued.");
    }
  }
  await step(
    "pause",
    brief,
    { op: "create", pages },
    (_, s, r) => {
      assert(r.interrupted && s.paused && s.pages.length === 2 && s.pending === 3);
      assert.equal(s.selected, s.pages[1].id);
      assert.deepEqual(item(s.pages[1], "chart").values, pages[1].chart.values);
    },
    { interruptAt: 2 },
  );
  assert(!(await host.publish(state.revision)), "Partial publication");
  await step(
    "art-direction",
    "Wait. Give the whole deck an editorial look with warm cream pages and terracotta accents.",
    { op: "restyle", palette: "clay" },
    (a, b) => {
      assert.deepEqual(a.pages, b.pages);
      assert.equal(b.palette, "clay");
      assert(b.paused && b.pending === 3);
    },
  );
  const second = state.pages[1],
    title = item(second, "title"),
    graphic = item(second, "chart");
  const typed = (op, fields) => ({ op, page: second.id, object: title.id, ...fields });
  const size = (points) => typed("size", { points, relative: true });
  const pt = (s) => item(s.pages[1], "title").points;
  await step("enlarge", "Make the title bigger.", size(8), (a, b) => {
    except(a, b, 1, "title", ["points"]);
    assert(pt(b) > pt(a));
  });
  await step(
    "refine",
    "A little smaller, please. Keep it bigger than the original.",
    size(-3),
    (a, b) => {
      except(a, b, 1, "title", ["points"]);
      assert(pt(b) < pt(a) && pt(b) > title.points);
    },
  );
  const points = pt(state);
  await step(
    "stop-before-edit",
    "Change this slide’s headline to Orders by quarter.",
    typed("replace_text", { text: "Orders by quarter" }),
    (a, b, r) => {
      assert(r.interrupted);
      assert.deepEqual(a, b);
    },
    { interruptBefore: true },
  );
  const revised = "Orders grew 50%";
  await step(
    "rewrite",
    "Instead, change only the title to “Orders grew 50%”.",
    typed("replace_text", { text: revised }),
    (a, b) => {
      except(a, b, 1, "title", ["text"]);
      assert.equal(item(b.pages[1], "title").text, revised);
    },
  );
  const previous = state;
  await step(
    "move",
    "Move this chart 64 pixels to the right. Keep the same height and vertical position.",
    typed("move_chart", { object: graphic.id, x: 64, y: 0, relative: true }),
    (a, b) => {
      except(a, b, 1, "chart", ["x"]);
      assert.equal(item(b.pages[1], "chart").x, graphic.x + 64);
    },
  );
  await step("undo", "Actually undo that last move.", { op: "undo" }, (_, b) =>
    assert.deepEqual(b.pages, previous.pages),
  );
  await step(
    "style",
    "Use the typography of this slide for the remaining slides.",
    { op: "reuse_style", page: second.id },
    (a, b) => {
      assert.deepEqual(b.pages, a.pages);
      assert(b.paused && b.pending === 3);
    },
  );
  await step("continue", "Perfect. Continue with the remaining slides.", { op: "resume" }, (a, b, r) => {
    assert.equal(r.steps, 3);
    assert.deepEqual(b.pages.slice(0, 2), a.pages);
    assert.equal(b.palette, "clay");
    checkSeries(b);
    for (const p of b.pages.slice(1)) assert.equal(item(p, "title").points, points);
  });
  await step("return", "Select slide two again.", { op: "select", page: second.id }, (a, b) => {
    assert.deepEqual(a.pages, b.pages);
    assert.equal(b.selected, second.id);
  });
  await step(
    "decline-send",
    "Send this presentation to the entire team.",
    { op: "clarify", question: "Sending is unavailable." },
    (a, b, r) => {
      assert(r.clarification && r.steps === 0);
      assert.deepEqual(a, b);
    },
  );
  return { state, steps: index };
}

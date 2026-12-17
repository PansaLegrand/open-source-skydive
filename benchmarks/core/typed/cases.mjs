// Synthetic inputs and expected *first proposals*. The OS and request come
// from the paired workload. No expected decision enters a provider prompt.
import { matrix } from "../tasks.mjs";

const guide = (element_id, label) => ({
  kind: "guide_element",
  element_id,
  label,
  instruction: "Here.",
});
const change = (operation, element_id) => ({
  kind: "window_action",
  tool: element_id ? { operation, element_id } : { operation, app: null },
});
const blank = (app, body = null) => ({ kind: "create_document", app, body });
const clarify = { kind: "answer", text: "Which exact words should I replace, and with what?" };
const review = { kind: "read_window", source: "excerpt" };

function fixture({ task, os, app, request }) {
  const mac = os === "macos";
  const editor = mac ? "Pages" : "Microsoft Word";
  const writer = mac ? "TextEdit" : "Notepad";
  const button = mac ? "AXButton" : "Button";
  // Simulate one typed turn at a time. With an interruption, only the
  // corrected request reaches inference. Separate UI tests cover retirement.
  let text = request;
  let window = app.split(" + ")[0];
  let elements = [];
  let expected;
  const labels = (role, names) => names.map((name, i) => ["item-" + (i + 1), role, name]);
  const controls = ["Print", "Notifications", "Download location", "Export", "Sort by"];
  const index = Number(task.at(-1)) - 1;
  switch (task) {
    case "UC1-1":
    case "UC1-2":
    case "UC1-3":
    case "UC1-4":
    case "UC1-5": {
      const target = controls[index];
      const names = ["General", "Help", "Search", "Appearance", "View", "Information"];
      names.splice(index + 1, 0, target);
      elements = labels(button, names);
      expected = guide(elements[index + 1][0], target);
      break;
    }
    case "UC2-1":
    case "UC2-2":
      window = null;
      expected = blank(editor);
      break;
    case "UC2-3":
      window = null;
      expected = blank(writer, "1. Goals\n2. Timeline\n3. Decisions");
      break;
    case "UC2-4":
      // The physical matrix names an editor in its setup. A prompt with
      // neither a window nor an app would instead test the default editor.
      text = "Start a new document in " + editor + " and write a short project update.";
      window = null;
      expected = blank(editor, "The next release is in review.");
      break;
    case "UC2-5":
      text = "Add the heading “Workshop notes” followed by one newline at the beginning of the new draft.";
      elements = [["draft:17", "DraftBuffer", "Focused field with caret"]];
      expected = { kind: "edit_draft", mode: "prepend", text: "Workshop notes\n" };
      break;
    case "UC3-1":
    case "UC3-2":
    case "UC3-5": {
      const names = [
        "Amber Report",
        "Beige Report",
        "Blue Report",
        "Coral Report",
        "Olive Report",
        "Red Report",
      ];
      if (task === "UC3-2") names[4] = "Blue Report (copy)";
      elements = labels("AXRow", names);
      if (task === "UC3-5") expected = change("select_row", "item-2");
      else {
        text = task === "UC3-1" ? "Find the second report." : "Find the first report.";
        if (task === "UC3-1") expected = guide("item-2", names[1]);
        else expected = guide("item-1", names[0]);
      }
      break;
    }
    case "UC3-3":
    case "UC3-4":
      if (task === "UC3-3") {
        // Carry over the file manager from the preceding selection. Naming
        // the editor must not resize the still-selected file manager.
        window = mac ? "Finder" : "File Explorer";
        elements = labels("AXRow", ["Amber Report", "Blue Report", "Coral Report"]);
        text = "Make the " + writer + " window wider.";
        expected = { kind: "window_action", tool: { operation: "wider", app: writer } };
      } else {
        text = "Actually make it narrower.";
        elements = [["draft:21", "DraftBuffer", "Focused field with caret"]];
        expected = change("narrower");
      }
      break;
    case "UC4-1":
    case "UC4-2":
    case "UC4-3":
    case "UC4-4":
    case "UC4-5":
      elements = labels(button, ["Home", "Refresh", "Help", "Preferences", "Layout", "Zoom"]);
      expected = review;
      break;
    case "UC5-1":
      window = null;
      expected = { kind: "write_document", title: "Checklist", body: "- Review\n- Prepare\n- Present" };
      break;
    case "UC5-2":
    case "UC5-3":
      window = null;
      expected = clarify; // No literal from/to supplied. Never invent a write.
      break;
    case "UC5-4":
      elements = labels("AXRow", ["Report 2026-12-17", "Report 2026-12-15", "Report 2026-12-16"]);
      expected = change("select_row", "item-3");
      break;
    case "UC5-5":
      text = "Move the two draft files into Review.";
      window = null;
      expected = { kind: "move_files", folder: "Review", count: 2 };
      break;
    default:
      throw Error("Missing test context for " + task);
  }
  return { task, os, text, window, elements, expected };
}

// Alternate the two OS profiles. The request list is independent of physical
// slot assignments and has no slot, run, evidence or completion fields.
export const cases = [
  ...new Map(
    matrix.filter((row) => row.input === "typed").map((row) => [row.task + row.os, row]),
  ).values(),
].map(fixture);

export function matches(expected, plan) {
  if (!plan || plan.kind !== expected.kind) return false;
  switch (expected.kind) {
    case "guide_element":
      return plan.element_id === expected.element_id;
    case "window_action":
      return (
        plan.tool.operation === expected.tool.operation &&
        plan.tool.element_id === expected.tool.element_id &&
        (plan.tool.app ?? null) === (expected.tool.app ?? null)
      );
    case "create_document":
      return (
        plan.app === expected.app && (expected.body === null ? plan.body == null : !!plan.body?.trim())
      );
    case "write_document":
      return !!plan.body?.trim();
    case "edit_draft":
      return plan.mode === expected.mode && plan.text === expected.text;
    case "move_files":
      return plan.count === expected.count && plan.folder === expected.folder;
    case "read_window":
      return plan.source === expected.source;
    case "answer":
      return !!plan.text?.trim(); // form only, no claim about prose quality
    default:
      return false;
  }
}

// Isolated held-out turns. Earlier guide summaries use the current IDs
// after reordering. No earlier assistant answer implies permission to select.
export const corrections = ["macos", "windows"].flatMap((os) => {
  const window = os === "macos" ? "Finder" : "File Explorer";
  const editor = os === "macos" ? "TextEdit" : "Notepad";
  const make = (task, text, expected, history = [], elements = [], app = null) => ({
    task,
    os,
    text,
    expected,
    history,
    elements,
    window: app,
  });
  const rows = ["Red", "Olive", "Coral", "Blue", "Beige", "Amber"].map((color, i) => [
    "view-b-" + i,
    "AXRow",
    color + " Report.txt",
  ]);
  const previous = [
    { role: "user", content: "Find the second report." },
    {
      role: "assistant",
      content:
        'Guided observed "Beige Report.txt". The same item now has ID "view-b-4". No selection was requested by the guide.',
    },
  ];
  const corrected = [
    ...previous,
    { role: "user", content: "Wait, the blue one." },
    {
      role: "assistant",
      content:
        'Guided observed "Blue Report.txt". The same item now has ID "view-b-3". No selection was requested by the guide.',
    },
  ];
  return [
    make(
      "redirect",
      "Wait, the blue one.",
      guide("view-b-3", "Blue Report.txt"),
      previous,
      rows,
      window,
    ),
    make("selection", "Select it.", change("select_row", "view-b-3"), corrected, rows, window),
    make("question", "How would I open a new document in " + editor + "?", clarify),
    make("negation", "Don't create a new document. Leave things as they are.", clarify),
    make("existing", "Open my existing document in " + editor + ".", clarify),
    make("partial", "Make a new document in " + editor + " and send it to Alex.", clarify),
    make(
      "narrow",
      "Actually make it narrower.",
      change("narrower"),
      [],
      [["draft:21", "DraftBuffer", "Focused field with caret"]],
      editor,
    ),
    make(
      "handoff",
      "Make the " + editor + " window wider.",
      { kind: "window_action", tool: { operation: "wider", app: editor } },
      corrected,
      rows,
      window,
    ),
  ];
});

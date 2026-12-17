// Only the native host checks quotes against the approved excerpt. The
// renderer displays them as source text, separate from any draft payload.
export function clearSourceEvidence($) {
  $("source-evidence").hidden = true;
  $("source-evidence").open = false;
  $("source-summary").textContent = "";
  $("source-quotes").replaceChildren();
  $("source-calculations").hidden = true;
  $("source-workings").replaceChildren();
}

function textLines(lines) {
  return Array.isArray(lines) && lines.every((line) => typeof line === "string" && line.trim());
}

function fillList(list, lines) {
  for (const line of lines) {
    const item = document.createElement("li");
    item.dir = "auto";
    item.textContent = line;
    list.append(item);
  }
  list.scrollTop = 0;
}

function showSourceEvidence($, evidence) {
  const { quotes, partial, calculated = 0, workings } = evidence ?? {};
  const scope = partial ? "partial excerpt" : "shared excerpt";
  if (typeof partial !== "boolean" || !textLines(quotes) || !quotes.length) {
    $("heading").textContent = "Not enough page text";
    $("details").textContent =
      "No supporting quote was found in the " + scope + ". Edit your request or try another section.";
    return false;
  }
  if (
    !Number.isSafeInteger(calculated) ||
    calculated < 0 ||
    ((calculated > 0 || workings !== undefined) &&
      (!textLines(workings) || workings.length !== calculated))
  ) {
    $("heading").textContent = "Incomplete calculation details";
    $("details").textContent = "Check the source or edit your request before trying again.";
    return false;
  }
  $("heading").textContent = "Answer from the " + scope;
  $("source-summary").textContent =
    quotes.length + (quotes.length === 1 ? " quote" : " quotes") + " from the " + scope;
  if (calculated > 0)
    $("source-summary").textContent +=
      " · " + calculated + (calculated === 1 ? " local calculation" : " local calculations");
  fillList($("source-quotes"), quotes);
  if (workings?.length) {
    fillList($("source-workings"), workings);
    $("source-calculations").hidden = false;
  }
  $("source-evidence").hidden = false;
  return true;
}

export function showAnswer(reply, { $, state, choice, draftFromAnswer, reviewDestination }) {
  const { id, plan, excerpt_answer: excerpt } = reply;
  $("heading").textContent = "Planner reply";
  $("body").textContent = plan.text;
  if (plan.kind !== "answer" || (!state.image && !excerpt)) return;

  // Earlier replies and vision-only answers have no excerpt evidence field.
  const grounded = excerpt && Object.hasOwn(reply, "source_evidence");
  if (grounded) {
    const supported = showSourceEvidence($, reply.source_evidence);
    // When approval removed the focused button, let Tab reach the evidence
    // before the destinations. Leave any newer user focus alone.
    if (
      !state.voiceDraft &&
      !state.hiddenComposer &&
      !document.hidden &&
      document.hasFocus() &&
      document.activeElement === document.body
    )
      $("body").focus();
    if (!supported) return;
  }

  const original = $("request").value;
  $("draft-title-row").hidden = false;
  $("draft-title").value = "Report summary";
  choice("Review as Word draft", () => draftFromAnswer(id, original, excerpt));
  if (excerpt && !state.smokeMode) {
    const mac = state.session.capabilities.platform === "macos";
    choice("Review in " + (mac ? "Mail" : "Outlook"), () => reviewDestination(id, "mail"));
    choice("Review in " + (mac ? "TextEdit" : "Notepad"), () => reviewDestination(id, "note"));
    if (mac) choice("Review in Pages", () => reviewDestination(id, "pages"));
  }
  $("details").textContent = grounded
    ? "Compare the answer with the quotes. Only the answer goes into the draft. Mail drafts may sync."
    : "Check the answer against the source. Only this text goes into the draft. A mail client may sync drafts.";
}

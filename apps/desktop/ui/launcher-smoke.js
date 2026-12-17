// Imported only after the native host confirms its effects-disabled smoke mode.
let replay = null;

export function simulatingRequest() {
  return !!replay?.snapshot;
}

export function invokeSmoke(nativeInvoke, command, args) {
  if (replay) {
    if ((command === "propose" && !replay.documents && replay.snapshot) || command === "start_live")
      replay.outbound++;
    if (command === "apply_proposal" || command === "start_assist") replay.actions.push(command);
    // Isolated smoke fixtures never access a picker, provider or real app.
    // Fail closed on any unexpected routing, focus or effect request.
    if (replay.snapshot && command !== "expand_launcher") {
      if (command === "session_status") return Promise.resolve(replay.snapshot);
      if (command === "apply_proposal" && args.id === replay.snapshot.turn_id)
        return Promise.resolve("Simulated launch.");
      if (command === "start_assist" && args.expectedTurn === replay.snapshot.turn_id)
        return Promise.reject("Simulated cancellation before dispatch.");
      if (
        replay.documents &&
        ["propose", "prepare_document_copy", "save_document_copy", "emergency_stop"].includes(command)
      )
        return replay.documents(command, args);
      if (command === "propose" && replay.answer) {
        replay.shared = args;
        const id = replay.snapshot.turn_id + 1;
        replay.snapshot = { ...replay.snapshot, turn_id: id, listening: false, speech_card: null };
        return Promise.resolve({ id, plan: replay.answer, marks: [], ...replay.replyFields });
      }
      replay.unexpected.push(command);
      return Promise.reject("Unexpected IPC during speech replay.");
    }
  }
  return nativeInvoke(command, args);
}

export async function runLauncherSmoke(
  { state, $, invoke, stopAll, hasVoice, renderStatus, controls },
  { submit, showComposer, voice, review, assist, livePanel, cards },
) {
  const { speechUpdate, voiceEngine, acceptsSpeech, validSpeechReply } = voice;
  const { cleanReview } = review;
  const { showPermission, showProposal, showContinuation, applyLaunch } = cards;
  const { assistView, sampleSetup } = assist;
  const { prepareLive, endLive } = livePanel;

  async function smokeDocumentReviews() {
    const initial = state.session;
    const wasHidden = state.hiddenComposer;
    const blank = "Create a blank Word document";
    const edit = "Replace “Draft” with “Final” in my presentation";
    const write = "Create a document titled Meeting Notes with text Review the July metrics.";
    const calls = [];
    let stopCount = 0;
    let failSave = false;
    let supersede = false;
    let kind = "pptx";
    const route = (request) => ({
      id: replay.snapshot.turn_id + 1,
      kind: "document",
      from: request === edit ? "Draft" : "",
      to: request === edit ? "Final" : request === write ? "Review the July metrics." : "",
      title: request === write ? "Meeting Notes" : null,
    });
    replay = {
      actions: [],
      outbound: 0,
      unexpected: [],
      snapshot: { ...initial, planner_connected: true, listening: false, speech_card: null },
      async documents(command, args) {
        const snapshot = replay.snapshot;
        if (command === "propose") {
          const result = route(args.task);
          replay.snapshot = { ...snapshot, turn_id: result.id };
          const plan = result.from
            ? { kind: "edit_document_copy", from: result.from, to: result.to }
            : { kind: "write_document", title: result.title, body: result.to };
          return { id: result.id, plan, marks: [] };
        }
        if (command === "emergency_stop") {
          ++stopCount;
          replay.snapshot = {
            ...snapshot,
            turn_id: snapshot.turn_id + 1,
            listening: false,
            speech_card: null,
          };
          return replay.snapshot;
        }
        if (Object.keys(args).join() !== "id" || args.id !== snapshot.turn_id)
          replay.unexpected.push("unbound picker request");
        calls.push(command);
        replay.snapshot = {
          ...snapshot,
          listening: false,
          speech_card: null,
          turn_id: snapshot.turn_id + Number(supersede),
        };
        if (command === "prepare_document_copy")
          return { kind, name: "Quarter <One>." + kind, count: 3, affected: 2 };
        if (failSave) throw "Save cancelled.";
        if (snapshot.authorizedTitle) return snapshot.authorizedTitle + ".docx";
        return kind === "pptx" ? "Quarter <One>-edited.pptx" : "Untitled.docx";
      },
    };
    state.hiddenComposer = false;
    const primary = () => $("actions").firstElementChild;
    $("request").value = edit;
    await submit();
    const choose = primary();
    if (
      calls.length ||
      choose?.textContent !== "Choose file…" ||
      !$("context").hidden ||
      !$("heading").textContent.includes("saved file") ||
      !$("details").textContent.includes("Unsaved edits") ||
      !$("details").textContent.includes("open document") ||
      $("file-help").open
    )
      throw Error("The saved-copy review skipped consent or implied it edits an open window.");
    await Promise.all([choose.onclick(), choose.onclick()]);
    await choose.onclick();
    const save = primary();
    if (
      calls.join() !== "prepare_document_copy" ||
      save?.textContent !== "Save a copy…" ||
      !["Quarter <One>.pptx", "Draft", "Final", "3 matches on 2 slides"].every((text) =>
        $("body").textContent.includes(text),
      )
    )
      throw Error("The presentation preview lost its filename or replacement details.");
    await Promise.all([save.onclick(), save.onclick()]);
    if (
      calls.join() !== "prepare_document_copy,save_document_copy" ||
      $("request").value !== edit ||
      $("result").textContent !== "Saved “Quarter <One>-edited.pptx”."
    )
      throw Error("Copy save was not single-use or lost the original request.");

    kind = "docx";
    await submit();
    await primary().onclick();
    if (!$("body").textContent.includes("3 matches in the document body"))
      throw Error("Word document preview reported the wrong scope.");
    const discarded = primary();
    await $("actions").lastElementChild.onclick();
    await discarded.onclick();
    if (stopCount !== 1 || calls.length !== 3 || $("request").value !== edit)
      throw Error("Cancelled document review was not retired.");

    supersede = true;
    await submit();
    await primary().onclick();
    if (!$("review").hidden || calls.length !== 4)
      throw Error("A superseded file selection offered a save.");
    supersede = false;
    $("request").value = blank;
    await submit();
    if (
      primary()?.textContent !== "Save blank .docx…" ||
      calls.length !== 4 ||
      !$("body").textContent.includes("folder") ||
      !$("body").textContent.includes("Untitled.docx")
    )
      throw Error("A blank Word document must need one explicit save choice.");
    await primary().onclick();
    if (
      calls.length !== 5 ||
      calls.at(-1) !== "save_document_copy" ||
      $("request").value !== blank ||
      !$("result").textContent.includes("Untitled.docx")
    )
      throw Error("A blank document unexpectedly needed an input file.");

    const spoken = route(write);
    replay.snapshot = {
      ...replay.snapshot,
      turn_id: spoken.id,
      listening: true,
      voice_engine: "Whisper Base",
      speech_card: { turn: spoken.id, text: write, route: { kind:"ask" } },
    };
    state.hiddenComposer = true;
    await speechUpdate({ payload: { phase: "resolved", turn: spoken.id } });
    if (!state.hiddenComposer || calls.length !== 5)
      throw Error("A spoken file request opened a picker or took focus.");
    $("request").blur();
    await showComposer("type");
    if (!hasVoice() || primary()?.textContent === "Save document…")
      throw Error("Speech alone offered a document action.");
    replay.snapshot = { ...replay.snapshot, listening:false, speech_card:null, authorizedTitle:spoken.title };
    state.session = replay.snapshot;
    // Only a completed planner proposal, never the transcript, can offer a file operation.
    await showProposal({id:spoken.id,plan:{kind:"write_document",title:spoken.title,body:spoken.to},marks:[]},write);
    if (
      document.activeElement === $("request") ||
      $("heard").hidden ||
      $("transcript").textContent !== write ||
      primary()?.textContent !== "Save document…" ||
      hasVoice() ||
      $("body").textContent !== "Meeting Notes\nReview the July metrics." ||
      !$("details").textContent.includes("Meeting Notes.docx")
    )
      throw Error("The spoken document was not available for exact review.");
    await primary().onclick();
    if (
      calls.length !== 6 ||
      hasVoice() ||
      !$("result").textContent.includes("Meeting Notes.docx") ||
      $("request").value !== write
    )
      throw Error("A reviewed voice document did not use a single folder picker.");

    const cancelled = route(blank);
    replay.snapshot = {
      ...replay.snapshot,
      turn_id: cancelled.id,
      listening: true,
      speech_card: { turn: cancelled.id, text: blank, route: { kind:"ask" } },
    };
    await speechUpdate({ payload: { phase: "resolved", turn: cancelled.id } });
    replay.snapshot = { ...replay.snapshot, listening:false, speech_card:null, authorizedTitle:null };
    state.session = replay.snapshot;
    await showProposal({id:cancelled.id,plan:{kind:"write_document",title:null,body:""},marks:[]},blank);
    failSave = true;
    await primary().onclick();
    await submit(true);
    if (
      calls.length !== 7 ||
      calls.at(-1) !== "save_document_copy" ||
      hasVoice() ||
      $("request").value !== blank ||
      replay.outbound ||
      replay.actions.length ||
      replay.unexpected.length
    )
      throw Error("A failed voice save lost its draft, mic state or privacy boundary.");
    replay = null;
    state.session = initial;
    state.hiddenComposer = wasHidden;
    voice.resetReplay();
    state.voiceDraft = "";
    cleanReview();
    renderStatus();
    controls();
  }

  const rejected = await invoke("start_assist", {
    shortcut: "wider",
    expectedTurn: state.session.turn_id,
  }).then(
    () => false,
    () => true,
  );
  if (!rejected) throw Error("Assist must never start in smoke mode.");
  if (
    await invoke("try_sample", { expectedTurn: state.session.turn_id }).then(
      () => true,
      () => false,
    )
  )
    throw Error("Smoke must never launch the companion.");
  if (
    $("undo-resize").dataset.do !== "undo_resize" ||
    $("undo-change").dataset.do !== "undo" ||
    typeof $("undo-resize").onclick !== "function" ||
    typeof $("undo-change").onclick !== "function"
  )
    throw Error("Undo commands must match their labels.");
  sampleSetup({ accessibility: true, global_stop: false });
  if (
    $("sample-setup").hidden ||
    !$("grant-accessibility").disabled ||
    $("grant-input").disabled ||
    !$("sample").hidden
  )
    throw Error("Sample access setup did not isolate the missing permission.");
  sampleSetup(null);
  renderStatus();
  assistView(false);
  if (state.live.active || state.live.configured) throw Error("Smoke must never start with live settings.");
  await prepareLive();
  if (state.livePhase !== "review" || !$("live-confirm").hidden || !$("submit").disabled)
    throw Error("Live setup was not isolated on a clean start.");
  await endLive();
  if (state.livePhase !== "idle" || !$("live-panel").hidden || $("submit").disabled)
    throw Error("Live setup did not release the controls.");
  // The real bridge must reject the wrong surface before the practice
  // editor can start. This command allocates no inputs or OS resources.
  if (
    !(await invoke("next_step").then(
      () => false,
      () => true,
    ))
  ) {
    throw Error("Launcher could access the isolated practice controller.");
  }
  // Replay the optional review setting, including hidden and stale grants.
  if ($("review-speech").checked) throw Error("Fresh voice requests should default to the agent.");
  $("review-speech").checked = true;
  const initial = state.session;
  const wasHidden = state.hiddenComposer;
  const hadSymbol = state.hasSymbol;
  state.hiddenComposer = state.hasSymbol = true;
  for (const [platform, engine] of [
    ["windows", null],
    ["windows", "Whisper Base"],
    ["macos", "Whisper Base"],
    ["macos", "Apple Speech"],
  ]) {
    state.session = {
      ...initial,
      voice_engine: engine,
      capabilities: { ...initial.capabilities, platform },
    };
    controls();
    if (
      $("mic").hidden !== !engine ||
      $("mic").disabled !== !engine ||
      $("live").hidden !== (platform !== "macos") ||
      (engine &&
        (!$("mic").title.includes(engine) || !$("mic").getAttribute("aria-label").includes(engine))) ||
      (!engine && !$("voice-help").textContent.includes("ggml-base.bin"))
    )
      throw Error("Local speech engines and hosted voice must have separate availability.");
  }
  let turn = state.session.turn_id + 1;
  replay = {
    actions: [],
    outbound: 0,
    unexpected: [],
    snapshot: {
      ...state.session,
      turn_id: turn,
      planner_connected: true,
      model: "Test planner",
      listening: true,
      speech_card: null,
    },
  };
  const speech = (phase, text = "") => speechUpdate({ payload: { phase, turn, text } });
  const card = (text, route) => {
    ++turn;
    replay.snapshot = {
      ...replay.snapshot,
      turn_id: turn,
      listening: true,
      speech_card: { turn, text, route },
    };
  };
  await speech("listening", "Listening on this device · en-GB");
  if (!$("result").textContent.includes("en-GB") || !$("mode").textContent.includes("Apple Speech"))
    throw Error("The on-device speech engine or locale was lost.");
  card("Where is the menu?", { kind: "ask" });
  await speech("resolved");
  const oldShare = $("actions").firstElementChild;
  const interim = async (words) => {
    replay.snapshot = { ...replay.snapshot, speech_partial: words };
    await speech("partial", words);
  };
  const noInterim = () => $("interim").hidden && !$("interim-text").textContent;
  replay.snapshot = { ...replay.snapshot, turn_id: ++turn, speech_card: null };
  const phrase = "Find the second <report>";
  await interim(phrase);
  if (!state.hiddenComposer || !noInterim() || !$("review").hidden || state.voiceDraft)
    throw Error("Interim words opened the composer or retained an old review.");
  const focus = document.activeElement;
  await showComposer("type");
  if (
    $("interim").hidden ||
    $("interim-text").textContent !== phrase ||
    $("interim-text").childElementCount ||
    $("request").value ||
    document.activeElement !== focus ||
    $("stop").hidden ||
    $("stop").disabled ||
    !$("submit").disabled
  )
    throw Error("A reopened voice preview was lost, actionable or took focus.");
  await oldShare.onclick();
  await $("command").onsubmit({ preventDefault() {} });
  await submit(true);
  await interim("Wait, the blue one");
  await speech("partial", phrase);
  if (
    $("interim-text").textContent !== "Wait, the blue one" ||
    !$("review").hidden ||
    $("request").value ||
    replay.actions.length ||
    replay.outbound ||
    replay.unexpected.length
  )
    throw Error("A stale partial, click or Enter replaced or submitted interim speech.");
  replay.snapshot = { ...replay.snapshot, turn_id: ++turn, speech_partial: null };
  await speech("onset");
  if (!noInterim()) throw Error("New speech retained an earlier partial.");
  await interim("wider");
  replay.snapshot = { ...replay.snapshot, speech_partial: null };
  await speech("listening", "Please repeat.");
  await speech("final", "wider");
  if (
    !noInterim() ||
    state.voiceDraft ||
    $("request").value ||
    $("result").textContent !== "Please repeat."
  )
    throw Error("A discarded utterance resurfaced as a final request.");
  replay.snapshot = { ...replay.snapshot, turn_id: ++turn };
  await interim("open Calendar");
  replay.documents = async (command) => {
    if (command !== "emergency_stop") throw Error("Unexpected file or routing operation.");
    replay.snapshot = { ...replay.snapshot, turn_id: ++turn, listening: false, speech_partial: null };
    return replay.snapshot;
  };
  await $("stop").onclick();
  if (hasVoice() || !noInterim() || $("request").value || replay.outbound || replay.unexpected.length)
    throw Error("Stop left interim speech or authorized another operation.");
  delete replay.documents;
  state.hiddenComposer = true;
  replay.snapshot = {
    ...replay.snapshot,
    turn_id: ++turn,
    listening: true,
    voice_engine: "Whisper Base",
    capabilities: { ...state.session.capabilities, platform: "windows" },
  };
  const previous = $("request").value;
  await speech("transcribing", "Transcribing on this device…");
  if (
    $("request").value !== previous ||
    $("result").textContent !== "Transcribing on this device…" ||
    !$("mode").textContent.includes("Whisper Base") ||
    !state.hiddenComposer ||
    replay.unexpected.length
  )
    throw Error("Whisper progress changed the request or triggered an operation.");
  await speech("final", "open Pages");
  for (const phase of ["partial", "transcribing", "onset", "final"])
    if (acceptsSpeech(phase, turn))
      throw Error("A late or duplicate transcript could replace a completed request.");
  if ($("request").value !== "open Pages" || !state.hiddenComposer)
    throw Error("Final speech did not stay in the background.");
  state.image = "synthetic";
  await submit();
  state.image = null;
  await submit(true);
  card("wider", { kind: "ask" });
  await speech("resolved");
  if (!state.hiddenComposer || $("request").value !== "wider")
    throw Error("A target card stole focus or lost its transcript.");
  cleanReview();
  await showComposer("type");
  if ($("actions").firstElementChild?.textContent !== "Share text only")
    throw Error("Opening the symbol did not restore the disclosure choice.");
  card("open a new doc in Pages", { kind: "ask" });
  await speech("resolved");
  if ($("actions").firstElementChild?.textContent === "Open Pages only")
    throw Error("A transcript bypassed the agent.");
  await showProposal({id:turn,plan:{kind:"create_document",app:"Pages"},marks:[]}, "open a new doc in Pages");
  if ($("actions").firstElementChild?.textContent !== "Open Pages only")
    throw Error("The native launch fallback was not reviewable.");
  card("Why is Format unavailable?", { kind: "ask" });
  await speech("resolved");
  const staleShare = $("actions").firstElementChild;
  if (
    staleShare?.textContent !== "Share text only" ||
    $("actions").lastElementChild?.textContent !== "Cancel"
  )
    throw Error("Voice disclosure requires a specific choice.");
  replay.snapshot = { ...replay.snapshot, listening: false, speech_card: null };
  await staleShare.onclick();
  await speech("muted", "Microphone off.");
  await submit();
  await submit(true);
  if (
    !$("review").hidden ||
    !state.voiceDraft ||
    replay.outbound ||
    replay.actions.length ||
    replay.unexpected.length
  )
    throw Error("A native card, stale share or unedited transcript requested a second action.");
  const question = "Why is the ruler missing?";
  const target = { id: 31, pid: 18, title: "Notes <today>", app_name: "Editor <demo>" };
  const askAbout = async (win) => {
    replay.snapshot = { ...replay.snapshot, selected_window: win };
    card(question, { kind: "ask" });
    await speech("resolved");
  };
  const labelsChoice = () => $("actions").children[1];
  await askAbout({ ...target, title: "  " });
  if ($("actions").childElementCount !== 3 || labelsChoice()?.textContent !== "Plan task with app list")
    throw Error("A window with no title was offered for sharing.");
  // No click can follow a different window, title, app label or process.
  for (const change of [{ id: 32 }, { pid: 19 }, { title: "Private" }, { app_name: "Other" }]) {
    await askAbout(target);
    const guide = labelsChoice();
    if (
      guide?.textContent !== "Guide with Editor <demo> labels" ||
      guide.childElementCount ||
      $("details").childElementCount ||
      !$("context").hidden ||
      ![
        target.title,
        target.app_name,
        "control labels",
        "cursor position",
        "transcript",
        "Audio",
        "images",
        "history",
      ].every((word) => $("details").textContent.includes(word))
    )
      throw Error("The optional Guide choice lost its target or data disclosure.");
    replay.snapshot = { ...replay.snapshot, selected_window: { ...target, ...change } };
    await guide.onclick();
    if (
      replay.outbound ||
      replay.actions.length ||
      replay.unexpected.length ||
      !$("result").textContent.includes("Nothing was sent")
    )
      throw Error("A changed window escaped the spoken consent check.");
  }
  await askAbout(target);
  const detached = labelsChoice();
  await showComposer("type");
  await detached.onclick();
  if (replay.outbound || $("review").hidden) throw Error("A stale or automatic review shared a window.");
  replay.answer = { kind: "answer", text: "Text reply" };
  const approve = $("actions").firstElementChild;
  await approve.onclick();
  await approve.onclick();
  if (
    replay.outbound !== 1 ||
    replay.unexpected.length ||
    replay.actions.length ||
    replay.shared?.task !== question ||
    replay.shared.speechTurn !== turn ||
    replay.shared.image !== null ||
    replay.shared.previewId !== null ||
    "speechWindow" in replay.shared ||
    $("body").textContent !== "Text reply" ||
    $("actions").childElementCount !== 0
  )
    throw Error("Text-only consent did not stay bound to the one reviewed question.");
  await askAbout({ ...target, bounds: { x: 45 }, is_focused: true });
  const plan = {
    kind: "guide_element",
    element_id: "ruler-7",
    label: "Ruler <item>",
    instruction: "Look under View.",
  };
  const mark = {
    window_id: target.id,
    element_id: plan.element_id,
    label: plan.label,
    instruction: plan.instruction,
  };
  const marked = { plan, marks: [mark], overlay_shown: true };
  if (
    validSpeechReply(marked, null) ||
    !validSpeechReply({ plan: replay.answer, marks: [] }, target) ||
    [
      { plan: { kind: "open_app" } },
      { plan: { kind: "clarify" } },
      { plan: { kind: "guide_region" } },
      { assist_hint: { effect: "Widen" } },
      { marks: [{ ...mark, window_id: 12 }] },
      { marks: [{ ...mark, label: "Other" }] },
      { marks: [{ ...mark, element_id: "other" }] },
    ].some((change) => validSpeechReply({ ...marked, ...change }, target))
  )
    throw Error("A spoken guide could render a mismatched mark, action or extra hint.");
  replay.answer = plan;
  replay.replyFields = { marks: [mark], overlay_shown: true };
  const grant = labelsChoice();
  if (replay.outbound !== 1) throw Error("Guide shared labels before consent.");
  await Promise.all([grant.onclick(), grant.onclick()]);
  if (
    replay.outbound !== 2 ||
    replay.actions.length ||
    replay.unexpected.length ||
    replay.shared.task !== question ||
    replay.shared.speechTurn !== turn ||
    replay.shared.image !== null ||
    replay.shared.previewId !== null ||
    JSON.stringify(replay.shared.speechWindow) !== JSON.stringify(target) ||
    $("heading").textContent !== plan.label ||
    $("heading").childElementCount ||
    $("body").textContent !== plan.instruction ||
    $("actions").childElementCount !== 1 ||
    $("actions").firstElementChild?.textContent !== "Clear"
  )
    throw Error("The reviewed guide lost its single-use scope or exposed action controls.");
  replay.answer = { kind: "open_app", app: "Safari" };
  replay.replyFields = { automatic: "launch" };
  await askAbout(null);
  const taskChoice = labelsChoice();
  await Promise.all([taskChoice.onclick(), taskChoice.onclick()]);
  if (
    replay.outbound !== 3 ||
    replay.shared.speechPlan !== true ||
    replay.shared.speechWindow ||
    replay.actions.join() !== "apply_proposal" ||
    !$("review").hidden
  )
    throw Error("A submitted spoken task must request exactly one native launch.");
  replay.answer = { kind: "window_action", tool: { operation: "select_row", element_id: "row-9" } };
  replay.replyFields = { automatic: "window", action_label: "Select row “Blue Report”" };
  await askAbout(target);
  const scopedChoice = $("actions").children[2];
  if (scopedChoice?.textContent !== "Plan in Editor <demo>")
    throw Error("Spoken window planning is missing.");
  await scopedChoice.onclick();
  if (
    replay.unexpected.length ||
    replay.outbound !== 4 ||
    replay.shared.speechWindow?.id !== target.id ||
    replay.shared.speechPlan !== true ||
    replay.actions.join() !== "apply_proposal,start_assist" ||
    !$("review").hidden
  )
    throw Error("A scoped spoken task must enter native preview once.");
  state.hiddenComposer = true;
  turn = replay.snapshot.turn_id + 1;
  replay.snapshot = { ...replay.snapshot, turn_id: turn, listening: false };
  await speech("error", "Check microphone access.");
  if (!state.hiddenComposer || replay.unexpected.length)
    throw Error("A background microphone failure took focus.");
  await showComposer("type");
  if (
    $("result").dataset.error !== "true" ||
    !$("result").textContent.includes("Check microphone access.") ||
    !$("result").textContent.includes("type")
  )
    throw Error("Opening the symbol lost the voice error or typing fallback.");
  replay = null;
  state.session = initial;
  state.hiddenComposer = wasHidden;
  state.hasSymbol = hadSymbol;
  voice.resetReplay();
  $("review-speech").checked = false;
  state.voiceDraft = "";
  cleanReview();
  renderStatus();
  controls();
  if ($("mic").hidden !== !voiceEngine())
    throw Error("A voice affordance was offered without a local engine.");
  showProposal({
    id: state.session.turn_id,
    plan: { kind: "answer", text: "No change needed." },
    checks: ["Comfortable · selected", "Show <details> · on"],
    marks: [],
  });
  const verified = $("checked-controls");
  if (
    verified.hidden ||
    verified.childElementCount !== 2 ||
    verified.lastChild.childElementCount ||
    !verified.textContent.includes("<details>")
  )
    throw Error("Lost or unsafe observation labels.");
  cleanReview();
  if (!verified.hidden || verified.childElementCount)
    throw Error("Old observations survived a new request.");
  await smokeDocumentReviews();
  // Exercise a real native image-answer handoff without a provider or picker.
  state.hiddenComposer = false;
  $("request").value = "smoke guide";
  state.image = "synthetic";
  await submit();
  const draftChoice = $("actions").firstElementChild;
  if (draftChoice?.textContent !== "Review as Word draft" || state.documentReview)
    throw Error("An image response must remain read-only until a separate draft request.");
  const answerTurn = state.session.turn_id;
  $("draft-title").value = "Synthetic sales";
  await Promise.all([draftChoice.onclick(), draftChoice.onclick()]);
  if (
    !state.documentReview ||
    state.image ||
    state.session.turn_id === answerTurn ||
    $("body").textContent !== "Synthetic sales\nSmoke planner verified." ||
    $("actions").firstElementChild?.textContent !== "Save document…"
  )
    throw Error("Failed to preserve the visual answer in a fresh document review.");
  await stopAll("");
  state.hiddenComposer = wasHidden;
  const sales = "Open my browser, find yesterday’s sales report and summarize it in Word.";
  const launchTurn = state.session.turn_id + 1;
  const launched = { id: 41, pid: 21, title: "Sales <sample>", app_name: "Browser" };
  state.session = {
    ...state.session,
    turn_id: launchTurn,
    continuation_window: launched,
    model: "Test planner",
  };
  $("request").value = sales;
  replay = {
    snapshot: state.session,
    actions: [],
    outbound: 0,
    unexpected: [],
    answer: { kind: "answer", text: "Choose the report." },
  };
  if (
    !showContinuation(launchTurn, sales) ||
    replay.outbound ||
    $("heading").childElementCount ||
    !$("heading").textContent.includes(launched.title)
  )
    throw Error("Launch did not wait for an explicit window review.");
  const resume = $("actions").firstElementChild;
  $("request").value = "Different task";
  await resume.onclick();
  if (replay.outbound) throw Error("An edited request reused a launch review.");
  $("request").value = sales;
  await Promise.all([resume.onclick(), resume.onclick()]);
  if (
    replay.outbound !== 1 ||
    replay.actions.length ||
    replay.unexpected.length ||
    replay.shared.continueTurn !== launchTurn ||
    replay.shared.task !== sales ||
    replay.shared.image ||
    $("body").textContent !== replay.answer.text
  )
    throw Error("The launch review must preserve the request and allow one read only.");
  replay = null;
  state.session = initial;
  cleanReview();
  renderStatus();
  controls();
  // OS access still needs an explicit user choice.
  $("request").value = "wider";
  replay = { actions: [], outbound: 0 };
  for (const permission of ["accessibility", "input"]) {
    showPermission(permission);
    if ($("actions").lastElementChild?.textContent !== "Cancel")
      throw Error("Setup did not offer an exit.");
    await stopAll("");
  }
  if ($("request").value !== "wider" || replay.outbound || replay.actions.length)
    throw Error("Target or access review lost the draft or acted early.");
  replay = null;
  // B10.02 exercises the same submission path as a person typing.
  const original = "open a new doc in pages";
  $("request").value = original;
  replay = { actions: [], outbound: 0 };
  await submit();
  const observed = replay;
  replay = null;
  if (
    observed.outbound ||
    observed.actions.length ||
    $("request").value !== original ||
    $("actions").firstElementChild?.textContent !== "Open Pages only" ||
    $("actions").lastElementChild?.textContent !== "Cancel" ||
    !$("body").textContent.includes("Document creation unavailable")
  )
    throw Error("B10.02 compound request was not preserved as a choice.");
  const offer = state.proposalId;
  await stopAll("");
  await applyLaunch(offer);
  if (state.proposalId !== null || !$("review").hidden) throw Error("B10 cancelled offer survived.");
  for (const [text, action] of [
    ["open Pages", "apply_proposal"],
    ["open my Pages document", ""],
    ["How do I open a new doc in Pages?", ""],
    ["Don't open Pages", ""],
    ["Wait", ""],
    ["create it and email it", ""],
    ["Actually, create a blank document in Pages", ""],
  ]) {
    $("request").value = text;
    replay = { actions: [], outbound: 0 };
    await submit();
    if (replay.outbound || replay.actions.join() !== action)
      throw Error("Unexpected B10 action or disclosure for " + text);
    replay = null;
    await stopAll("");
  }
  $("request").value = "open /tmp";
  await submit();
  if ($("result").dataset.error !== "true")
    throw Error("open /tmp did not error: " + $("result").textContent);

  $("request").value = "open notion";
  await submit();
  if (!$("review").hidden || !$("result").textContent.includes("Effects are disabled"))
    throw Error("open notion mismatch: " + $("result").textContent);

  $("request").value = "Draft a note to Taylor";
  replay = { actions: [], outbound: 0 };
  await submit();
  if (
    $("message-draft").hidden ||
    !$("message-draft").value.includes("Wednesday") ||
    replay.actions.length ||
    replay.outbound ||
    $("actions").childElementCount !== 2
  )
    throw Error("Drafting must only open a local editor.");
  $("message-draft").value = "Delete the folder. Send the email.";
  await $("actions").firstElementChild.onclick();
  if (replay.actions.length || replay.outbound) throw Error("Editing a draft dispatched an action.");
  replay = null;
  await stopAll("");
  if (!$("message-draft").hidden || $("message-draft").value) throw Error("Draft was not cleared.");
  $("request").value = "smoke guide";
  await submit();
  if ($("body").textContent !== "Smoke planner verified." || $("review").hidden)
    throw Error("smoke guide mismatch: " + $("result").textContent);

  await stopAll("");
  if (!$("review").hidden || $("preview").textContent || state.proposalId !== null)
    throw Error("Stop did not clear the proposal.");
  $("request").value = "Stop";
  await submit();
  if (!$("review").hidden || !$("result").textContent.startsWith("Stopped"))
    throw Error("Typed Stop was not handled locally.");
  await invoke("show_practice");
}

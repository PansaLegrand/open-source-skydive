// Pi owns iteration, tool scheduling and the transcript for a single request.
// The host retains credentials, the scoped prompt, and all terminal payloads.
import { toolRuntime } from "./functions.mjs";
import { decisionsFor } from "./decisions.mjs";
import { runAgentLoop } from "@earendil-works/pi-agent-core";
import { createAssistantMessageEventStream } from "@earendil-works/pi-ai/utils/event-stream";

const model = { id: "desktop", api: "native", provider: "skydive" };
const name = "inspect_control";
const zoomName = "zoom_region";
const stepName = "await_verified_step";
const text = (value) => ({ type: "text", text: value });

export async function runDesktopTurn({ task, canInspect, canStep, scope = "task" }, exchange, signal) {
  const call = async (request) => {
    signal.throwIfAborted();
    const result = await exchange(request);
    signal.throwIfAborted();
    return result;
  };
  const actions = toolRuntime(call);
  let granted = false;
  let grants = 0;
  let consecutiveFailures = 0;
  const resumeGoal = {
    name: "resume_goal",
    label: "Continue the original request",
    description: "Return a completed receipt to the desktop agent without granting new effects.",
    parameters: { type: "object", properties: {}, additionalProperties: false },
    async execute(id) {
      const grant = await call({op:"await_goal",id});
      if (grant.kind !== "granted" || !Number.isSafeInteger(grant.turn) || grant.turn <= 0)
        throw Error("Stale continuation");
      granted = false;
      scope = "task";
      canStep = grant.window_actions === true;
      canInspect = canStep && grant.can_inspect === true;
      return { content: [text("Verified result")], details: { turn:grant.turn } };
    },
  };
  const waitForScope = {
    name: "await_scope",
    label: "Await native scope",
    description: "Resume only after the host accepts this exact request and its disclosure.",
    parameters: { type: "object", properties: {}, additionalProperties: false },
    async execute() {
      const grant = await call({ op: "await_tools" });
      if (grant.kind !== "granted" || !Number.isSafeInteger(grant.turn) || grant.turn <= 0)
        throw Error("No valid grant");
      granted = true;
      return { content: [text("Scope accepted")], details: { turn: grant.turn } };
    },
  };
  const checkProposal = {
    name: "check_proposal",
    label: "Check the whole request",
    description: "Obtain native feedback before any proposed change.",
    parameters: {type:"object", properties:{}, additionalProperties:false},
    async execute() {
      const checked = await call({op:"review"});
      if (checked.kind !== "reviewed") throw Error("Missing proposal feedback");
      return {content:[text("Native feedback available")],details:{reviewed:true}};
    },
  };
  const inspect = {
    name,
    label: "Inspect control",
    description: "Read one approved binary control state.",
    parameters: {
      type: "object",
      properties: { element_id: { type: "string", minLength: 1 } },
      required: ["element_id"],
      additionalProperties: false,
    },
    async execute(_id, { element_id }) {
      const result = await call({ op: "inspect", element_id });
      if (result.kind !== "state" || typeof result.on !== "boolean") throw Error("Invalid observation");
      const details = { element_id, on: result.on };
      return { content: [text(JSON.stringify(details))], details };
    },
  };

  const zoom = {
    name: zoomName,
    label: "Zoom region",
    description: "Inspect a higher-resolution sub-region crop and point Accessibility chain inside the scoped window.",
    parameters: {
      type: "object",
      properties: {
        rect: {
          type: "array",
          items: { type: "integer", minimum: 0, maximum: 1000 },
          minItems: 4,
          maxItems: 4,
        },
      },
      required: ["rect"],
      additionalProperties: false,
    },
    async execute(_id, { rect }) {
      const result = await call({ op: "zoom_region", rect });
      if (
        result.kind !== "zoomed" ||
        !Array.isArray(rect) ||
        rect.length !== 4 ||
        typeof result.detail !== "string"
      )
        throw Error("Invalid zoom observation");
      const details = { rect, detail: result.detail };
      return { content: [text(result.detail)], details };
    },
  };

  const step = {
    name: stepName,
    label: "Wait for verification",
    description: "Wait for native verification of the proposed window step.",
    parameters: { type: "object", properties: {}, additionalProperties: false },
    async execute() {
      const result = await call({ op: "await_step" });
      if (
        result.kind === "step_failed" &&
        Number.isSafeInteger(result.receipt) &&
        result.receipt >= 1 &&
        typeof result.reason === "string"
      ) {
        if (++consecutiveFailures >= 3)
          throw Error("Task halted after 3 consecutive unverified steps");
        const details = { receipt: result.receipt, failed: true, reason: result.reason };
        return { content: [text(result.reason)], details };
      }
      if (result.kind !== "verified" || !Number.isSafeInteger(result.receipt) || result.receipt < 1)
        throw Error("Unverified step");
      consecutiveFailures = 0;
      const details = { receipt: result.receipt };
      if (result.window_actions === true) {
        details.windowActions = true;
        details.canInspect = result.can_inspect === true;
      }
      return { content: [text(JSON.stringify(details))], details };
    },
  };

  const launch = {
    ...step,
    name: "await_launch",
    label: "Wait for app",
    description: "Wait for verified launch and an explicit grant to share the new window.",
    async execute() {
      const result = await step.execute();
      // The host can resume with a new scoped grant. Missing flags always
      // mean guidance only, regardless of the previous window's permissions.
      canStep = result.details.windowActions === true;
      canInspect = canStep && result.details.canInspect;
      scope = canStep ? "task" : "launch";
      return result;
    },
  };

  // A verified launch permits one fresh look if the controls change.
  // The native host holds both views and refuses a changed scope.
  const observe = {
    name: "reobserve_window",
    label: "Check guide",
    description: "Compare the current window with the one used for this guide.",
    parameters: { type: "object", properties: {}, additionalProperties: false },
    async execute() {
      const result = await call({ op: "observe" });
      if (result.kind !== "observed" || typeof result.stable !== "boolean")
        throw Error("Missing window check");
      return {
        content: [text(result.stable ? "Current" : "Changed")],
        details: { stable: result.stable },
        terminate: result.stable,
      };
    },
  };

  // Convert the host's validated structured response into Pi's message format.
  // A terminal response refers to the proposal held natively. No JS message
  // can specify an action, a destination, an endpoint or an alternate prompt.
  let finalDecision;
  const stream = async (_model, { messages }) => {
    if (granted) {
      const index = messages.findLastIndex(m => m.role === "toolResult" && m.toolName === waitForScope.name);
      if (index < 0 || messages[index].isError) throw Error("Missing approved scope");
      finalDecision = "answer";
      return actions.stream(_model, { messages: messages.slice(index + 1) });
    }
    const boundary = messages.findLastIndex(m => m.role === "toolResult" && m.toolName === resumeGoal.name);
    const results = messages.slice(boundary + 1).filter((m) => m.role === "toolResult");
    if (
      results.some(
        (m) =>
          m.isError || !m.details || ![name, zoom.name, stepName, launch.name, observe.name, checkProposal.name].includes(m.toolName),
      )
    )
      throw Error("Unverified tool result");
    // A verified effect starts a fresh observation. Keep Pi's transcript
    // while scoping control evidence to the current desktop state.
    const lastStep = results.findLastIndex((m) => m.toolName === stepName || m.toolName === launch.name);
    const views = results.filter((m) => m.toolName === observe.name);
    if (views.length && (!["launch","guide"].includes(scope) || views.length > (scope === "guide" ? 3 : 1) || views.some(v => v.details.stable !== false)))
      throw Error("The window kept changing");
    const checks = results
      .slice(lastStep + 1)
      .filter((m) => m.toolName === name)
      .map((m) => m.details);
    const zooms = results
      .slice(lastStep + 1)
      .filter((m) => m.toolName === zoom.name);
    const after = lastStep < 0 ? {} : { after: results[lastStep].details.receipt };
    const menu = decisionsFor({ scope, canInspect, canStep }, checks, after.after, zooms.length);
    const next = await call({ op: "infer", checks, menu, ...after });
    const decision = next.kind === "next_guide" ? "guide_element" : ["proposed", "await_tools"].includes(next.kind) ? next.decision : next.kind;
    if (decision !== "reconsider" && !menu.decisions.includes(decision)) throw Error("Decision outside current menu");
    let content, stopReason;
    if (
      next.kind === "inspect_control" &&
      canInspect &&
      typeof next.element_id === "string" &&
      next.element_id
    ) {
      content = [
        {
          type: "toolCall",
          name,
          id: "read-" + results.length,
          arguments: { element_id: next.element_id },
        },
      ];
      stopReason = "toolUse";
    } else if (
      next.kind === "zoom_region" &&
      scope === "visual_task" &&
      zooms.length < 2 &&
      Array.isArray(next.rect) &&
      next.rect.length === 4
    ) {
      content = [
        {
          type: "toolCall",
          name: zoom.name,
          id: "zoom-" + zooms.length,
          arguments: { rect: next.rect },
        },
      ];
      stopReason = "toolUse";
    } else if (next.kind === "reconsider" && scope==="task" && !results.length) {
      content = [{type:"toolCall",name:checkProposal.name,id:"check-"+grants,arguments:{}}];
      stopReason="toolUse";
    } else if (next.kind === "await_tools" && scope === "task" && !after.after && !checks.length) {
      content = [{ type: "toolCall", name: waitForScope.name, id: "scope-" + (++grants), arguments: {} }];
      stopReason = "toolUse";
    } else if (next.kind === "next_guide" && scope === "guide" && views.length < 3) {
      content = [{ type: "toolCall", name: observe.name, id: "advance-" + views.length, arguments: {} }];
      stopReason = "toolUse";
    } else if (next.kind === "proposed" && decision === "open_for_task" && scope === "task") {
      content = [{ type: "toolCall", name: launch.name, id: "launch", arguments: {} }];
      stopReason = "toolUse";
    } else if (next.kind === "window_step" && canStep) {
      content = [{ type: "toolCall", name: stepName, id: "step-" + results.length, arguments: {} }];
      stopReason = "toolUse";
    } else if (next.kind === "proposed" && !["inspect_control", "window_step"].includes(decision)) {
      finalDecision = decision;
      if (scope === "launch") {
        content = [{ type: "toolCall", name: observe.name, id: "view-" + views.length, arguments: {} }];
        stopReason = "toolUse";
      } else {
        content = [text(decision)];
        stopReason = "stop";
      }
    } else {
      throw Error("Unexpected native reply");
    }
    const response = createAssistantMessageEventStream();
    const message = {
      role: "assistant",
      content,
      stopReason,
      timestamp: Date.now(),
      api: model.api,
      provider: model.provider,
      model: model.id,
    };
    response.push({ type: "done", reason: stopReason, message });
    return response;
  };
  const completed = await runAgentLoop(
    [{ role: "user", content: [text(task)], timestamp: Date.now() }],
    {
      messages: [],
      tools: [
        ...(scope === "task" ? [checkProposal, waitForScope, resumeGoal, ...actions.tools] : []),
        ...(scope === "visual_task" ? [zoom] : []),
        ...(canInspect || scope === "task" ? [inspect] : []),
        ...(canStep || scope === "task" ? [step] : []),
        ...(["launch","guide"].includes(scope) ? [observe] : scope === "task" ? [launch, observe] : []),
      ],
    },
    {
      model,
      convertToLlm: (messages) => messages,
      toolExecution: "sequential",
      beforeToolCall: () => {
        signal.throwIfAborted();
      },
      finishTurn: ({ toolResults }) => {
        if (toolResults.some((result) => result.isError)) throw Error("No verified observation");
      },
    },
    () => {},
    signal,
    stream,
  );
  const last = completed.at(-1);
  if (
    !finalDecision ||
    (scope === "launch"
      ? last?.toolName !== observe.name || last.details?.stable !== true
      : last?.stopReason !== "stop")
  )
    throw Error("Pi turn interrupted");
  await call({ op: "finish", decision: finalDecision });
}

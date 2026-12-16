// Pi owns iteration, tool scheduling and the transcript for a single request.
// The host retains credentials, the scoped prompt, and all terminal payloads.
import { runAgentLoop } from "@earendil-works/pi-agent-core";
import { createAssistantMessageEventStream } from "@earendil-works/pi-ai/utils/event-stream";

const model = { id: "desktop", api: "native", provider: "skydive" };
const name = "inspect_control";
const text = value => ({ type: "text", text: value });

export async function runDesktopTurn({ task, canInspect }, exchange, signal) {
  const call = async request => {
    signal.throwIfAborted();
    const result = await exchange(request);
    signal.throwIfAborted();
    return result;
  };
  const inspect = {
    name, label: "Inspect control", description: "Read one approved binary control state.",
    parameters: {
      type: "object", properties: { element_id: { type: "string", minLength: 1 } },
      required: ["element_id"], additionalProperties: false,
    },
    async execute(_id, { element_id }) {
      const result = await call({ op: "inspect", element_id });
      if (result.kind !== "state" || typeof result.on !== "boolean") throw Error("Invalid observation");
      const details = { element_id, on: result.on };
      return { content: [text(JSON.stringify(details))], details };
    },
  };

  // Convert the host's validated structured response into Pi's message format.
  // A terminal response refers to the proposal held natively. No JS message
  // can specify an action, a destination, an endpoint or an alternate prompt.
  const stream = async (_model, { messages }) => {
    const results = messages.filter(m => m.role === "toolResult");
    if (results.some(m => m.isError || m.toolName !== name || !m.details)) throw Error("Inspection failed");
    const checks = results.map(m => m.details);
    const next = await call({ op: "infer", checks });
    let content, stopReason;
    if (next.kind === "inspect_control" && canInspect && typeof next.element_id === "string" && next.element_id) {
      content = [{ type: "toolCall", name, id: "read-" + results.length, arguments: { element_id: next.element_id } }];
      stopReason = "toolUse";
    } else if (next.kind === "proposed") {
      content = [text("Proposal held by host")];
      stopReason = "stop";
    } else {
      throw Error("Unexpected native reply");
    }
    const response = createAssistantMessageEventStream();
    const message = { role: "assistant", content, stopReason, timestamp: Date.now(),
      api: model.api, provider: model.provider, model: model.id };
    response.push({ type: "done", reason: stopReason, message });
    return response;
  };
  const completed = await runAgentLoop(
    [{ role: "user", content: [text(task)], timestamp: Date.now() }],
    { messages: [], tools: canInspect ? [inspect] : [] },
    { model, convertToLlm: messages => messages, toolExecution: "sequential",
      beforeToolCall: () => { signal.throwIfAborted(); },
      finishTurn: ({ toolResults }) => {
        if (toolResults.some(result => result.isError)) throw Error("No verified observation");
      } },
    () => {}, signal, stream,
  );
  if (completed.at(-1)?.stopReason !== "stop") throw Error("Pi turn interrupted");
  await call({ op: "finish" });
}

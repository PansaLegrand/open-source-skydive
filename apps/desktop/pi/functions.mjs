// A real Responses tool call reaches Pi with the provider's ID and typed
// arguments. Only Rust can bind it to a native permit or inspect a page.
import { runAgentLoop } from "@earendil-works/pi-agent-core";
import { createAssistantMessageEventStream } from "@earendil-works/pi-ai/utils/event-stream";
import capabilities from "./tools.json" with { type: "json" };
import definitions from "./functions.json" with { type: "json" };

const model = { id: "desktop", provider: "skydive", api: "responses" };
const text = (value) => ({ type: "text", text: value });

export function runTools(task, exchange, signal) {
  return runScopedFunctions(task, exchange, signal, capabilities.tools);
}

export function runFunctions(task, exchange, signal) {
  return runScopedFunctions(task, exchange, signal, definitions);
}

// The worker calls runFunctions with only the bundled registry. Isolated
// native benchmarks can reuse sequencing without gaining a browser grant.
export async function runScopedFunctions(task, exchange, signal, registrations) {
  const ask = async (request) => {
    signal.throwIfAborted();
    const reply = await exchange(request);
    signal.throwIfAborted();
    return reply;
  };
  const { tools, stream } = toolRuntime(ask, registrations);
  const messages = await runAgentLoop(
    [{ role: "user", content: [text(task)], timestamp: Date.now() }],
    { messages: [], tools },
    {
      model,
      toolExecution: "sequential",
      convertToLlm: (items) => items,
      beforeToolCall: () => {
        signal.throwIfAborted();
      },
      finishTurn: ({ toolResults }) => {
        if (toolResults.some((result) => result.isError)) throw Error("No verified readback");
      },
    },
    () => {},
    signal,
    stream,
  );
  if (messages.at(-1)?.stopReason !== "stop") throw Error("No complete answer");
  await ask({ op: "finish", decision: "answer" });
}

// The same Pi capabilities can be entered from a live desktop turn after
// review, or from an isolated driver comparison. Only Rust holds permits.
export function toolRuntime(ask, registrations = capabilities.tools) {
  // Only the wire schema belongs to Pi. Risk and executor bindings stay
  // native, and can never be supplied as tool arguments.
  const tools = registrations.map(({ schema: def }) => ({
    ...def,
    label: def.name,
    async execute(id, args) {
      const observed = await ask({ op: "perform", id, name: def.name, args });
      if (
        observed.kind !== "tool_result" ||
        observed.id !== id ||
        !Number.isSafeInteger(observed.revision) ||
        observed.revision <= 0
      )
        throw Error("Missing native receipt");
      // Keep raw page content and captured pixels on the host.
      // A verified native diagnostic (failed: true) returns to the model with a
      // fresh observation instead of crashing the turn on first error.
      const details =
        observed.failed === true
          ? { id, revision: observed.revision, failed: true }
          : { id, revision: observed.revision };
      return { content: [text(JSON.stringify(details))], details };
    },
  }));
  const seen = new Set();
  const stream = async (_model, { messages }) => {
    const results = messages.filter((m) => m.role === "toolResult");
    if (results.some((r) => r.isError || !r.details || r.toolCallId !== r.details.id))
      throw Error("Unsettled operation");
    let consecutiveFailures = 0;
    for (let i = results.length - 1; i >= 0 && results[i].details.failed === true; i--) {
      consecutiveFailures++;
    }
    if (consecutiveFailures >= 3) throw Error("Task halted after 3 consecutive failed steps");
    const reply = await ask({ op: "model", results: results.map((r) => r.details) });
    const output = createAssistantMessageEventStream();
    let content, stopReason;
    if (reply.kind === "function") {
      if (!reply.id || seen.has(reply.id) || !tools.some((t) => t.name === reply.name))
        throw Error("Unknown or replayed call");
      seen.add(reply.id);
      content = [{ type: "toolCall", id: reply.id, name: reply.name, arguments: reply.args }];
      stopReason = "toolUse";
    } else if (reply.kind === "return_task" && reply.id && !seen.has(reply.id)) {
      seen.add(reply.id);
      content = [{ type:"toolCall", id:reply.id, name:"resume_goal", arguments:{} }];
      stopReason = "toolUse";
    } else if (reply.kind === "summary") {
      content = [text("Verified result")];
      stopReason = "stop";
    } else throw Error("Invalid provider reply");
    output.push({
      type: "done",
      reason: stopReason,
      message: {
        role: "assistant",
        api: model.api,
        provider: model.provider,
        model: model.id,
        content,
        stopReason,
        timestamp: Date.now(),
      },
    });
    return output;
  };
  return { tools, stream };
}

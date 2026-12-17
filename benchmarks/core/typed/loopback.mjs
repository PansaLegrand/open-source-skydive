import { createServer } from "node:http";
import { once } from "node:events";
import assert from "node:assert/strict";

// A deliberately scripted transport. The case is chosen before input is
// submitted, never inferred from the user's words.
export async function loopback() {
  let current, failure;
  const server = createServer(async (req, res) => {
    try {
      assert(!req.headers.authorization && req.method === "POST" && req.url === "/responses");
      assert(current && !current.received);
      current.received = true;
      const { fixture, mode, signal } = current;
      let raw = "";
      req.setEncoding("utf8");
      for await (const chunk of req) {
        raw += chunk;
        assert(raw.length < 128000);
      }
      const body = JSON.parse(raw);
      assert(body.stream && body.tool_choice === "required" && !body.parallel_tool_calls);
      assert(!raw.includes("NEVER_SHARE_FIELD_VALUE") && !raw.includes("input_image"));
      const history = fixture.history ?? [];
      assert.equal(body.input.length, history.length + 2);
      for (const [i, turn] of history.entries()) {
        assert.equal(body.input[i + 1].role, turn.role);
        assert.equal(body.input[i + 1].content[0].text, turn.content);
      }
      const parts = body.input.at(-1).content;
      assert(parts.length === 1 && parts[0].text.endsWith("User request: " + fixture.text));
      assert(body.tools.some((t) => t.name === fixture.expected.kind));
      assert(body.tools.every((t) => t.strict && !t.parameters.additionalProperties));
      const { kind, ...args } = fixture.expected;
      const item = {
        type: "function_call",
        status: "completed",
        call_id: "typed",
        name: kind,
        arguments: JSON.stringify(args),
      };
      if (mode === "wrong-id") {
        item.name = "guide_element";
        item.arguments = JSON.stringify({ element_id: "retired", label: "Old", instruction: "Here." });
      }
      if (mode === "unknown-tool") item.name = "outside_grant";
      res.writeHead(200, { "content-type": "text/event-stream" });
      const send = (event) => res.write("data: " + JSON.stringify(event) + "\n\n");
      send({ type: "response.output_item.added", output_index: 0, item: { ...item, arguments: "" } });
      send({ type: "response.function_call_arguments.delta", output_index: 0, delta: item.arguments });
      if (mode === "stop") signal.abort();
      if (mode !== "truncated")
        send({ type: "response.completed", response: { status: "completed", output: [item] } });
      res.end();
    } catch (e) {
      failure = e;
      res.writeHead(400);
      res.end();
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    settings: {
      SKY_LLM_PROTOCOL: "responses",
      SKY_LLM_MODEL: "test",
      SKY_LLM_BASE: "http://127.0.0.1:" + server.address().port,
    },
    begin(fixture, mode, signal) {
      current = { fixture, mode, signal, received: false };
    },
    check() {
      if (failure) throw failure;
      assert(current.received);
    },
    close() {
      server.close();
      server.closeAllConnections();
    },
  };
}

import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";

// The scripted reply lives solely in the fixture server. The tests require
// the same registered Responses tools, parsing and Pi loop in both profiles.
export async function loopback() {
  let next,
    serial = 0;
  const server = createServer(async (req, res) => {
    try {
      assert(req.url === "/responses" && !req.headers.authorization);
      assert(next && !next.seen);
      next.seen = true;
      const chunks = [];
      let bytes = 0;
      for await (const part of req) {
        bytes += part.length;
        assert(bytes < 120000);
        chunks.push(part);
      }
      const request = JSON.parse(
        new TextDecoder("utf-8", { fatal: true }).decode(Buffer.concat(chunks)),
      );
      assert(request.stream && request.tool_choice === "required" && !request.parallel_tool_calls);
      assert.equal(request.input.length, 2);
      const [content] = request.input[1].content;
      assert.equal(content.type, "input_text");
      const prompt = JSON.parse(content.text);
      assert.equal(prompt.user_request, next.task);
      assert.deepEqual(Object.keys(prompt).sort(), ["draft", "user_request", "verified_edits"]);
      const { op, ...fields } = next.script;
      assert(request.tools.some((t) => t.name === op));
      assert(
        !request.tools.some(
          (t) => t.executor || t.tier !== undefined || /send|save|file|launch|open_app/.test(t.name),
        ),
      );
      const item = {
        type: "function_call",
        call_id: "trial-" + ++serial,
        status: "completed",
        name: op,
        arguments: JSON.stringify(fields),
      };
      res.writeHead(200, { "content-type": "text/event-stream" });
      for (const event of [
        { type: "response.output_item.added", output_index: 0, item: { ...item, arguments: "" } },
        { type: "response.function_call_arguments.delta", output_index: 0, delta: item.arguments },
        { type: "response.completed", response: { status: "completed", output: [item] } },
      ])
        res.write("data: " + JSON.stringify(event) + "\n\n");
      res.end();
    } catch {
      if (next) next.invalid = true;
      res.writeHead(400);
      res.end();
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    profile: {
      SKY_LLM_PROTOCOL: "responses",
      SKY_LLM_MODEL: "loopback",
      SKY_LLM_BASE: "http://127.0.0.1:" + server.address().port,
    },
    arm(task, script) {
      next = { task, script };
    },
    check() {
      assert(next?.seen && !next.invalid, "Invalid synthetic disclosure or tool menu.");
      next = null;
    },
    close() {
      server.close();
      server.closeAllConnections();
    },
  };
}

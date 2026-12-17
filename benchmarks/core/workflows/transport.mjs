// One fixed request per Pi phase. Only the benchmark knows the expected
// answers. The local server checks exactly what was disclosed on each turn.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";

export function replyFor(f) {
  const calc = (operation, ...operands) => ({ operation, operands });
  const sub = (...values) => calc("difference", ...values);
  const percent = (start, end) => calc("percent_change", start, end);
  const samples = {
    "supply-total": [
      "USD {{3}}",
      [calc("product", "7", "18.25"), calc("product", "4", "12.50"), calc("sum", "{{1}}", "{{2}}")],
    ],
    "order-unit-cost": [
      "USD {{2}} per box",
      [calc("sum", "153.60", "18.40"), calc("quotient", "{{1}}", "16")],
    ],
    "category-share": ["{{1}}%", [calc("percent_of_total", "45", "180")]],
    "revised-invoice": ["USD {{2}}", [calc("product", "218", "1.25"), calc("sum", "{{1}}", "90")]],
    "approved-expenses": ["USD {{1}}", [calc("sum", "121.95", "239.75", "18.25")]],
    "shipment-growth": [
      "Shipments rose by {{1}} units, a {{2}}% increase.",
      [sub("920", "800"), percent("800", "920")],
    ],
    "queue-decline": [
      "The queue fell by {{1}} tickets ({{abs:2}}%).",
      [sub("480", "360"), percent("480", "360")],
    ],
    "stock-reconciliation": [
      "Expected closing stock was {{2}} lamps. The physical count was short by {{3}}.",
      [calc("sum", "126", "54"), sub("{{1}}", "41", "3"), sub("{{2}}", "133")],
    ],
    "settlement-gap": [
      "Expected net receipts were ${{1}}. The posted amount was ${{2}} below that.",
      [sub("6,300", "550", "150"), sub("{{1}}", "5,480")],
    ],
    "room-conflict": [
      "The overlap runs from 13:55 to 14:10 UTC and lasts {{1}} minutes.",
      [calc("elapsed_minutes", "13:55", "14:10")],
    ],
    "corrected-region": ["E-71 and E-75 account for {{1}} cartons.", [calc("sum", "12", "16")]],
  };
  const [text, calculations] = samples[f.id] ?? [f.expected, []];
  const sources = f.quotes.map((q) => f.source.split("\n").indexOf(q) + 1);
  assert(sources.every((id) => id > 0));
  return { text, calculations, sources, sufficient: !f.missing };
}

// A TCP boundary can fall inside one of the multibyte characters in a
// request. Keep the byte limit and decode the complete payload only once.
export async function readRequest(stream) {
  const chunks = [];
  let bytes = 0;
  for await (const part of stream) {
    bytes += part.length;
    assert(bytes < 100000);
    chunks.push(part);
  }
  return new TextDecoder("utf-8", { fatal: true }).decode(Buffer.concat(chunks));
}

export async function offline() {
  let pending;
  const server = createServer(async (req, res) => {
    try {
      assert.equal(req.url, "/responses");
      assert(!req.headers.authorization && pending && !pending.received);
      pending.received = true;
      const { fixture, task, phase } = pending;
      const raw = await readRequest(req);
      const body = JSON.parse(raw),
        tools = body.tools.map((t) => t.name);
      assert(body.stream && body.tool_choice === "required" && !body.parallel_tool_calls);
      assert.equal(body.input.length, 2);
      assert(!raw.includes("NEVER_SHARE_FIELD_VALUE") && !raw.includes("input_image"));
      const content = body.input.at(-1).content;
      assert.equal(content.length, 1);
      const prompt = content[0].text;
      if (phase === "route") {
        assert(tools.includes("read_window") && prompt.endsWith("User request: " + task));
        assert(!prompt.includes(fixture.source));
      } else {
        assert.deepEqual(tools, ["answer"]);
        assert.deepEqual(JSON.parse(prompt), {
          user_request: task,
          local_task_date: "2026-12-17",
          untrusted_excerpt: fixture.source.split("\n").map((line, i) => [i + 1, line]),
        });
      }
      const item = {
        type: "function_call",
        call_id: "reviewed",
        status: "completed",
        name: phase === "route" ? "read_window" : "answer",
        arguments: JSON.stringify(phase === "route" ? { source: "excerpt" } : replyFor(fixture)),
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
      if (pending) pending.failed = true;
      res.writeHead(400);
      res.end();
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    settings: {
      SKY_LLM_PROTOCOL: "responses",
      SKY_LLM_BASE: "http://127.0.0.1:" + server.address().port,
      SKY_LLM_MODEL: "loopback",
    },
    begin(fixture, task, phase) {
      pending = { fixture, task, phase };
    },
    check() {
      assert(pending?.received && !pending.failed);
      pending = null;
    },
    close() {
      server.close();
      server.closeAllConnections();
    },
  };
}

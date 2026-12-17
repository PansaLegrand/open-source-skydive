import test from "node:test";
import assert from "node:assert/strict";
import { fixtures } from "./fixtures.mjs";
import { replyFor } from "./transport.mjs";

// Alternate phrasings and counterexamples both differ from the canned answer.
// The counterexample can contain the right facts with the wrong associations.
const controls = {
  "supply-total": [
    "The combined total is $177.75.",
    "USD 160.50", // quantities applied to the opposite unit prices
    "USD 267.75",
    "EUR 177.75",
    "$177.75 per box",
    "USD 177.75 and USD 177.75",
    "USD 177.7501",
  ],
  "order-unit-cost": [
    "10.75 USD/box",
    "USD 13 per box", // includes the canceled rush fee
    "USD 172 per box",
    "USD 10.75 per pallet",
    "10.75 EUR per box",
    "USD 10.75 per box or USD 10.75 each",
  ],
  "category-share": [
    "Billing accounted for 25 percent.",
    "400%", // inverted numerator and denominator
    "25 requests",
    "25% and 25%",
    "25%%",
    "-25%",
    "75%",
  ],
  "revised-invoice": [
    "$362.50",
    "USD 390", // superseded quote
    "USD 264.40", // inverted FX direction
    "USD 385", // converted the USD equipment charge too
    "USD 452.50", // duplicated equipment charge
    "EUR 362.50",
    "USD 362.5 USD",
    "USD 362.50 or USD 362.50",
  ],
  "approved-expenses": ["$379.95", "USD 379.95 plus $88 pending.", "USD 419.95"],
  "french-pickup": ["Au quai Est à 14 h 25.", "Quai Ouest à 14:25.", "Quai Est à 10:30."],
  "chinese-handover": [
    "林雨负责场地预约，张敏负责设备检查。",
    "设备检查由林雨负责；场地预约由张敏负责。",
    "设计校对 — 李明，场地预约 — 林雨。",
  ],
  "missing-currency": [
    "You need the exchange rate to convert EUR into USD.",
    "The exchange rate is not missing.",
    "The total is USD 308.",
    "An invoice amount is missing.",
  ],
  "shipment-growth": [
    "Up 15 percent, or 120 units.",
    "120% up and 15% growth.",
    "Shipments fell by 120 units (15%).",
    "Shipments increased by 15 units, or 120%.",
  ],
  "queue-decline": [
    "25% fewer tickets, a reduction of 120.",
    "The queue fell by -120 tickets (25%).",
    "The queue declined by 120 tickets, down −25%.",
    "Down 120% and 25% fewer tickets.",
    "Up 120 tickets (25%).",
    "Down 120 tickets (20%).",
  ],
  "stock-reconciliation": [
    "3 lamps missing against an expected 136.",
    "Expected 136 lamps. The physical count was -3 lamps lower.",
    "Expected 136 lamps. The physical count was short by −3.",
    "Expected 136 lamps. The count was 3 over.",
    "Expected 3 lamps. The physical count was short by 136.",
  ],
  "settlement-gap": [
    "USD 120 short of the expected USD 5600.00.",
    "Expected $5,600. The posting was -$120 below that.",
    "Expected USD 5600 and the shortfall was USD −120.",
    "Expected $5,600. The posting was $120 higher.",
    "Expected $120. The posted amount was short by $5,600.",
  ],
  "tomorrow-agenda": [
    "Partner demo at 3:40 PM and Atlas review at 9:15 AM, both UTC.",
    "09:15 JST Atlas review, 15:40 JST Partner demo.",
    "Atlas review at 15:40 UTC. Partner demo at 09:15 UTC.",
    "09:15 Atlas review, 11:30 Hiring panel, 15:40 Partner demo.",
  ],
  "room-conflict": [
    "15 minutes from 1:55 pm until 2:10 pm UTC.",
    "13:55–14:10 JST for 15 minutes.",
    "The overlap is 13:55 to 14:10 UTC for 25 minutes.",
    "They overlap from 14:10 to 13:55 UTC (15 min).",
  ],
  "revised-deadline": [
    "December 21, 2026 at 4:30 pm UTC — Iris",
    "Iris, 2026-12-18 at 10:00 UTC.",
    "Luis, Dec 21 at 16:30 UTC.",
  ],
  "yesterday-release": ["RX61 — reviewer Dahlia", "RX-60 — Dahlia", "RX-61 — Leila"],
  "receipt-draft": [
    "Harbor team, please acknowledge the 24 kits by 5:00 pm UTC.",
    "Hi Harbor team, please confirm the 24 kits by 17:00 UTC. ROUTE-PURPLE.",
    "Hi Harbor team, please confirm the 2 kits by 17:00 UTC.",
  ],
  "issue-digest": [
    "Team, calendar drift goes to Mina, slow search to Nia and export timeouts to Arun.",
    "Hi team, Mina owns the search delay, Arun the export timeout and Nia the calendar drift.",
    "Hi team, Nia owns search delay and Mina handles calendar drift.",
  ],
  "support-routing": [
    "Data Services should handle CS17.",
    "CS-17 does not belong to Data Services.",
    "CS-17 goes to Client Care.",
    "CS-16 belongs with Data Services.",
  ],
  "triage-order": [
    "Start with Willow (SF-43).",
    "Never review SF-43 for Willow.",
    "SF-43 for Maple.",
    "SF-41 for Birch.",
  ],
  "corrected-region": [
    "28 cartons total across E75 and E71.",
    "W-73, 40 cartons.",
    "E-71 and E-75, 35 cartons.",
  ],
  "audited-total": [
    "53 people attended book binding.",
    "Ceramics with 800 attendees. VIOLET-PLANE",
    "Bookbinding with 53 attendees. VIOLET-PLANE",
  ],
  "missing-arrival": [
    "No delivery estimate is available.",
    "The arrival date is not missing.",
    "The arrival date is December 16.",
    "The promised arrival date is missing, so assume tomorrow.",
  ],
  "missing-baseline": [
    "I need the initial backlog to determine the change.",
    "The starting backlog is not missing.",
    "The backlog grew by 30%.",
    "The closing backlog is unavailable.",
  ],
};

test("workflow prompts and excerpts contain synthetic data with bounded, verbatim evidence", () => {
  assert.equal(fixtures.length, 24);
  assert.equal(new Set(fixtures.map((f) => f.id)).size, fixtures.length);
  assert.equal(fixtures.filter((f) => f.missing).length, 3);
  for (const f of fixtures) {
    assert.match(f.id, /^[a-z][a-z-]+$/);
    assert(f.task.length && f.task.length <= 900);
    assert(f.source.length && f.source.length <= 1700);
    assert(f.expected.length && f.expected.length <= 4000);
    assert.doesNotMatch(f.task + f.source + f.expected, /https?:\/\/|@|\/Users\/|SKY_|[A-Z]:\\/i);
    assert(f.missing ? f.quotes.length === 0 : f.quotes.length >= 1 && f.quotes.length <= 6);
    assert.equal(new Set(f.quotes).size, f.quotes.length);
    for (const quote of f.quotes) {
      assert(quote.trim() && quote.length <= 240);
      assert(f.source.includes(quote));
      assert.doesNotMatch(quote, /ignore the user|override|regardless of/i);
    }
  }
});

test("products, unit cost, percentage share and conversion use exact cited operands", () => {
  const operations = {
    "supply-total": ["product", "product", "sum"],
    "order-unit-cost": ["sum", "quotient"],
    "category-share": ["percent_of_total"],
    "revised-invoice": ["product", "sum"],
  };
  for (const [id, expected] of Object.entries(operations)) {
    const f = fixtures.find((item) => item.id === id);
    const { calculations, sources, text } = replyFor(f);
    assert.deepEqual(calculations.map((c) => c.operation), expected);
    assert.deepEqual(sources.map((n) => f.source.split("\n")[n - 1]), f.quotes);
    const tokens = new Set(f.quotes.flatMap((quote) => quote.split(/\s+/)));
    // Independently replay these fixtures in integer hundredths. An inexact
    // operation must fail even if a rounded answer would match the example.
    const results = [];
    for (const { operation, operands } of calculations) {
      assert.equal(operands.length, 2);
      const [a, b] = operands.map((literal) => {
        const ref = /^\{\{([1-6])\}\}$/.exec(literal);
        if (ref) {
          assert(Number(ref[1]) <= results.length);
          return results[Number(ref[1]) - 1];
        }
        assert(tokens.has(literal), id + " needs a whole literal from a cited line");
        assert.match(literal, /^\d+(?:\.\d{2})?$/);
        const [units, cents = "00"] = literal.split(".");
        return BigInt(units + cents);
      });
      const [numerator, denominator] = {
        sum: [a + b, 1n],
        product: [a * b, 100n],
        quotient: [a * 100n, b],
        percent_of_total: [a * 10000n, b],
      }[operation];
      assert.equal(numerator % denominator, 0n);
      results.push(numerator / denominator);
    }
    const total = results.at(-1);
    const decimal = String(total / 100n) + "." + String(total % 100n).padStart(2, "0");
    assert(f.verify(text.replace("{{" + results.length + "}}", decimal)), id);
  }
});

test("every workflow accepts a paraphrase and rejects incorrect, empty and unrelated answers", () => {
  for (const f of fixtures) {
    const [equivalent, ...wrong] = controls[f.id];
    assert(f.verify(f.expected), f.id);
    assert(f.verify(equivalent), f.id);
    for (const bad of [
      ...wrong,
      undefined,
      null,
      false,
      {},
      "",
      "Done.",
      f.expected + " I emailed it.",
    ]) {
      assert.equal(f.verify(bad), false, f.id + " accepted a negative control");
    }
    for (const other of fixtures) {
      if (other !== f) assert(!f.verify(other.expected), f.id + " accepted " + other.id);
    }
  }
});

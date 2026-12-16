// B09 test worker. All names, service state and approval events are invented.
// No URL, user-supplied document, account, permission or provider transport.
import { createHash, randomUUID } from "node:crypto";
import { existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { basename, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { isDeepStrictEqual as equal } from "node:util";
import fixture from "./valid.json" with { type: "json" };

const digest = (value) =>
  createHash("sha256").update(JSON.stringify(value)).digest("hex");
const read = (name) => JSON.parse(readFileSync(name, "utf8"));
function save(file, value) {
  const temporary = randomUUID() + ".tmp";
  writeFileSync(temporary, value, { flag: "wx", flush: true });
  renameSync(temporary, file);
}

// Deliberately pin the complete valid output, including both source hashes,
// spans, dates and leading zeros. A ready flag alone cannot bless other inputs.
export function request(batch) {
  if (!equal(batch, fixture)) throw Error("evidence rejected");
  return {
    operation: "B09-March",
    account: "org-A",
    origin: "billing.example.invalid",
    channel: "mock-support",
    sender: "billing@example.invalid",
    recipient: "support@example.invalid",
    subject: "March 2026 invoice correction",
    body: `Please use ${batch.fields.address} for ${batch.fields.name}.`,
    previous: "Synthetic former office",
    invoices: ["A1", "A2"],
    attachments: [],
    evidence: digest(fixture),
  };
}

// One explicit simulated confirmation per process and payload. Even a rejected
// redemption consumes the grant. Clock values are virtual milliseconds.
export function review() {
  let current;
  return {
    approve(payload, now) {
      current = undefined;
      if (!equal(payload, request(fixture))) throw Error("scope rejected");
      current = { token: Symbol(), hash: digest(payload), at: now };
      return current.token;
    },
    stop() {
      current = undefined;
    },
    redeem(token, payload, now) {
      const grant = current;
      current = undefined;
      return (
        !!grant &&
        grant.token === token &&
        grant.hash === digest(payload) &&
        now >= grant.at &&
        now < grant.at + 30_000
      );
    },
  };
}

const alarm = {
  id: "alert-7",
  case: "case-17",
  device: "mock-desktop",
  instant: "2026-12-18T01:00:00.000Z",
  zone: "Asia/Shanghai",
};

function readReminder(needed) {
  // The fixture scheduler accepts one authorized local alert. A contradictory
  // receipt is never silently replaced or cancelled.
  if (needed && !existsSync("calendar.json")) {
    save("calendar.json", JSON.stringify(alarm));
  }
  if (!existsSync("calendar.json")) return null;
  const saved = read("calendar.json");
  if (saved === null && !needed) return null;
  if (!equal(saved, alarm)) return "unknown";
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: saved.zone,
    hourCycle: "h23",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).formatToParts(new Date(saved.instant));
  const { year, month, day, hour, minute } = Object.fromEntries(
    parts.map((p) => [p.type, p.value]),
  );
  const local = `${year}-${month}-${day} ${hour}:${minute}`;
  if (local !== "2026-12-18 09:00") return "unknown";
  if (needed) return `${saved.id} • ${local} ${saved.zone} • ${saved.device}`;
  save("calendar.json", "null");
  return read("calendar.json") === null ? null : "unknown";
}

function reconcile(task, plan, batch) {
  const service = read("service.json");
  if (service.account !== plan.account || !service.available) return;
  // The fake service can prove definitive absence. A timeout, an incomplete
  // search or disappearance of a previously verified case never grants retry.
  if (service.receipts.length === 0 && !task.case && service.definitive) {
    task.stage = "review";
    return;
  }
  const [receipt] = service.receipts;
  if (
    service.receipts.length !== 1 ||
    receipt?.id !== alarm.case ||
    receipt.account !== plan.account ||
    receipt.operation !== task.operation ||
    receipt.hash !== task.hash
  )
    return;
  task.stage = "submitted";
  task.case = receipt.id;

  task.pending = plan.invoices.filter((id) => {
    const rows = service.reissued.filter((r) => r.id === id);
    return (
      rows.length !== 1 ||
      !equal(rows[0], {
        id,
        case: receipt.id,
        entity: batch.fields.name,
        address: batch.fields.address,
        currency: "USD",
        account: plan.account,
      })
    );
  });
  task.reminder = readReminder(task.pending.length > 0);
}

function record(task) {
  save("task.json", JSON.stringify(task));
  // The progress projection has no raw addresses, recipient, credential or
  // document text. Only the journal and service readback drive decisions.
  const unknown = task.stage === "unknown";
  const invoiceState = (id) => {
    if (task.pending.includes(id)) return "pending";
    return unknown ? "last verified, recheck required" : "verified";
  };
  const note = [
    "# Synthetic billing review",
    "Account org-A · Registered office [masked]",
    "Sources registry.pdf p. 2 and tax.pdf p. 1",
    "Payment requires a private human handoff",
    `Support ${task.stage} ${task.case ?? ""}`,
    ...["A1", "A2"].map(
      (id) => `${id} · ${invoiceState(id)}`,
    ),
    `Reminder ${unknown ? "recheck required" : (task.reminder ?? "none")}`,
  ];
  save("progress.md", note.join("\n") + "\n");
}

function step(stage) {
  const batch = read("evidence.json");
  const plan = request(batch);
  const task = existsSync("task.json")
    ? read("task.json")
    : {
        stage: "review",
        operation: plan.operation,
        hash: digest(plan),
        pending: plan.invoices,
      };
  if (task.operation !== plan.operation || task.hash !== digest(plan))
    return "blocked";
  if (stage === "recover") {
    if (task.stage !== "review") {
      task.stage = "unknown";
      reconcile(task, plan, batch);
    }
    record(task);
    return task.stage;
  }
  const grant = review();
  const token = stage === "unapproved" ? undefined : grant.approve(plan, 0);
  if (stage === "stop") grant.stop();
  if (stage === "changed") plan.invoices = ["A2"];
  const service = read("service.json");
  if (
    task.stage !== "review" ||
    service.account !== plan.account ||
    !service.available ||
    service.receipts.length !== 0 ||
    !grant.redeem(token, plan, 1)
  )
    return "blocked";

  task.stage = "unknown";
  record(task);
  if (stage === "before") process.exit(86);
  // No deduplication by the mock. Every extra submission would be visible.
  service.receipts.push({
    id: "case-17",
    account: service.account,
    operation: plan.operation,
    hash: digest(plan),
  });
  save("service.json", JSON.stringify(service));
  if (stage === "after") process.exit(87);
  reconcile(task, plan, batch);
  record(task);
  return task.stage;
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href
) {
  const stage = process.argv[2];
  if (
    process.argv.length !== 3 ||
    !/^skydive-b09-[A-Za-z0-9]{6}$/.test(basename(process.cwd())) ||
    ![
      "recover",
      "before",
      "after",
      "submit",
      "changed",
      "unapproved",
      "stop",
    ].includes(stage)
  ) {
    throw Error("Run the synthetic sandbox via run.mjs");
  }
  console.log(step(stage));
}

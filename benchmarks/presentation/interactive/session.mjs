// Node owns the authoritative snapshot, cancellation sequence and export
// capability. The preview never supplies an object, edit or filesystem path.
import { isDeepStrictEqual } from "node:util";

const integer = Number.isSafeInteger;
const positive = (n) => integer(n) && n > 0;
function check(condition) {
  if (!condition) throw Error("Invalid native receipt");
}

// Do not forward arbitrary fields from a host reply into the browser.
function projection(state, palettes) {
  const { revision, selected, pending, paused, unresolved, pages, palette = "harbor" } = state;
  check(typeof palette === "string" && Object.hasOwn(palettes, palette));
  check(
    integer(revision) &&
      revision >= 0 &&
      integer(pending) &&
      pending >= 0 &&
      typeof paused === "boolean" &&
      typeof unresolved === "boolean" &&
      Array.isArray(pages) &&
      pages.length + pending <= 32 &&
      (pages.length ? pages.some((p) => p.id === selected) : selected === null),
  );
  return {
    revision,
    selected,
    pending,
    paused,
    unresolved,
    palette,
    pages: pages.map(({ id, objects }) => {
      check(positive(id) && Array.isArray(objects));
      return {
        id,
        objects: objects.map(({ id, kind, x, y, width, height, text, points, labels, values }) => {
          check(
            positive(id) &&
              integer(x) &&
              integer(y) &&
              positive(width) &&
              positive(height) &&
              x >= 0 &&
              y >= 0 &&
              x + width <= 1280 &&
              y + height <= 720,
          );
          const box = { id, kind, x, y, width, height };
          if (kind === "chart") {
            check(
              Array.isArray(labels) &&
                labels.length > 0 &&
                labels.length <= 12 &&
                labels.every((s) => typeof s === "string") &&
                Array.isArray(values) &&
                values.length === labels.length &&
                values.every(integer),
            );
            return { ...box, labels, values };
          }
          check(
            ["title", "caption", "body"].includes(kind) &&
              typeof text === "string" &&
              positive(points) &&
              points <= 144,
          );
          return { ...box, text, points };
        }),
      };
    }),
  };
}

function approvedPath(file) {
  check(typeof file === "string");
  const path = file.replaceAll("\\", "/");
  check(/^[\w ./-]+\.pptx$/i.test(path) && path.split("/").every((s) => s && s !== ".." && s !== "."));
  return path;
}

export function createSession(host, save, initial, palettes, update) {
  let current = structuredClone(initial);
  let state = projection(current, palettes);
  let active, draining, queued, saving;
  let closed = false,
    locked = false,
    sequence = 0,
    lastRequest = 0;
  let message = "",
    rejected = null,
    file = null;
  const exported = new Set();
  const history = [];
  const exportable = () =>
    !closed &&
    !active &&
    !draining &&
    !queued &&
    !saving &&
    !locked &&
    !state.unresolved &&
    !state.paused &&
    !state.pending &&
    state.pages.length > 0 &&
    !exported.has(state.revision);

  function publish() {
    if (closed) return;
    return update({
      sequence: ++sequence,
      state,
      active: !!active,
      stopping: !!draining,
      queued: !!queued,
      saving: !!saving,
      locked: locked || state.unresolved,
      exportable: exportable(),
      message,
      rejected,
      file,
      history: [...history],
    });
  }

  function accept(snapshot) {
    const next = projection(snapshot, palettes);
    check(next.revision >= state.revision);
    if (next.revision === state.revision) {
      // Pausing may retire an unfinished sequence without changing content.
      check(
        isDeepStrictEqual(next.pages, state.pages) &&
          next.pending === state.pending &&
          next.palette === state.palette &&
          next.selected === state.selected &&
          current.goal === snapshot.goal,
      );
    } else file = null;
    current = structuredClone(snapshot);
    state = next;
  }

  function failClosed() {
    locked = true;
    message = "Couldn’t confirm the latest revision. Close this trial before continuing.";
  }

  function begin(job) {
    active = job;
    message = state.pages.length ? "Considering your change…" : "Planning the slides…";
    rejected = null;
    job.done = run(job);
  }

  async function run(job) {
    try {
      await publish();
      if (active !== job || closed) return;
      let observed = 0;
      const result = await host.request(job.task, undefined, {
        stepDelay: 900,
        async observe({ state: next, edit, revision }) {
          if (active !== job || closed) return;
          check(revision === next.revision && revision === state.revision + 1 && next.unresolved === false);
          accept(next);
          observed++;
          const page = state.pages.find((p) => p.id === state.selected);
          const obj = page?.objects.find((o) => o.id === edit?.object);
          history.push({
            revision,
            op: edit?.op,
            number: state.pages.indexOf(page) + 1,
            kind: obj?.kind,
            points: obj?.points,
            palette: state.palette,
          });
          if (history.length > 8) history.shift();
          message = state.pending && !state.paused ? "Building the next slide…" : "Checking the result…";
          await publish();
        },
      });
      if (active !== job || closed) return;
      check(!result.interrupted && result.steps === observed && result.state.revision === state.revision);
      accept(result.state);
      if (typeof result.clarification === "string" && result.clarification.trim()) {
        message = result.clarification;
        rejected = job.id;
      } else {
        check(observed > 0);
        message = state.paused ? "Change verified. The remaining slides are paused." : "Changes verified.";
      }
    } catch {
      if (active !== job || closed) return;
      try {
        const latest = await host.snapshot();
        if (active !== job || closed) return;
        accept(latest);
        rejected = job.id;
        message = "Couldn’t complete this request. Check the current draft before trying again.";
      } catch {
        if (active === job) failClosed();
      }
    } finally {
      if (active === job) {
        active = null;
        await publish();
      }
    }
  }

  function interrupt() {
    if (!active) return;
    const old = active;
    active = null;
    // Abort immediately, including while the model or step delay is pending.
    // Do not start another turn until the previous bridge has released it.
    const stopped = host.stop();
    message = "Stopping…";
    draining = (async () => {
      try {
        const [receipt, previous] = await Promise.allSettled([stopped, old.done]);
        check(receipt.status === "fulfilled" && previous.status === "fulfilled");
        accept(receipt.value);
        const latest = await host.snapshot();
        check(isDeepStrictEqual(latest, current));
        message = "Stopped. The last verified draft is shown.";
      } catch {
        failClosed();
      } finally {
        draining = null;
        const next = queued;
        queued = null;
        if (next && !closed && !locked && !state.unresolved && next.revision === state.revision) {
          begin(next);
        } else {
          if (next) {
            rejected = next.id;
            if (!locked)
              message = "The draft changed while stopping. Check it before sending your correction.";
          }
          await publish();
        }
      }
    })();
  }

  async function write() {
    const revision = state.revision;
    try {
      const fresh = await host.snapshot();
      if (closed) return;
      if (!isDeepStrictEqual(current, fresh)) {
        failClosed();
        return;
      }
      // A missing result is not permission to issue the file write again.
      exported.add(revision);
      const result = await save(structuredClone(current));
      file = approvedPath(result.file);
      message = "Export verified.";
    } catch {
      message = "Couldn’t verify the export. Check local results before making another change.";
    } finally {
      saving = null;
      await publish();
    }
  }

  function dispatch(input) {
    if (closed || !input || typeof input !== "object" || saving) return false;
    if (input.type === "stop" && Object.keys(input).length === 1) {
      if (queued) rejected = queued.id;
      queued = null;
      interrupt();
      void publish();
      return true;
    }
    if (locked || state.unresolved || input.revision !== state.revision) return false;
    if (input.type === "export" && Object.keys(input).length === 2 && exportable()) {
      message = "Writing and reopening the local file…";
      saving = write();
      void publish();
      return true;
    }
    if (
      input.type !== "submit" ||
      Object.keys(input).length !== 4 ||
      !positive(input.id) ||
      typeof input.task !== "string" ||
      !input.task.trim() ||
      input.task.length > 4096 ||
      queued ||
      input.id <= lastRequest
    )
      return false;
    lastRequest = input.id;
    const job = { task: input.task, id: input.id, revision: input.revision };
    if (active || draining) {
      queued = job;
      interrupt();
      void publish();
    } else begin(job);
    return true;
  }

  async function close() {
    closed = true;
    queued = null;
    interrupt();
    await Promise.allSettled([draining, saving]);
  }
  return { publish, dispatch, close };
}

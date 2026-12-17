// A sample count controls reproducibility, not spending. Repeat the fixtures
// in order, even when a run spans several complete passes.
export function schedule(options, suite, ci = !!process.env.CI) {
  if (!suite.length) throw Error("Choose a nonempty test suite.");
  const live = options.live !== undefined;
  if (live && ci) throw Error("Hosted probes are disabled in CI.");
  if (options.model !== undefined && (!live || !/^[\w.-]{1,96}$/.test(options.model)))
    throw Error("Use a Kie model identifier only with --live.");
  if (options.effort !== undefined && (!live || !["low", "minimal"].includes(options.effort)))
    throw Error("Choose low or minimal effort for a hosted probe.");
  const all = !live || options.live === "all";
  const count = all ? suite.length : Number(options.live);
  if (!Number.isSafeInteger(count) || count < 1 || (!all && String(count) !== options.live))
    throw Error("Use --live all or a positive decimal request count.");
  const concurrency = live ? Math.min(3, count) : 1;
  function* worker(id) {
    for (let i = id; i < count; i += concurrency)
      yield { fixture: suite[i % suite.length], sample: i + 1 };
  }
  return { live, count, concurrency, worker };
}

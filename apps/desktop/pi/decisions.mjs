import catalog from "./catalog.json" with { type: "json" };

// Reduce the provider's vocabulary as the current Pi transcript changes.
// User language never selects a profile. It is interpreted by the model.
export function decisionsFor({ scope, canInspect, canStep }, checks, receipt) {
  const profile = checks.length ? "checked" : receipt != null && scope !== "launch" ? "progress" : scope;
  if ((profile !== scope && !["task", "visual_task"].includes(scope)) || !Object.hasOwn(catalog.profiles, profile))
    throw Error("Unexpected planning scope");
  const decisions = catalog.profiles[profile].decisions.filter((name) => {
    if (name === "inspect_control") return canInspect && checks.length < 3;
    if (name === "window_step") return canStep;
    return true;
  });
  return { profile, decisions };
}

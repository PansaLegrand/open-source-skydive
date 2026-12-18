// Executed only in an isolated main-frame world. The native host supplies
// values as data arguments, never as source code. No page text leaves Chrome.
(function (host, query, action, expected, resultPath, resultKey) {
  "use strict";
  const visible = e => {
    const box = e.getBoundingClientRect();
    const style = getComputedStyle(e);
    return box.width > 3 && box.height > 3 && box.bottom > 0 && box.top < innerHeight &&
      box.right > 0 && box.left < innerWidth && style.visibility === "visible" && +style.opacity > 0;
  };
  if (location.origin !== "https://" + host || document.visibilityState !== "visible" || window !== top)
    return null;
  if (document.querySelector('input[type=password], input[autocomplete=one-time-code]') ||
      [...document.querySelectorAll('dialog[open], [aria-modal=true]')].some(visible))
    return null;
  if (!document.hasFocus())
    return { error: "unfocused" };
  const fields = [...document.querySelectorAll("input")].filter(e =>
    (e.type === "text" || e.type === "search") && e.form && !e.disabled && !e.readOnly &&
    visible(e) && (e.type === "search" || e.getAttribute("role") === "searchbox" ||
      e.getAttribute("role") === "combobox" || e.closest('search,[role="search"]')));
  if (fields.length !== 1) return null;
  const input = fields[0], form = input.form;
  const rect = input.getBoundingClientRect();
  const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
  if ((hit !== input && !(hit && input.contains(hit))) ||
      form.method !== "get" || !form.hasAttribute("action") || !/^[a-zA-Z_][a-zA-Z0-9_-]{0,63}$/.test(input.name) ||
      !["", "_self"].includes(form.target) || !["on", "off", "list", ""].includes(input.autocomplete))
    return null;
  const target = new URL(form.action);
  if (target.origin !== location.origin || target.username || target.password ||
      target.search || target.hash || !/^\/[a-zA-Z0-9/_-]{0,120}$/.test(target.pathname)) return null;
  const key = input.name, path = target.pathname;
  const field = { path, key };
  if (resultPath) {
    const values = new URLSearchParams(location.search);
    if (action !== "observe" || key !== resultKey || path !== resultPath || location.pathname !== path ||
        values.getAll(key).length !== 1 || values.get(key) !== query || input.value !== query)
      return null;
    // A matching URL alone is insufficient. Require rendered main content,
    // with visible, named links distinct from the search destination.
    const links = document.querySelectorAll("main a[href], [role=main] a[href]");
    for (const a of links) {
      if (visible(a) && a.origin === location.origin && a.pathname !== path &&
          (a.innerText.trim() || a.getAttribute("aria-label") || a.title)) return { ...field, state:"results" };
    }
    return null;
  }
  if (location.pathname !== "/" || location.search || location.hash) return null;
  // Pin the editable node only in the source document. The destination
  // is read-only and may replace placeholders while rendering results.
  const prior = globalThis.__skydiveField;
  if (!prior) {
    if (expected) return null;
    globalThis.__skydiveField = { input, form, path, key };
  } else if (prior.input !== input || prior.form !== form || prior.path !== path || prior.key !== key) {
    return null;
  }
  if (action === "observe") {
    if (!input.value) return { ...field, state:document.activeElement === input ? "focus" : "home" };
    return input.value === query ? { ...field, state:"fill" } : null;
  }
  if (action === "focus" && !input.value) {
    input.focus({preventScroll:true});
    return true;
  }
  if (action === "fill" && !input.value) {
    input.value = query;
    input.dispatchEvent(new InputEvent("input", { bubbles:true, inputType:"insertText", data:query }));
    return true;
  }
  return null;
})

const invoke = window.__TAURI__?.core?.invoke;
const input = document.querySelector("#request");
const button = document.querySelector("#submit");
const statusLine = document.querySelector("#result");

function status(message, error = false) {
  statusLine.textContent = message;
  statusLine.dataset.error = String(error);
}

async function submit() {
  if (button.disabled || !invoke) return;
  const text = input.value;
  button.disabled = true;
  status("Looking for the installed app…");
  try {
    const reply = await invoke("launch_application", { text });
    status(reply);
    if (text === input.value) input.value = "";
  } catch (error) {
    status(typeof error === "string" ? error : "Launch failed.", true);
  } finally {
    button.disabled = false;
  }
}

document.querySelector("form").onsubmit = (event) => {
  event.preventDefault();
  submit();
};
document.querySelector("#practice").onclick = async () => {
  if (!invoke) return location.assign("index.html");
  try {
    await invoke("show_practice");
  } catch {
    status("Could not open the practice editor.", true);
  }
};
window.addEventListener("focus", () => input.focus());
if (!invoke) {
  button.disabled = true;
  status("App launching requires the native desktop build.", true);
} else {
  invoke("is_smoke").then(async (enabled) => {
    if (!enabled) return;
    try {
      input.value = "open /tmp";
      await submit();
      if (statusLine.dataset.error !== "true") throw Error();
      input.value = "open notion";
      await submit();
      if (statusLine.textContent !== "Simulated notion") throw Error();
      await invoke("show_practice");
    } catch {
      await invoke("complete_smoke", { passed: false });
    }
  });
}

import { localSpeaker } from "./speech-output.js";

export function bindSpeaker({ state, $, invoke, resize }) {
  const speaker = localSpeaker(
    window.speechSynthesis,
    window.SpeechSynthesisUtterance,
    (turn, enable) => invoke("monitor_reply", { turn, enable }),
    (text) => {
      $("speaking").textContent = text;
      $("speaking").hidden = !text;
      resize();
    },
    (turn, text, listen, lang) =>
      state?.session?.capabilities?.platform === "macos" && invoke
        ? invoke("monitor_reply", { turn, enable: true, listen, text, lang })
        : Promise.resolve(false),
  );
  $("spoken-reply").onchange = () => {
    $("barge-in").disabled = !$("spoken-reply").checked;
    if ($("barge-in").disabled) {
      $("barge-in").checked = false;
      speaker.cancel();
    }
  };
  $("barge-in").onchange = () => speaker.cancel();
  window.addEventListener("pagehide", () => speaker.cancel());

  return speaker;
}

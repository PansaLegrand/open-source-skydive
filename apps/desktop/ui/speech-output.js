// Never let a system default silently substitute a network voice.
export function localSpeaker(engine, Utterance, monitor, describe, nativeSpeak = null) {
  let active, generation = 0;
  function cancel(turn) {
    if (turn !== undefined && active?.turn !== turn) return;
    ++generation;
    const old = active;
    active = null;
    if (!old) return;
    clearTimeout(old.timer);
    engine?.cancel?.();
    if (old.listen || old.native) void monitor(old.turn, false).catch(() => {});
    describe("");
  }
  async function speak(turn, text, listen, language) {
    cancel();
    if (typeof text !== "string" || !text.trim()) return false;
    const clipped = Array.from(text.trim()).slice(0, 320).join("");
    const id = ++generation;
    active = { turn, listen, native: false, timer: setTimeout(() => cancel(turn), 24000) };
    try {
      if (nativeSpeak) {
        if (listen) describe("Local mic · listening for interruption");
        const ok = await nativeSpeak(turn, clipped, !!listen, language || "").catch(() => false);
        if (id !== generation) {
          void monitor(turn, false).catch(() => {});
          return false;
        }
        if (ok) {
          active.native = true;
          if (!listen) {
            clearTimeout(active.timer);
            active.timer = setTimeout(
              () => {
                if (id === generation) {
                  active = null;
                  describe("");
                }
              },
              Math.min(24000, Math.max(2600, clipped.length * 75)),
            );
          }
          describe(listen ? "Speaking · local mic on" : "Speaking on device");
          return true;
        }
      }
      if (!engine || !Utterance) {
        if (id === generation) cancel(turn);
        return false;
      }
      let all = engine.getVoices();
      if (!all.length && typeof engine.addEventListener === "function") {
        await new Promise((resolve) => {
          const done = () => {
            engine.removeEventListener?.("voiceschanged", done);
            resolve();
          };
          engine.addEventListener("voiceschanged", done);
          setTimeout(done, 250);
        });
        if (id !== generation) return false;
        all = engine.getVoices();
      }
      const voices = all.filter((v) => v.localService === true);
      const preferred = language?.split("-")[0]?.toLowerCase();
      const voice =
        voices.find((v) => v.lang.toLowerCase().split("-")[0] === preferred) ??
        voices.find((v) => v.default) ??
        voices[0];
      if (!voice) {
        if (id === generation) active = null;
        describe("No local voice available.");
        return false;
      }
      if (listen) {
        describe("Local mic · listening for interruption");
        const ready = await monitor(turn, true);
        if (id !== generation) return false;
        if (!ready) {
          cancel(turn);
          return false;
        }
      }
      const utterance = new Utterance(clipped);
      utterance.voice = voice;
      utterance.lang = voice.lang;
      utterance.onend = utterance.onerror = () => {
        if (id === generation) cancel(turn);
      };
      describe(listen ? "Speaking · local mic on" : "Speaking on device");
      engine.speak(utterance);
      return true;
    } catch {
      if (id === generation) cancel(turn);
      return false;
    }
  }
  return { speak, cancel };
}

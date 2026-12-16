// Never let a system default silently substitute a network voice.
export function localSpeaker(engine, Utterance, monitor, describe) {
  let active, generation = 0;
  function cancel(turn) {
    if (turn !== undefined && active?.turn !== turn) return;
    ++generation;
    const old = active;
    active = null;
    if (!old) return;
    clearTimeout(old.timer);
    engine.cancel();
    if (old.listen) void monitor(old.turn, false).catch(() => {});
    describe("");
  }
  async function speak(turn, text, listen, language) {
    cancel();
    if (!engine || !Utterance || typeof text !== "string" || !text.trim()) return false;
    const voices = engine.getVoices().filter(v => v.localService === true);
    const preferred = language?.split("-")[0]?.toLowerCase();
    const voice = voices.find(v => v.lang.toLowerCase().split("-")[0] === preferred) ??
      voices.find(v => v.default) ?? voices[0];
    if (!voice) { describe("No local voice available."); return false; }
    const id = ++generation;
    active = { turn, listen, timer: setTimeout(() => cancel(turn), 24000) };
    try {
      if (listen) {
        describe("Local mic · listening for interruption");
        const ready = await monitor(turn, true);
        if (id !== generation) return false;
        if (!ready) { cancel(turn); return false; }
      }
      const utterance = new Utterance(Array.from(text).slice(0,320).join(""));
      utterance.voice = voice;
      utterance.lang = voice.lang;
      utterance.onend = utterance.onerror = () => { if (id === generation) cancel(turn); };
      describe(listen ? "Speaking · local mic on" : "Speaking on device");
      engine.speak(utterance);
      return true;
    } catch {
      if (id === generation) cancel(turn);
      return false;
    }
  }
  return {speak, cancel};
}

// Compile alongside LocalSpeech.swift without an app bundle or entitlements.
// No hardware, speech or microphone authorization requests are allowed here.
import Foundation

private struct Candidate: SpeechCandidate {
  let locale: Locale
  let supportsOnDeviceRecognition: Bool
  let isAvailable: Bool
  var tag: String? { EnglishSpeech.tag(locale.identifier) }
}

private func checkEnglishSelection() {
  let tags = EnglishSpeech.candidates(
    preferred: ["fr-FR", "en_GB", "en-Latn-AU", "en_GB", "zh-CN"],
    supported: ["fr-FR", "en-IN", "en-CA", "en-US", "en-AU", "en-GB", "en_GB"])
  precondition(tags == ["en-GB", "en-AU", "en-US", "en-CA", "en-IN"])
  precondition(EnglishSpeech.candidates(preferred: ["fr-FR"], supported: ["fr-FR"]).isEmpty)
  precondition(EnglishSpeech.tag("en") == nil && EnglishSpeech.tag("en_001") == nil)
  precondition(EnglishSpeech.tag("en_GB@calendar=gregorian") == "en-GB")

  // A recognizer that is online-only, busy, or silently substituted by the
  // system cannot advertise offline support for the requested language.
  func choose(local: Set<String>, busy: Set<String> = []) -> (recognizer: Candidate?, status: Int32) {
    EnglishSpeech.select(tags) { locale in
      guard let tag = EnglishSpeech.tag(locale.identifier) else { return nil }
      return Candidate(locale: locale, supportsOnDeviceRecognition: local.contains(tag),
                       isAvailable: !busy.contains(tag))
    }
  }
  let preferred = choose(local: ["en-US", "en-GB"])
  precondition(preferred.status == 0 && preferred.recognizer?.tag == "en-GB")
  let alternate = choose(local: ["en-AU", "en-GB"], busy: ["en-GB"])
  precondition(alternate.status == 0 && alternate.recognizer?.tag == "en-AU")
  precondition(choose(local: ["en-CA"]).recognizer?.tag == "en-CA")
  precondition(choose(local: ["en-GB"], busy: ["en-GB"]).status == 5)
  precondition(choose(local: []).status == 2)
  let wrong = EnglishSpeech.select(["en-GB"]) { _ in
    Candidate(locale: Locale(identifier: "fr-FR"), supportsOnDeviceRecognition: true,
              isAvailable: true)
  }
  precondition(wrong.recognizer == nil && wrong.status == 2)
  let rejected = EnglishSpeech.select(["fr-FR"]) { _ -> Candidate? in
    preconditionFailure("A non-English locale reached the recognizer")
  }
  precondition(rejected.recognizer == nil)
}

@main
struct VoiceReadinessChecks {
  static func main() {
    precondition(speechCheck() == 1, "An unbundled binary cannot request speech")
    checkEnglishSelection()
    if CommandLine.arguments.contains("--probe") {
      // Optional, device-specific capability query. No audio task, permission
      // request, download or provider connection is started here.
      let choice = EnglishSpeech.discover()
      if let recognizer = choice.recognizer, let tag = EnglishSpeech.tag(recognizer.locale.identifier) {
        precondition(choice.status == 0 && recognizer.supportsOnDeviceRecognition && recognizer.isAvailable)
        print("Available on-device English speech locale: \(tag)")
      } else if choice.status == 5 {
        print("On-device English recognition is temporarily unavailable.")
      } else {
        precondition(choice.status == 2)
        print("No on-device English recognizer. Check System Settings → Keyboard → Dictation → Languages.")
      }
    }
    let slot = TranscriptSlot()
    var bytes = [UInt8](repeating: 0, count: 128)
    var final: UInt8 = 0
    slot.publish("select", final: false)
    precondition(slot.poll(&bytes, 128, &final) == 6 && final == 0)
    slot.publish("select Blue Report", final: true)
    slot.publish("undo", final: true)
    let n = slot.poll(&bytes, 128, &final)
    precondition(n > 0 && final == 1)
    precondition(String(decoding: bytes.prefix(Int(n)), as: UTF8.self) == "select Blue Report")
    precondition(slot.poll(&bytes, 128, &final) == 0)
    let speech = "kAFAssistantErrorDomain"
    for noSpeech in [nil, NSError(domain: speech, code: 1110)] {
      let old = TranscriptSlot()
      old.publish("  ", final: false)
      precondition(old.poll(&bytes, 128, &final) == 0 && final == 0)
      old.publish("open", final: false)
      old.publish(noSpeech == nil ? " \t\n " : nil, final: noSpeech == nil, error: noSpeech)
      precondition(old.poll(&bytes, 128, &final) == -2 && final == 0)
      let next = TranscriptSlot()
      next.publish("narrower", final: true)
      old.publish("open the wrong window", final: true)
      old.publish(nil, final: false, error: NSError(domain: speech, code: 1700))
      precondition(old.poll(&bytes, 128, &final) == 0)
      let count = next.poll(&bytes, 128, &final)
      precondition(count == 8 && final == 1)
      precondition(String(decoding: bytes.prefix(Int(count)), as: UTF8.self) == "narrower")
    }
    for (domain, code) in [(speech, 1101), (speech, 1107), (speech, 1700),
                           ("kLSRErrorDomain", 301), ("other", 1110)] {
      let failed = TranscriptSlot()
      failed.publish("select", final: false)
      failed.publish("", final: true, error: NSError(domain: domain, code: code))
      failed.publish("stale", final: true)
      precondition(failed.poll(&bytes, 128, &final) == -1 && final == 0)
    }
    let oversized = TranscriptSlot()
    oversized.publish(String(repeating: "é", count: 1025), final: true)
    precondition(oversized.poll(&bytes, 128, &final) == -1)
    let short = TranscriptSlot()
    short.publish("Stop", final: true)
    precondition(short.poll(&bytes, 2, &final) == -1)
    print("Verified speech preflight, transcript delivery, no-speech recovery and errors without capture.")
  }
}

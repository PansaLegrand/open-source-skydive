// Compile alongside LocalSpeech.swift without an app bundle or entitlements.
// No hardware, speech or microphone authorization requests are allowed here.
import Foundation

@main
struct VoiceReadinessChecks {
  static func main() {
    precondition(speechCheck() == 1, "An unbundled binary cannot request speech")
    let slot = TranscriptSlot()
    var bytes = [UInt8](repeating: 0, count: 128)
    var final: UInt8 = 0
    slot.publish("select", final: false, error: false)
    precondition(slot.poll(&bytes, 128, &final) == 6 && final == 0)
    slot.publish("select Blue Report", final: true, error: false)
    slot.publish("undo", final: true, error: false)
    let n = slot.poll(&bytes, 128, &final)
    precondition(n > 0 && final == 1)
    precondition(String(decoding: bytes.prefix(Int(n)), as: UTF8.self) == "select Blue Report")
    precondition(slot.poll(&bytes, 128, &final) == 0)
    let failed = TranscriptSlot()
    failed.publish("select", final: false, error: false)
    failed.publish(nil, final: false, error: true)
    precondition(failed.poll(&bytes, 128, &final) == -1)
    print("Verified speech preflight and transcript delivery without audio capture.")
  }
}

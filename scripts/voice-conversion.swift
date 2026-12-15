// Synthetic PCM regression. Does not instantiate AVAudioEngine or ask for permission.
// Build on macOS with:
// swiftc -swift-version 5 -parse-as-library apps/desktop/src-tauri/src/voice/Microphone.swift scripts/voice-conversion.swift -o .local/voice-check
import AVFoundation
import Foundation

private final class Collector {
  var frames = [[Int16]]()
}

private func take(_ ctx: UnsafeMutableRawPointer, _ audio: UnsafePointer<Int16>) {
  Unmanaged<Collector>.fromOpaque(ctx).takeUnretainedValue().frames.append(
    Array(UnsafeBufferPointer(start: audio, count: 320)))
}

@main
struct Check {
  static func main() {
    for (rate, channels) in [(Float64(16000), UInt32(1)), (44100, 2), (48000, 1), (96000, 2)] {
      let fmt = AVAudioFormat(standardFormatWithSampleRate: rate, channels: channels)!
      let object = Collector()
      let ctx = Unmanaged.passUnretained(object).toOpaque()
      let sink = VoiceFrames(format: fmt, context: ctx, send: take)!
      var current = 0
      while current < Int(rate * 2.0) {
        let n = min(current == 0 ? 9001 : 777, Int(rate * 2.0) - current)
        let b = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: AVAudioFrameCount(n))!
        b.frameLength = b.frameCapacity
        for ch in 0..<Int(channels) {
          for j in 0..<n {
            b.floatChannelData![ch][j] = Float(
              sin(2.0 * Double.pi * 440.0 * Double(current + j) / rate) * 0.4)
          }
        }
        sink.receive(b)
        current += n
      }
      let samples = object.frames.flatMap { $0 }
      print(
        "Input:", rate, channels, "16k mono 320-sample frames:", object.frames.count, "peak:",
        samples.max() ?? 0)
      precondition((99...100).contains(object.frames.count))
      precondition(samples.allSatisfy({ abs(Int($0)) < 20000 }))
      precondition(samples.max()! > 10000)
      let count = object.frames.count
      sink.invalidate()
      let b = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: 12000)!
      b.frameLength = b.frameCapacity
      sink.receive(b)
      precondition(object.frames.count == count)
    }
  }
}

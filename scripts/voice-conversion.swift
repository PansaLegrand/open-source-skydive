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

private func check(_ fmt: AVAudioFormat, first: Int, subsequent: Int) {
  let rate = fmt.sampleRate
  let channels = Int(fmt.channelCount)
  let object = Collector()
  let ctx = Unmanaged.passUnretained(object).toOpaque()
  let sink = VoiceFrames(format: fmt, context: ctx, send: take)!
  var current = 0
  var bursts = [Int]()
  while current < Int(rate * 2.0) {
    let n = min(current == 0 ? first : subsequent, Int(rate * 2.0) - current)
    let b = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: AVAudioFrameCount(n))!
    b.frameLength = b.frameCapacity
    for j in 0..<n {
      let sample = sin(2.0 * Double.pi * 440.0 * Double(current + j) / rate) * 0.4
      for ch in 0..<channels {
        if fmt.isInterleaved {
          b.int16ChannelData![0][j * channels + ch] = Int16(sample * Double(Int16.max))
        } else {
          b.floatChannelData![ch][j] = Float(sample)
        }
      }
    }
    // A 20 ms frame duration does not mean taps arrive every 20 ms.
    // Count synchronous callbacks inside a single converter invocation.
    let before = object.frames.count
    sink.receive(b)
    bursts.append(object.frames.count - before)
    current += n
  }
  let beforeSilence = object.frames.count
  // Larger input chunks can leave complete frames inside the resampler.
  // Follow the tone with 200 ms of silence in ordinary 20 ms callbacks
  // to measure the tail separately from the burst sizes above.
  let silence = AVAudioPCMBuffer(
    pcmFormat: fmt, frameCapacity: AVAudioFrameCount(rate / 50))!
  silence.frameLength = silence.frameCapacity
  for channel in UnsafeMutableAudioBufferListPointer(silence.mutableAudioBufferList) {
    memset(channel.mData!, 0, Int(channel.mDataByteSize))
  }
  for _ in 0..<10 { sink.receive(silence) }
  let samples = object.frames.flatMap { $0 }
  let repeated = bursts.dropFirst().filter { $0 > 5 }.count
  print(
    "Input", Int(rate), "Hz", channels, fmt.isInterleaved ? "interleaved Int16" : "planar Float32",
    "samples per tap", first, subsequent, "first frames", bursts[0],
    "peak burst", bursts.max()!, "later bursts above five", repeated,
    "20 ms frames before and after silence", beforeSilence, object.frames.count,
    "peak", samples.max() ?? 0)
  fflush(stdout)
  if first == 9001 { precondition((99...100).contains(beforeSilence)) }
  precondition((109...110).contains(object.frames.count))
  precondition(samples.allSatisfy({ abs(Int($0)) < 20000 }))
  precondition(samples.max()! > 10000)
  // Two seconds of 440 Hz should survive channel conversion and resampling.
  let tone = samples.prefix(32000)
  let crossings = zip(tone, tone.dropFirst()).filter { $0 <= 0 && $1 > 0 }.count
  precondition((865...885).contains(crossings))
  let lastLoud = samples.lastIndex { abs(Int($0)) > 9000 }!
  precondition((31840...32160).contains(lastLoud))
  if first == 9001 && rate <= 48000 { precondition(bursts[0] > 5) }
  if Double(subsequent) / rate > 0.1 { precondition(repeated >= 2) }
  let count = object.frames.count
  sink.invalidate()
  let b = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: 12000)!
  b.frameLength = b.frameCapacity
  sink.receive(b)
  precondition(object.frames.count == count)
}

@main
struct Check {
  static func main() {
    for (rate, channels) in [(Float64(16000), UInt32(1)), (44100, 2), (48000, 1), (96000, 2)] {
      let fmt = AVAudioFormat(standardFormatWithSampleRate: rate, channels: channels)!
      check(fmt, first: 9001, subsequent: 777)
    }
    for (rate, n) in [(Float64(44100), 4800), (48000, 5120)] {
      check(
        AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1)!,
        first: n, subsequent: n)
    }
    check(
      AVAudioFormat(
        commonFormat: .pcmFormatInt16, sampleRate: 48000,
        channels: 2, interleaved: true)!, first: 5120, subsequent: 5120)
  }
}

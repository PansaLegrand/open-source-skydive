// Opt-in desktop microphone bridge. There is no capture on SDK initialization.
import AVFoundation
import Foundation

public typealias CaptureActive = @convention(c) (UnsafeMutableRawPointer) -> Bool
public typealias FrameSink = @convention(c) (UnsafeMutableRawPointer, UnsafePointer<Int16>) -> Void

// The tap can retain the sink longer than the Rust handle. invalidate() excludes
// concurrent callbacks and disables subsequent delivery before Rust frees it.
final class VoiceFrames {
  private let converter: AVAudioConverter
  private let output: AVAudioPCMBuffer
  private let context: UnsafeMutableRawPointer
  private let send: FrameSink
  private let gate = NSLock()
  private var enabled = true
  private var frame = [Int16](repeating: 0, count: 320)
  private var count = 0

  init?(format: AVAudioFormat, context: UnsafeMutableRawPointer, send: @escaping FrameSink) {
    guard format.sampleRate > 0, format.channelCount > 0,
      let mono = AVAudioFormat(
        commonFormat: .pcmFormatInt16, sampleRate: 16000,
        channels: 1, interleaved: false),
      let converter = AVAudioConverter(from: format, to: mono),
      let output = AVAudioPCMBuffer(pcmFormat: mono, frameCapacity: 4096)
    else { return nil }
    converter.primeMethod = .none
    converter.downmix = true
    self.converter = converter
    self.output = output
    self.context = context
    self.send = send
  }

  func invalidate() {
    gate.lock()
    enabled = false
    gate.unlock()
  }

  func receive(_ buffer: AVAudioPCMBuffer) {
    gate.lock()
    defer { gate.unlock() }
    guard enabled, buffer.frameLength > 0, buffer.format == converter.inputFormat else { return }
    var pending = true
    // One input buffer may produce multiple blocks. Never signal endOfStream
    // between calls, as the converter carries its resampling state across taps.
    repeat {
      output.frameLength = 0
      var error: NSError?
      let result = converter.convert(to: output, error: &error) { _, status in
        guard pending else {
          status.pointee = .noDataNow
          return nil
        }
        status.pointee = .haveData
        pending = false
        return buffer
      }
      guard result != .error, error == nil, output.frameLength > 0,
        let audio = output.int16ChannelData?[0]
      else { return }
      var cursor = 0
      while cursor < Int(output.frameLength) {
        let length = min(320 - count, Int(output.frameLength) - cursor)
        frame.withUnsafeMutableBufferPointer { destination in
          destination.baseAddress!.advanced(by: count)
            .update(from: audio.advanced(by: cursor), count: length)
        }
        count += length
        cursor += length
        if count == 320 {
          frame.withUnsafeBufferPointer { send(context, $0.baseAddress!) }
          count = 0
        }
      }
      if result != .haveData { return }
    } while true
  }
}

private final class MicrophoneSession {
  let engine: AVAudioEngine
  let sink: VoiceFrames
  init(_ engine: AVAudioEngine, _ sink: VoiceFrames) {
    self.engine = engine
    self.sink = sink
  }
  func stop() {
    sink.invalidate()
    engine.inputNode.removeTap(onBus: 0)
    engine.stop()
  }
}

// Whisper requires only microphone consent. This check never requests it.
@_cdecl("skydive_mic_status")
public func skydiveMicStatus() -> Int32 {
  guard let reason = Bundle.main.object(forInfoDictionaryKey: "NSMicrophoneUsageDescription") as? String,
        !reason.isEmpty else { return 1 }
  switch AVCaptureDevice.authorizationStatus(for: .audio) {
  case .authorized, .notDetermined: return 0
  default: return 4
  }
}

@_cdecl("skydive_mic_start")
public func skydiveMicStart(
  _ context: UnsafeMutableRawPointer, _ send: @escaping FrameSink,
  _ active: CaptureActive, _ handle: UnsafeMutablePointer<UnsafeMutableRawPointer?>
) -> Int32 {
  handle.pointee = nil
  // Unbundled debug binaries must fail closed. Requesting protected media
  // without a usage description can cause macOS to terminate the process.
  guard
    let reason = Bundle.main.object(forInfoDictionaryKey: "NSMicrophoneUsageDescription")
      as? String,
    !reason.isEmpty
  else { return 1 }
  guard active(context) else { return 7 }
  if AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined {
    guard !Thread.isMainThread else { return 2 }
    let ready = DispatchSemaphore(value: 0)
    AVCaptureDevice.requestAccess(for: .audio) { _ in ready.signal() }
    guard ready.wait(timeout: .now() + 90) == .success else { return 3 }
  }
  guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else { return 4 }
  guard active(context) else { return 7 }
  let engine = AVAudioEngine()
  let input = engine.inputNode
  if #available(macOS 10.15, *) {
    // Enable Apple's hardware VoiceProcessingIO (AEC + AGC + noise suppression)
    // so speaker playback (e.g. YouTube audio or TTS) does not false-trigger VAD.
    // Fall back gracefully if the active audio device declines voice processing.
    try? input.setVoiceProcessingEnabled(true)
    if input.isVoiceProcessingEnabled {
      input.isVoiceProcessingBypassed = false
    }
  }
  var hardware = input.inputFormat(forBus: 0)
  var format = input.outputFormat(forBus: 0)
  if #available(macOS 10.15, *),
    input.isVoiceProcessingEnabled,
    hardware.channelCount == 0 || hardware.sampleRate <= 0
      || format.channelCount == 0 || format.sampleRate <= 0
  {
    try? input.setVoiceProcessingEnabled(false)
    hardware = input.inputFormat(forBus: 0)
    format = input.outputFormat(forBus: 0)
  }
  guard hardware.channelCount > 0, hardware.sampleRate > 0 else { return 5 }
  guard let sink = VoiceFrames(format: format, context: context, send: send) else { return 5 }
  let session = MicrophoneSession(engine, sink)
  let requested = AVAudioFrameCount(max(1, format.sampleRate / 50))
  input.installTap(onBus: 0, bufferSize: requested, format: nil) { buffer, _ in
    sink.receive(buffer)
  }
  do {
    engine.prepare()
    guard active(context) else { session.stop(); return 7 }
    try engine.start()
    guard active(context) else { session.stop(); return 7 }
    handle.pointee = Unmanaged.passRetained(session).toOpaque()
    return 0
  } catch {
    session.stop()
    return 6
  }
}

@_cdecl("skydive_mic_stop")
public func skydiveMicStop(_ handle: UnsafeMutableRawPointer) {
  Unmanaged<MicrophoneSession>.fromOpaque(handle).takeRetainedValue().stop()
}

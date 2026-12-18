// Opt-in desktop microphone bridge. There is no capture on SDK initialization.
import AVFoundation
import CoreAudio
import Foundation

public typealias CaptureActive = @convention(c) (UnsafeMutableRawPointer) -> Bool
public typealias FrameSink = @convention(c) (UnsafeMutableRawPointer, UnsafePointer<Int16>) -> Void

// The tap can retain the sink longer than the Rust handle. invalidate() excludes
// concurrent callbacks and disables subsequent delivery before Rust frees it.
final class VoiceFrames {
  private let inputFormat: AVAudioFormat
  private let monoFormat: AVAudioFormat
  private let converter: AVAudioConverter
  private var monoScratch: AVAudioPCMBuffer
  private let output: AVAudioPCMBuffer
  private let voiceProcessed: Bool
  private let context: UnsafeMutableRawPointer
  private let send: FrameSink
  private let gate = NSLock()
  private var enabled = true
  private var frame = [Int16](repeating: 0, count: 320)
  private var count = 0

  init?(
    format: AVAudioFormat, voiceProcessed: Bool,
    context: UnsafeMutableRawPointer, send: @escaping FrameSink
  ) {
    guard format.sampleRate > 0, format.channelCount > 0,
      let monoFloat = AVAudioFormat(
        commonFormat: .pcmFormatFloat32, sampleRate: format.sampleRate,
        channels: 1, interleaved: false),
      let pcm16k = AVAudioFormat(
        commonFormat: .pcmFormatInt16, sampleRate: 16000,
        channels: 1, interleaved: false),
      let converter = AVAudioConverter(from: monoFloat, to: pcm16k),
      let scratch = AVAudioPCMBuffer(pcmFormat: monoFloat, frameCapacity: 4096),
      let output = AVAudioPCMBuffer(pcmFormat: pcm16k, frameCapacity: 4096)
    else { return nil }
    converter.primeMethod = .none
    self.inputFormat = format
    self.monoFormat = monoFloat
    self.converter = converter
    self.monoScratch = scratch
    self.output = output
    self.voiceProcessed = voiceProcessed
    self.context = context
    self.send = send
  }

  func invalidate() {
    gate.lock()
    enabled = false
    gate.unlock()
  }

  // CoreAudio's AVAudioConverter.downmix outputs all zeros on DiscreteInOrder
  // multi-channel Mac mic arrays (3 ch) and VoiceProcessingIO aggregates (9 ch).
  // Downmix explicitly to 1-channel Float32 before 16 kHz resampling.
  private func downmixToMono(_ buffer: AVAudioPCMBuffer) -> Bool {
    let frames = Int(buffer.frameLength)
    let channels = Int(buffer.format.channelCount)
    guard frames > 0, channels > 0 else { return false }
    if monoScratch.frameCapacity < buffer.frameLength {
      guard let grown = AVAudioPCMBuffer(pcmFormat: monoFormat, frameCapacity: buffer.frameLength)
      else { return false }
      monoScratch = grown
    }
    guard let dst = monoScratch.floatChannelData?[0] else { return false }
    monoScratch.frameLength = buffer.frameLength

    switch buffer.format.commonFormat {
    case .pcmFormatFloat32:
      if !buffer.format.isInterleaved, let data = buffer.floatChannelData {
        if channels == 1 {
          dst.update(from: data[0], count: frames)
          return true
        }
        var peaks = [Float](repeating: 0, count: channels)
        var maxPeak: Float = 0
        var loudest = 0
        for c in 0..<channels {
          let src = data[c]
          var p: Float = 0
          for i in 0..<frames {
            let v = abs(src[i])
            if v > p { p = v }
          }
          peaks[c] = p
          if p > maxPeak {
            maxPeak = p
            loudest = c
          }
        }
        if maxPeak == 0 {
          dst.initialize(repeating: 0, count: frames)
          return true
        }
        let threshold = maxPeak * 0.25
        if voiceProcessed {
          let chosen = peaks[0] >= threshold ? 0 : loudest
          dst.update(from: data[chosen], count: frames)
          return true
        }
        var active = [Int]()
        active.reserveCapacity(channels)
        for c in 0..<channels where peaks[c] >= threshold { active.append(c) }
        let inv = 1.0 / Float(max(1, active.count))
        for i in 0..<frames {
          var sum: Float = 0
          for c in active { sum += data[c][i] }
          dst[i] = max(-1.0, min(1.0, sum * inv))
        }
        return true
      } else if buffer.format.isInterleaved, let data = buffer.floatChannelData?[0] {
        let inv = 1.0 / Float(channels)
        for i in 0..<frames {
          var sum: Float = 0
          let base = i * channels
          for c in 0..<channels { sum += data[base + c] }
          dst[i] = max(-1.0, min(1.0, sum * inv))
        }
        return true
      }
    case .pcmFormatInt16:
      if !buffer.format.isInterleaved, let data = buffer.int16ChannelData {
        let src = data[0]
        for i in 0..<frames { dst[i] = Float(src[i]) / 32768.0 }
        return true
      } else if buffer.format.isInterleaved, let data = buffer.int16ChannelData?[0] {
        for i in 0..<frames { dst[i] = Float(data[i * channels]) / 32768.0 }
        return true
      }
    default:
      break
    }
    return false
  }

  func receive(_ buffer: AVAudioPCMBuffer) {
    gate.lock()
    defer { gate.unlock() }
    guard enabled, buffer.frameLength > 0,
      buffer.format.channelCount > 0,
      abs(buffer.format.sampleRate - inputFormat.sampleRate) < 1.0,
      downmixToMono(buffer)
    else { return }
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
        return self.monoScratch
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
  let voiceProcessed: Bool
  init(_ engine: AVAudioEngine, _ sink: VoiceFrames, voiceProcessed: Bool) {
    self.engine = engine
    self.sink = sink
    self.voiceProcessed = voiceProcessed
  }
  func stop() {
    sink.invalidate()
    let input = engine.inputNode
    input.removeTap(onBus: 0)
    engine.stop()
    if voiceProcessed, #available(macOS 10.15, *) {
      try? input.setVoiceProcessingEnabled(false)
    }
    engine.reset()
  }
}

private struct AudioDevicePair: Equatable {
  let input: AudioDeviceID
  let output: AudioDeviceID
}

private let vpioGate = NSLock()
private var blockedVpioPair: AudioDevicePair?

private func currentAudioDevicePair() -> AudioDevicePair {
  var inDev = AudioDeviceID(0)
  var outDev = AudioDeviceID(0)
  var size = UInt32(MemoryLayout<AudioDeviceID>.size)
  var inAddr = AudioObjectPropertyAddress(
    mSelector: kAudioHardwarePropertyDefaultInputDevice,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain
  )
  _ = AudioObjectGetPropertyData(
    AudioObjectID(kAudioObjectSystemObject), &inAddr, 0, nil, &size, &inDev)
  size = UInt32(MemoryLayout<AudioDeviceID>.size)
  var outAddr = AudioObjectPropertyAddress(
    mSelector: kAudioHardwarePropertyDefaultOutputDevice,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain
  )
  _ = AudioObjectGetPropertyData(
    AudioObjectID(kAudioObjectSystemObject), &outAddr, 0, nil, &size, &outDev)
  return AudioDevicePair(input: inDev, output: outDev)
}

private func isVpioBlocked(for pair: AudioDevicePair) -> Bool {
  vpioGate.lock()
  defer { vpioGate.unlock() }
  return blockedVpioPair == pair
}

private func markVpioBlocked(for pair: AudioDevicePair) {
  vpioGate.lock()
  blockedVpioPair = pair
  vpioGate.unlock()
}

private func teardownFailedEngine(_ engine: AVAudioEngine, voiceProcessed: Bool) {
  let input = engine.inputNode
  input.removeTap(onBus: 0)
  engine.stop()
  if voiceProcessed, #available(macOS 10.15, *) {
    try? input.setVoiceProcessingEnabled(false)
  }
  engine.reset()
}

private func startMicrophoneEngine(
  voiceProcessing: Bool,
  context: UnsafeMutableRawPointer, send: @escaping FrameSink, active: CaptureActive
) -> (Int32, MicrophoneSession?) {
  guard active(context) else { return (7, nil) }
  let engine = AVAudioEngine()
  let input = engine.inputNode
  var vpEnabled = false
  if voiceProcessing, #available(macOS 10.15, *) {
    // Enable Apple's hardware VoiceProcessingIO (AEC + AGC + noise suppression)
    // and connect input -> muted mainMixerNode so the duplex VPIO clock pumps.
    let outChannels = engine.outputNode.outputFormat(forBus: 0).channelCount
    guard outChannels > 0 else { return (5, nil) }
    do {
      try input.setVoiceProcessingEnabled(true)
      if input.isVoiceProcessingEnabled {
        input.isVoiceProcessingBypassed = false
        vpEnabled = true
      }
    } catch {
      teardownFailedEngine(engine, voiceProcessed: true)
      return (5, nil)
    }
    guard vpEnabled else {
      teardownFailedEngine(engine, voiceProcessed: true)
      return (5, nil)
    }
  }
  let hardware = input.inputFormat(forBus: 0)
  let format = input.outputFormat(forBus: 0)
  guard hardware.channelCount > 0, hardware.sampleRate > 0,
    format.channelCount > 0, format.sampleRate > 0
  else {
    teardownFailedEngine(engine, voiceProcessed: vpEnabled)
    return (5, nil)
  }
  if vpEnabled {
    let mixer = engine.mainMixerNode
    mixer.outputVolume = 0.0
    engine.connect(input, to: mixer, format: format)
  }
  guard
    let sink = VoiceFrames(
      format: format, voiceProcessed: vpEnabled, context: context, send: send)
  else {
    teardownFailedEngine(engine, voiceProcessed: vpEnabled)
    return (5, nil)
  }
  let session = MicrophoneSession(engine, sink, voiceProcessed: vpEnabled)
  let requested = AVAudioFrameCount(max(1, format.sampleRate / 50))
  input.installTap(onBus: 0, bufferSize: requested, format: format) { buffer, _ in
    sink.receive(buffer)
  }
  do {
    engine.prepare()
    guard active(context) else {
      session.stop()
      return (7, nil)
    }
    try engine.start()
    guard active(context) else {
      session.stop()
      return (7, nil)
    }
    return (0, session)
  } catch {
    session.stop()
    return (6, nil)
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

  let wantVpio = ProcessInfo.processInfo.environment["SKYDIVE_MACOS_VPIO"] == "1"
  let pair = currentAudioDevicePair()
  if wantVpio, !isVpioBlocked(for: pair) {
    var vpResult: (Int32, MicrophoneSession?) = (5, nil)
    autoreleasepool {
      vpResult = startMicrophoneEngine(
        voiceProcessing: true, context: context, send: send, active: active)
    }
    if vpResult.0 == 0, let session = vpResult.1 {
      handle.pointee = Unmanaged.passRetained(session).toOpaque()
      return 0
    }
    if vpResult.0 == 7 { return 7 }
    markVpioBlocked(for: pair)
  }

  // CoreAudio can briefly report 0 channels while settling after tearing down
  // a failed VoiceProcessingIO aggregate or switching Bluetooth profiles.
  var lastCode: Int32 = 5
  for attempt in 0..<8 {
    if attempt > 0 {
      guard active(context) else { return 7 }
      Thread.sleep(forTimeInterval: 0.06)
    }
    var rawResult: (Int32, MicrophoneSession?) = (5, nil)
    autoreleasepool {
      rawResult = startMicrophoneEngine(
        voiceProcessing: false, context: context, send: send, active: active)
    }
    if rawResult.0 == 0, let session = rawResult.1 {
      handle.pointee = Unmanaged.passRetained(session).toOpaque()
      return 0
    }
    if rawResult.0 == 7 { return 7 }
    lastCode = rawResult.0
  }
  return lastCode
}

@_cdecl("skydive_mic_stop")
public func skydiveMicStop(_ handle: UnsafeMutableRawPointer) {
  Unmanaged<MicrophoneSession>.fromOpaque(handle).takeRetainedValue().stop()
}

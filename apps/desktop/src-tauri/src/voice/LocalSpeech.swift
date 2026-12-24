// One local speech task per utterance. No Swift callback ever retains a Rust
// pointer. Polling the task's private mailbox keeps old results out of new turns.
import AVFoundation
import Foundation
import Speech

// The system's supported languages include online-only recognizers. Check the
// actual local capability and availability before offering a voice session.
protocol SpeechCandidate {
  var locale: Locale { get }
  var supportsOnDeviceRecognition: Bool { get }
  var isAvailable: Bool { get }
}
extension SFSpeechRecognizer: SpeechCandidate {}

enum EnglishSpeech {
  // The command vocabulary is English. An unknown language, regionless
  // locale or locale with extensions must never turn into an invented region.
  static func tag(_ identifier: String) -> String? {
    let parts = identifier.prefix { $0 != "@" }.split { $0 == "-" || $0 == "_" }
    guard parts.first?.lowercased() == "en", parts.count >= 2 else { return nil }
    let index = parts[1].count == 4 ? 2 : 1
    guard parts.indices.contains(index), parts[index].count == 2,
          parts[index].allSatisfy({ $0.isASCII && $0.isLetter }) else { return nil }
    return "en-" + parts[index].uppercased()
  }

  static func candidates(preferred: [String], supported: [String]) -> [String] {
    var unused = Set(supported.compactMap(tag))
    // Preserve the user's English preferences. US English is a fallback,
    // followed by a deterministic scan of the remaining English regions.
    let order = preferred.compactMap(tag) + ["en-US"] + unused.sorted()
    return order.filter { unused.remove($0) != nil }
  }

  static func select<R: SpeechCandidate>(_ tags: [String], lookup: (Locale) -> R?)
    -> (recognizer: R?, status: Int32) {
    var hasLocalModel = false
    for name in tags {
      guard tag(name) == name, let candidate = lookup(Locale(identifier: name)),
            tag(candidate.locale.identifier) == name,
            candidate.supportsOnDeviceRecognition else { continue }
      hasLocalModel = true
      if candidate.isAvailable { return (candidate, 0) }
    }
    return (nil, hasLocalModel ? 5 : 2)
  }

  static func discover(pinned: String? = nil)
    -> (recognizer: SFSpeechRecognizer?, status: Int32) {
    // Rust periodically rechecks readiness from a non-Cocoa worker.
    autoreleasepool {
      let tags = pinned.map { [$0] } ?? candidates(
        preferred: Locale.preferredLanguages + [Locale.current.identifier],
        supported: SFSpeechRecognizer.supportedLocales().map(\.identifier))
      return select(tags) { SFSpeechRecognizer(locale: $0) }
    }
  }
}

final class TranscriptSlot {
  // Poll protocol shared with local.rs. Zero means pending, positive values
  // count UTF-8 bytes. Only a discard can continue to another utterance.
  static let failure: Int32 = -1
  static let discarded: Int32 = -2
  private let lock = NSLock()
  private var finished = false
  private var pending: (String, Bool)?
  private var status: Int32 = 0

  func publish(_ text: String?, final: Bool, error: Error? = nil) {
    lock.lock()
    defer { lock.unlock() }
    guard !finished else { return }
    pending = nil
    if let error = error as NSError? {
      // Apple documents 1110 in this domain as "Failed to recognize any speech".
      // Permission, service, asset and cancellation errors remain fatal.
      status = error.domain == "kAFAssistantErrorDomain" && error.code == 1110
        ? Self.discarded : Self.failure
      finished = true
      return
    }
    let words = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if words.utf8.count > 2048 {
      status = Self.failure
      finished = true
    } else if final && words.isEmpty {
      status = Self.discarded
      finished = true
    } else if !words.isEmpty {
      pending = (words, final)
      finished = final
    }
  }

  func poll(_ output: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ final: UnsafeMutablePointer<UInt8>) -> Int32 {
    lock.lock()
    defer { lock.unlock() }
    final.pointee = 0
    if status != 0 {
      let result = status
      if result == Self.discarded { status = 0 }
      return result
    }
    guard let (text, isFinal) = pending else { return 0 }
    pending = nil
    let bytes = Array(text.utf8)
    guard bytes.count <= capacity else {
      status = Self.failure
      finished = true
      return status
    }
    bytes.withUnsafeBufferPointer {
      if let source = $0.baseAddress { output.update(from: source, count: $0.count) }
    }
    final.pointee = isFinal ? 1 : 0
    return Int32(bytes.count)
  }
}

private final class LocalRecognizer {
  let recognizer: SFSpeechRecognizer
  let format: AVAudioFormat
  var slot = TranscriptSlot()
  var task: SFSpeechRecognitionTask?
  var request: SFSpeechAudioBufferRecognitionRequest?
  init?(_ recognizer: SFSpeechRecognizer) {
    guard let fmt = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000,
      channels: 1, interleaved: false) else { return nil }
    self.recognizer = recognizer
    self.format = fmt
  }

  func cancel() {
    task?.cancel()
    task = nil
    request = nil
  }

  func begin() -> Bool {
    cancel()
    guard SFSpeechRecognizer.authorizationStatus() == .authorized,
      recognizer.supportsOnDeviceRecognition, recognizer.isAvailable else { return false }
    let bufferRequest = SFSpeechAudioBufferRecognitionRequest()
    bufferRequest.requiresOnDeviceRecognition = true
    bufferRequest.shouldReportPartialResults = true
    let inbox = TranscriptSlot()
    slot = inbox
    request = bufferRequest
    task = recognizer.recognitionTask(with: bufferRequest) { result, error in
      inbox.publish(result?.bestTranscription.formattedString, final: result?.isFinal ?? false,
                    error: error)
    }
    return true
  }

  func append(_ samples: UnsafePointer<Int16>) -> Bool {
    guard let req = request, req.requiresOnDeviceRecognition, recognizer.supportsOnDeviceRecognition,
      let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 320),
      let channel = buffer.int16ChannelData?[0] else { return false }
    buffer.frameLength = 320
    channel.update(from: samples, count: 320)
    req.append(buffer)
    return true
  }
}

private func hasSpeechDescriptions() -> Bool {
  ["NSMicrophoneUsageDescription", "NSSpeechRecognitionUsageDescription"].allSatisfy({
    !(Bundle.main.object(forInfoDictionaryKey: $0) as? String ?? "").isEmpty
  })
}

// Opening Assist should not request permissions, start an engine or read audio.
// A pending permission can be requested only by the explicit Start action.
@_cdecl("skydive_speech_check")
public func speechCheck(_ bytes: UnsafePointer<UInt8>? = nil, _ count: Int = 0) -> Int32 {
  guard hasSpeechDescriptions() else { return 1 }
  let auth = SFSpeechRecognizer.authorizationStatus()
  guard auth == .authorized || (bytes == nil && auth == .notDetermined) else { return 3 }
  let mic = AVCaptureDevice.authorizationStatus(for: .audio)
  guard mic == .authorized || (bytes == nil && mic == .notDetermined) else { return 4 }
  if let bytes {
    // A running session never switches locale when settings or assets change.
    guard count == 5, let pinned = String(bytes: UnsafeBufferPointer(start: bytes, count: count),
                                         encoding: .utf8) else { return 2 }
    return EnglishSpeech.discover(pinned: pinned).status
  }
  return EnglishSpeech.discover().status
}

// The caller must keep its permission request off the main thread.
@_cdecl("skydive_speech_prepare")
public func speechPrepare(_ handle: UnsafeMutablePointer<UnsafeMutableRawPointer?>,
                          _ locale: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int32 {
  handle.pointee = nil
  guard !Thread.isMainThread, hasSpeechDescriptions(), capacity >= 5 else { return 1 }
  let choice = EnglishSpeech.discover()
  guard let recognizer = choice.recognizer else { return choice.status }
  if SFSpeechRecognizer.authorizationStatus() == .notDetermined {
    let ready = DispatchSemaphore(value: 0)
    SFSpeechRecognizer.requestAuthorization { _ in ready.signal() }
    guard ready.wait(timeout: .now() + 90) == .success else { return 3 }
  }
  guard SFSpeechRecognizer.authorizationStatus() == .authorized else { return 4 }
  guard recognizer.supportsOnDeviceRecognition,
        let tag = EnglishSpeech.tag(recognizer.locale.identifier) else { return 2 }
  guard recognizer.isAvailable, let local = LocalRecognizer(recognizer) else { return 5 }
  for (index, byte) in tag.utf8.enumerated() { locale[index] = byte }
  handle.pointee = Unmanaged.passRetained(local).toOpaque()
  return 0
}

private func recognizer(_ handle: UnsafeMutableRawPointer) -> LocalRecognizer {
  Unmanaged<LocalRecognizer>.fromOpaque(handle).takeUnretainedValue()
}

@_cdecl("skydive_speech_begin")
public func speechBegin(_ handle: UnsafeMutableRawPointer) -> Bool {
  autoreleasepool { recognizer(handle).begin() }
}

@_cdecl("skydive_speech_append")
public func speechAppend(_ handle: UnsafeMutableRawPointer, _ pcm: UnsafePointer<Int16>) -> Bool {
  autoreleasepool { recognizer(handle).append(pcm) }
}

@_cdecl("skydive_speech_end")
public func speechEnd(_ handle: UnsafeMutableRawPointer) {
  autoreleasepool { recognizer(handle).request?.endAudio() }
}

@_cdecl("skydive_speech_poll")
public func speechPoll(_ handle: UnsafeMutableRawPointer, _ buffer: UnsafeMutablePointer<UInt8>,
  _ capacity: Int, _ final: UnsafeMutablePointer<UInt8>) -> Int32 {
  autoreleasepool { recognizer(handle).slot.poll(buffer, capacity, final) }
}

@_cdecl("skydive_speech_release")
public func speechRelease(_ handle: UnsafeMutableRawPointer) {
  Unmanaged<LocalRecognizer>.fromOpaque(handle).takeRetainedValue().cancel()
}

// Check microphone permission separately so the Rust owner can check its
// lifetime again before calling AVAudioEngine after a delayed permission prompt.
@_cdecl("skydive_speech_authorize_mic")
public func speechAuthorizeMic() -> Bool {
  if AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined {
    guard !Thread.isMainThread else { return false }
    let ready = DispatchSemaphore(value: 0)
    AVCaptureDevice.requestAccess(for: .audio) { _ in ready.signal() }
    guard ready.wait(timeout: .now() + 90) == .success else { return false }
  }
  return AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
}

// Non-prompting on-device SFSpeechRecognizer fallback when Whisper rejects a short
// or accented utterance. Never requests permissions or uploads audio off-device.
@_cdecl("skydive_apple_fallback_transcribe")
public func appleFallbackTranscribe(
  _ samples: UnsafePointer<Int16>?,
  _ sampleCount: Int,
  _ output: UnsafeMutablePointer<UInt8>?,
  _ capacity: Int
) -> Int32 {
  autoreleasepool {
    guard !Thread.isMainThread,
          let samples, let output, sampleCount >= 1600, capacity >= 16,
          hasSpeechDescriptions(),
          SFSpeechRecognizer.authorizationStatus() == .authorized
    else { return 0 }
    let recognizer: SFSpeechRecognizer? = {
      if let current = SFSpeechRecognizer(locale: Locale.current),
         current.supportsOnDeviceRecognition, current.isAvailable {
        return current
      }
      return EnglishSpeech.discover().recognizer
    }()
    guard let recognizer,
          let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000,
                                     channels: 1, interleaved: false),
          let buffer = AVAudioPCMBuffer(pcmFormat: format,
                                        frameCapacity: AVAudioFrameCount(sampleCount)),
          let channel = buffer.int16ChannelData?[0]
    else { return 0 }
    buffer.frameLength = AVAudioFrameCount(sampleCount)
    channel.update(from: samples, count: sampleCount)
    let req = SFSpeechAudioBufferRecognitionRequest()
    req.requiresOnDeviceRecognition = true
    req.shouldReportPartialResults = false
    req.append(buffer)
    req.endAudio()
    let done = DispatchSemaphore(value: 0)
    let lock = NSLock()
    var recognized = ""
    let task = recognizer.recognitionTask(with: req) { result, error in
      if let text = result?.bestTranscription.formattedString
        .trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty {
        lock.lock()
        recognized = text
        lock.unlock()
      }
      if error != nil || (result?.isFinal ?? false) {
        done.signal()
      }
    }
    _ = done.wait(timeout: .now() + 1.8)
    task.cancel()
    lock.lock()
    let words = recognized
    lock.unlock()
    let bytes = Array(words.utf8)
    guard !bytes.isEmpty, bytes.count <= capacity else { return 0 }
    bytes.withUnsafeBufferPointer {
      if let base = $0.baseAddress { output.update(from: base, count: $0.count) }
    }
    return Int32(bytes.count)
  }
}

@MainActor private final class NativeSpeaker {
  static let shared = NativeSpeaker()
  private let synthesizer = AVSpeechSynthesizer()

  func speak(_ text: String, language: String) -> Bool {
    let clean = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !clean.isEmpty else { return false }
    if synthesizer.isSpeaking || synthesizer.isPaused {
      synthesizer.stopSpeaking(at: .immediate)
    }
    let utterance = AVSpeechUtterance(string: clean)
    let voices = AVSpeechSynthesisVoice.speechVoices()
    let requested = language.trimmingCharacters(in: .whitespacesAndNewlines)
    let prefix = requested.split { $0 == "-" || $0 == "_" }.first?.lowercased() ?? ""
    let chosen = (!requested.isEmpty ? AVSpeechSynthesisVoice(language: requested) : nil)
      ?? (!prefix.isEmpty ? voices.first {
        $0.language.lowercased().hasPrefix(prefix + "-") || $0.language.lowercased() == prefix
      } : nil)
      ?? AVSpeechSynthesisVoice(language: AVSpeechSynthesisVoice.currentLanguageCode())
      ?? voices.first
    guard let chosen else { return false }
    utterance.voice = chosen
    synthesizer.speak(utterance)
    return true
  }

  func stop() {
    if synthesizer.isSpeaking || synthesizer.isPaused {
      synthesizer.stopSpeaking(at: .immediate)
    }
  }
}

@_cdecl("skydive_tts_speak")
public func ttsSpeak(
  _ textPtr: UnsafePointer<UInt8>?,
  _ textLen: Int,
  _ langPtr: UnsafePointer<UInt8>?,
  _ langLen: Int
) -> Bool {
  guard let textPtr, textLen > 0,
        let text = String(bytes: UnsafeBufferPointer(start: textPtr, count: textLen), encoding: .utf8)
  else { return false }
  let lang: String = {
    guard let langPtr, langLen > 0 else { return "" }
    return String(bytes: UnsafeBufferPointer(start: langPtr, count: langLen), encoding: .utf8) ?? ""
  }()
  let run: () -> Bool = { MainActor.assumeIsolated { NativeSpeaker.shared.speak(text, language: lang) } }
  return Thread.isMainThread ? run() : DispatchQueue.main.sync(execute: run)
}

@_cdecl("skydive_tts_stop")
public func ttsStop() {
  DispatchQueue.main.async {
    MainActor.assumeIsolated { NativeSpeaker.shared.stop() }
  }
}

// One local speech task per utterance. No Swift callback ever retains a Rust
// pointer. Polling the task's private mailbox keeps old results out of new turns.
import AVFoundation
import Foundation
import Speech

final class TranscriptSlot {
  private let lock = NSLock()
  private var finished = false
  private var pending: (String, Bool)?
  private var failed = false

  func publish(_ text: String?, final: Bool, error: Bool) {
    lock.lock()
    defer { lock.unlock() }
    guard !finished else { return }
    let words = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if error || words.utf8.count > 2048 || (final && words.isEmpty) {
      pending = nil
      failed = true
      finished = true
    } else if !words.isEmpty {
      pending = (words, final)
      finished = final
    }
  }

  func poll(_ output: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ final: UnsafeMutablePointer<UInt8>) -> Int32 {
    lock.lock()
    defer { lock.unlock() }
    guard !failed else { return -1 }
    guard let (text, isFinal) = pending else { return 0 }
    pending = nil
    let bytes = Array(text.utf8)
    guard bytes.count <= capacity else { return -1 }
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
                    error: error != nil)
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
public func speechCheck() -> Int32 {
  guard hasSpeechDescriptions() else { return 1 }
  let auth = SFSpeechRecognizer.authorizationStatus()
  guard auth == .authorized || auth == .notDetermined else { return 3 }
  let mic = AVCaptureDevice.authorizationStatus(for: .audio)
  guard mic == .authorized || mic == .notDetermined else { return 4 }
  guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US")),
        recognizer.supportsOnDeviceRecognition else { return 2 }
  return 0
}

// The caller must keep its permission request off the main thread.
@_cdecl("skydive_speech_prepare")
public func speechPrepare(_ handle: UnsafeMutablePointer<UnsafeMutableRawPointer?>) -> Int32 {
  handle.pointee = nil
  guard !Thread.isMainThread, hasSpeechDescriptions() else { return 1 }
  guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US")),
    recognizer.supportsOnDeviceRecognition else { return 2 }
  if SFSpeechRecognizer.authorizationStatus() == .notDetermined {
    let ready = DispatchSemaphore(value: 0)
    SFSpeechRecognizer.requestAuthorization { _ in ready.signal() }
    guard ready.wait(timeout: .now() + 90) == .success else { return 3 }
  }
  guard SFSpeechRecognizer.authorizationStatus() == .authorized else { return 4 }
  guard recognizer.isAvailable, let local = LocalRecognizer(recognizer) else { return 2 }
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

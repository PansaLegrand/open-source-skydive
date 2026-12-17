// A single scoped snapshot, not a continuous SCStream. The caller is a
// background Rust worker. Never retain its buffer in async completion blocks.
import AVFoundation
import CoreGraphics
import Foundation
import ImageIO
import ScreenCaptureKit

@_cdecl("skydive_capture_supported")
public func skydiveCaptureSupported() -> Bool {
    if #available(macOS 14.0, *) { return true }
    return false
}

// No authorization prompts, AX round trips, or screen-wide traversal in the
// Live transport. Read one WindowServer record immediately before a media send.
// The optional frame is the captured [x, y, width, height], in screen points.
@_cdecl("skydive_live_access")
public func skydiveLiveAccess(
    _ id: UInt32, _ pid: Int32, _ frame: UnsafePointer<Double>?
) -> Bool {
    autoreleasepool {
        guard id != 0, pid > 0, pid != getpid(),
              CGPreflightScreenCaptureAccess(),
              AVCaptureDevice.authorizationStatus(for: .audio) == .authorized,
              let windows = CGWindowListCopyWindowInfo(.optionIncludingWindow, id) as? [[String: Any]],
              windows.count == 1,
              let window = windows.first,
              (window[kCGWindowNumber as String] as? NSNumber)?.uint32Value == id,
              (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid,
              (window[kCGWindowIsOnscreen as String] as? NSNumber)?.boolValue == true
        else { return false }
        guard let frame else { return true }
        guard let values = window[kCGWindowBounds as String] as? [String: Any],
              let rect = CGRect(dictionaryRepresentation: values as CFDictionary) else { return false }
        return rect == CGRect(x: frame[0], y: frame[1], width: frame[2], height: frame[3])
    }
}

private final class Snapshot: @unchecked Sendable {
    let done = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var result: Data?
    private var digest: Data?
    private var cancelled = false

    func cancel() {
        lock.lock()
        cancelled = true
        lock.unlock()
    }

    func active() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return !cancelled
    }

    func finish(_ bytes: Data?, _ lumaDigest: Data? = nil) {
        lock.lock()
        if !cancelled {
            result = bytes
            digest = lumaDigest
        }
        lock.unlock()
        done.signal()
    }

    func copy(to buffer: UnsafeMutablePointer<UInt8>, capacity: Int) -> Int {
        lock.lock()
        defer { lock.unlock() }
        guard let bytes = result, bytes.count <= capacity else { return 0 }
        return bytes.copyBytes(to: UnsafeMutableBufferPointer(start: buffer, count: bytes.count))
    }

    func copyDigest(to buffer: UnsafeMutablePointer<UInt8>?) -> Bool {
        guard let buffer else { return false }
        lock.lock()
        defer { lock.unlock() }
        guard let luma = digest, luma.count == 256 else { return false }
        return luma.copyBytes(to: UnsafeMutableBufferPointer(start: buffer, count: 256)) == 256
    }
}

private func computeLumaDigest(_ image: CGImage) -> Data? {
    var pixels = Data(count: 256)
    let ok = pixels.withUnsafeMutableBytes { raw -> Bool in
        guard let base = raw.baseAddress,
              let ctx = CGContext(
                  data: base,
                  width: 16,
                  height: 16,
                  bitsPerComponent: 8,
                  bytesPerRow: 16,
                  space: CGColorSpaceCreateDeviceGray(),
                  bitmapInfo: CGImageAlphaInfo.none.rawValue
              )
        else { return false }
        ctx.interpolationQuality = .medium
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: 16, height: 16))
        return true
    }
    return ok ? pixels : nil
}

@_cdecl("skydive_capture_window_with_digest")
public func skydiveCaptureWindowWithDigest(
    _ id: UInt32,
    _ pid: Int32,
    _ output: UnsafeMutablePointer<UInt8>,
    _ capacity: Int,
    _ digestOut: UnsafeMutablePointer<UInt8>?,
    _ digestOk: UnsafeMutablePointer<Bool>?
) -> Int {
    digestOk?.pointee = false
    guard #available(macOS 14.0, *), !Thread.isMainThread, id != 0, pid > 0,
          pid != getpid(), capacity > 0, CGPreflightScreenCaptureAccess() else { return 0 }

    let wantsDigest = digestOut != nil
    let request = Snapshot()
    SCShareableContent.getExcludingDesktopWindows(true, onScreenWindowsOnly: true) { content, error in
        guard request.active(), error == nil, let window = content?.windows.first(where: {
            $0.windowID == id && $0.owningApplication?.processID == pid && $0.isOnScreen
        }) else { request.finish(nil); return }

        let filter = SCContentFilter(desktopIndependentWindow: window)
        let size = filter.contentRect.size
        let longest = max(size.width, size.height)
        guard size.width.isFinite, size.height.isFinite, min(size.width, size.height) > 1
        else { request.finish(nil); return }

        let config = SCStreamConfiguration()
        let scale = min(CGFloat(filter.pointPixelScale), 1280 / longest)
        guard scale.isFinite, scale > 0 else { request.finish(nil); return }
        config.width = max(1, Int((size.width * scale).rounded()))
        config.height = max(1, Int((size.height * scale).rounded()))
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        if #available(macOS 14.2, *) { config.includeChildWindows = false }
        SCScreenshotManager.captureImage(contentFilter: filter, configuration: config) { image, error in
            guard request.active(), error == nil, let image else { request.finish(nil); return }
            let luma = wantsDigest ? computeLumaDigest(image) : nil
            let bytes = NSMutableData()
            guard let writer = CGImageDestinationCreateWithData(bytes, "public.jpeg" as CFString, 1, nil)
            else { request.finish(nil); return }
            let options = [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary
            CGImageDestinationAddImage(writer, image, options)
            request.finish(CGImageDestinationFinalize(writer) ? bytes as Data : nil, luma)
        }
    }
    guard request.done.wait(timeout: .now() + .seconds(5)) == .success else {
        request.cancel()
        return -1
    }
    let copied = request.copy(to: output, capacity: capacity)
    if copied > 0, let digestOk {
        digestOk.pointee = request.copyDigest(to: digestOut)
    }
    return copied
}

@_cdecl("skydive_capture_window")
public func skydiveCaptureWindow(
    _ id: UInt32, _ pid: Int32, _ output: UnsafeMutablePointer<UInt8>, _ capacity: Int
) -> Int {
    skydiveCaptureWindowWithDigest(id, pid, output, capacity, nil, nil)
}

// Match Launch Services' resolved bundle, even when the visible name is localized.
import AppKit

@_cdecl("skydive_active_bundle_pid")
public func activeBundlePid(_ path: UnsafePointer<CChar>) -> Int32 {
    autoreleasepool {
        guard let requested = String(validatingUTF8: path),
              let app = NSWorkspace.shared.frontmostApplication,
              let running = app.bundleURL, !app.isTerminated else { return 0 }
        let expected = URL(fileURLWithPath: requested, isDirectory: true)
        guard running.resolvingSymlinksInPath().standardizedFileURL.path ==
              expected.resolvingSymlinksInPath().standardizedFileURL.path else { return 0 }
        return app.processIdentifier
    }
}

// Local change notifications only. Never keep or transmit a CMSampleBuffer.
@available(macOS 14.0, *)
private final class WindowChanges: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private let queue = DispatchQueue(label: "skydive.window-changes")
    private var stream: SCStream?
    private var state: Int32 = 0
    private var closed = false
    let ready = DispatchSemaphore(value: 0)

    func start(_ id: UInt32, _ pid: Int32) {
        SCShareableContent.getExcludingDesktopWindows(true, onScreenWindowsOnly: true) { [self] content, error in
            guard error == nil, let target = content?.windows.first(where: {
                $0.windowID == id && $0.owningApplication?.processID == pid && $0.isOnScreen
            }) else { fail(); return }
            let config = SCStreamConfiguration()
            config.width = 256
            config.height = 144
            config.minimumFrameInterval = CMTime(value: 1, timescale: 30)
            config.showsCursor = false
            config.capturesAudio = false
            config.queueDepth = 3
            if #available(macOS 14.2, *) { config.includeChildWindows = false }
            let filter = SCContentFilter(desktopIndependentWindow: target)
            let capture = SCStream(filter: filter, configuration: config, delegate: self)
            do { try capture.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue) }
            catch { fail(); return }
            lock.lock()
            guard !closed else { lock.unlock(); return }
            stream = capture
            lock.unlock()
            capture.startCapture { [self] error in
                if error != nil { fail(); return }
                lock.lock()
                let stopped = closed
                lock.unlock()
                if stopped { capture.stopCapture { _ in } }
                ready.signal()
            }
        }
    }
    func stream(_ stream: SCStream, didStopWithError error: Error) { fail() }
    private func fail() {
        lock.lock()
        state = -1
        lock.unlock()
        ready.signal()
    }
    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, sampleBuffer.isValid,
              let info = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let raw = info.first?[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete else { return }
        lock.lock()
        if !closed && state >= 0 { state = 1 }
        lock.unlock()
    }
    func poll() -> Int32 {
        lock.lock()
        defer { lock.unlock() }
        let value = state
        if state > 0 { state = 0 }
        return value
    }
    func close() {
        lock.lock()
        closed = true
        let previous = stream
        stream = nil
        lock.unlock()
        previous?.stopCapture { _ in }
    }
}

@_cdecl("skydive_change_start")
public func changeStart(_ id: UInt32, _ pid: Int32) -> UnsafeMutableRawPointer? {
    guard #available(macOS 14.0, *), pid > 0, pid != getpid(), id > 0,
          !Thread.isMainThread, CGPreflightScreenCaptureAccess() else { return nil }
    let source = WindowChanges()
    source.start(id, pid)
    guard source.ready.wait(timeout: .now() + .seconds(3)) == .success, source.poll() >= 0
    else { source.close(); return nil }
    return Unmanaged.passRetained(source).toOpaque()
}

@_cdecl("skydive_change_poll")
public func changePoll(_ raw: UnsafeMutableRawPointer) -> Int32 {
    guard #available(macOS 14.0, *), CGPreflightScreenCaptureAccess() else { return -1 }
    return Unmanaged<WindowChanges>.fromOpaque(raw).takeUnretainedValue().poll()
}
@_cdecl("skydive_change_stop")
public func changeStop(_ raw: UnsafeMutableRawPointer) {
    guard #available(macOS 14.0, *) else { return }
    Unmanaged<WindowChanges>.fromOpaque(raw).takeRetainedValue().close()
}

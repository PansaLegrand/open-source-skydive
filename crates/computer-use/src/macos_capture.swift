// A single scoped snapshot, not a continuous SCStream. The caller is a
// background Rust worker. Never retain its buffer in async completion blocks.
import CoreGraphics
import Foundation
import ImageIO
import ScreenCaptureKit

@_cdecl("skydive_capture_supported")
public func skydiveCaptureSupported() -> Bool {
    if #available(macOS 14.0, *) { return true }
    return false
}

private final class Snapshot: @unchecked Sendable {
    let done = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var result: Data?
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

    func finish(_ bytes: Data?) {
        lock.lock()
        if !cancelled { result = bytes }
        lock.unlock()
        done.signal()
    }

    func copy(to buffer: UnsafeMutablePointer<UInt8>, capacity: Int) -> Int {
        lock.lock()
        defer { lock.unlock() }
        guard let bytes = result, bytes.count <= capacity else { return 0 }
        return bytes.copyBytes(to: UnsafeMutableBufferPointer(start: buffer, count: bytes.count))
    }
}

@_cdecl("skydive_capture_window")
public func skydiveCaptureWindow(
    _ id: UInt32, _ pid: Int32, _ output: UnsafeMutablePointer<UInt8>, _ capacity: Int
) -> Int {
    guard #available(macOS 14.0, *), !Thread.isMainThread, id != 0, pid > 0,
          pid != getpid(), capacity > 0, CGPreflightScreenCaptureAccess() else { return 0 }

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
        let scale = min(CGFloat(filter.pointPixelScale), 1440 / longest)
        guard scale.isFinite, scale > 0 else { request.finish(nil); return }
        config.width = max(1, Int((size.width * scale).rounded()))
        config.height = max(1, Int((size.height * scale).rounded()))
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        if #available(macOS 14.2, *) { config.includeChildWindows = false }
        SCScreenshotManager.captureImage(contentFilter: filter, configuration: config) { image, error in
            guard request.active(), error == nil, let image else { request.finish(nil); return }
            let bytes = NSMutableData()
            guard let writer = CGImageDestinationCreateWithData(bytes, "public.jpeg" as CFString, 1, nil)
            else { request.finish(nil); return }
            let options = [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary
            CGImageDestinationAddImage(writer, image, options)
            request.finish(CGImageDestinationFinalize(writer) ? bytes as Data : nil)
        }
    }
    guard request.done.wait(timeout: .now() + .seconds(5)) == .success else {
        request.cancel()
        return -1
    }
    return request.copy(to: output, capacity: capacity)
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

// Restrict row selection to Finder's content list and the external M1 fixture.
// Resolve the actual owner locally, regardless of the user's display language.
import AppKit
import ApplicationServices
import CryptoKit
import Security

// Called only after the person chooses one specific permission in setup.
// The OS owns the decision. Neither call requests screen or microphone access.
@_cdecl("skydive_request_assist_permission")
public func requestAssistPermission(_ accessibility: Bool) {
    if accessibility {
        let key = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        _ = AXIsProcessTrustedWithOptions([key: true] as CFDictionary)
        if !AXIsProcessTrusted() {
            openPrivacyPane(0)
        }
    } else if !skydiveEventAccess() {
        _ = CGRequestListenEventAccess()
        if !skydiveEventAccess() {
            openPrivacyPane(1)
        }
    }
}

@_cdecl("skydive_open_privacy_pane")
public func openPrivacyPane(_ kind: Int32) {
    let anchor: String
    switch kind {
    case 0: anchor = "Privacy_Accessibility"
    case 1: anchor = "Privacy_ListenEvent"
    case 2: anchor = "Privacy_ScreenCapture"
    default: return
    }
    guard let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(anchor)") else {
        return
    }
    let open = { _ = NSWorkspace.shared.open(url) }
    if Thread.isMainThread { open() } else { DispatchQueue.main.async(execute: open) }
}

// AX roles and bundle identifiers can be copied by unrelated apps. Allow a
// press only in the companion whose exact executable the host package pins.
// Recheck the running process, not just a bundle name from the AX tree.
private func reportsBundle() -> URL? {
        let host = Bundle.main
        guard let owner = host.bundleIdentifier,
              ["io.github.pansalegrand.opensourceskydive", "io.github.pansalegrand.opensourceskydive.preview"].contains(owner),
              let pin = host.object(forInfoDictionaryKey: "SkydiveReportsSHA256") as? String,
              pin.utf8.count == 64 else { return nil }

        let sibling = host.bundleURL.resolvingSymlinksInPath().deletingLastPathComponent()
            .appendingPathComponent("Skydive Reports.app", isDirectory: true)
        let binary = sibling.appendingPathComponent("Contents/MacOS/skydive-reports")
        guard sibling.resolvingSymlinksInPath().path == sibling.path,
              binary.resolvingSymlinksInPath().path == binary.path,
              let bundle = Bundle(url: sibling),
              bundle.bundleIdentifier == "io.github.pansalegrand.opensourceskydive.fixture",
              bundle.executableURL?.path == binary.path,
              let info = try? binary.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
              info.isRegularFile == true,
              let size = info.fileSize, (1...4_194_304).contains(size),
              let data = try? Data(contentsOf: binary), data.count == size,
              SHA256.hash(data: data).map({ String(format: "%02x", $0) }).joined() == pin
        else { return nil }
        return sibling
}

@_cdecl("skydive_reports_available")
public func reportsAvailable(_ path: UnsafePointer<CChar>) -> Bool {
    autoreleasepool {
        guard let sibling = reportsBundle(), let expected = String(validatingUTF8: path),
              expected == sibling.path else { return false }
        var code: SecStaticCode?
        let flags = SecCSFlags(rawValue: 0)
        guard SecStaticCodeCreateWithPath(sibling as CFURL, flags, &code) == errSecSuccess,
              let code else { return false }
        return SecStaticCodeCheckValidity(code, flags, nil) == errSecSuccess
    }
}

@_cdecl("skydive_display_controls_owner")
public func displayControlsOwner(_ pid: Int32) -> Bool {
    autoreleasepool {
        guard pid > 0, pid != getpid(), let sibling = reportsBundle(),
              let app = NSRunningApplication(processIdentifier: pid),
              app.bundleIdentifier == "io.github.pansalegrand.opensourceskydive.fixture",
              !app.isTerminated,
              app.bundleURL?.resolvingSymlinksInPath().path == sibling.path,
              app.executableURL?.resolvingSymlinksInPath().path ==
                sibling.appendingPathComponent("Contents/MacOS/skydive-reports").path
        else { return false }
        var guest: SecCode?
        var code: SecStaticCode?
        var path: CFURL?
        let attributes = [kSecGuestAttributePid as String: NSNumber(value: pid)] as CFDictionary
        let flags = SecCSFlags(rawValue: 0)
        guard SecCodeCopyGuestWithAttributes(nil, attributes, flags, &guest) == errSecSuccess,
              let guest, SecCodeCheckValidity(guest, flags, nil) == errSecSuccess,
              SecCodeCopyStaticCode(guest, flags, &code) == errSecSuccess, let code,
              SecCodeCopyPath(code, flags, &path) == errSecSuccess, let path,
              (path as URL).resolvingSymlinksInPath().path == sibling.path else { return false }
        return !app.isTerminated
    }
}

@_cdecl("skydive_list_owner")
public func listOwner(_ pid: Int32) -> Int32 {
    autoreleasepool {
        guard pid > 0, pid != getpid(),
              let app = NSRunningApplication(processIdentifier: pid),
              !app.isTerminated else { return 0 }
        switch app.bundleIdentifier {
        case "com.apple.finder":
            return app.bundleURL?.resolvingSymlinksInPath().path == "/System/Library/CoreServices/Finder.app" ? 1 : 0
        case "io.github.pansalegrand.opensourceskydive.fixture":
            return 2
        default:
            return 0
        }
    }
}

// Only the already matched row is eligible. Query local metadata, never file
// contents. No path or persistent bookmark is returned to the caller.
@_cdecl("skydive_finder_identity")
public func finderIdentity(_ raw: UnsafeRawPointer, _ output: UnsafeMutablePointer<UInt64>) -> Bool {
    autoreleasepool {
        let object = Unmanaged<AnyObject>.fromOpaque(raw).takeUnretainedValue()
        let spec: String
        if let url = object as? URL { spec = url.absoluteString }
        else if let string = object as? String { spec = string }
        else { return false }
        guard spec.utf8.count < 8192, spec.hasPrefix("file:///"),
              let url = URL(string: spec), url.isFileURL, url.host?.isEmpty != false,
              url.query == nil, url.fragment == nil, url.path.hasPrefix("/"),
              !url.path.utf8.contains(0),
              let info = try? url.resourceValues(forKeys: [.volumeIsLocalKey, .isSymbolicLinkKey]),
              info.volumeIsLocal == true, info.isSymbolicLink == false else { return false }
        var metadata = stat()
        guard url.withUnsafeFileSystemRepresentation({ path in
            guard let path else { return false }
            return lstat(path, &metadata) == 0
        }), metadata.st_mode & S_IFMT != S_IFLNK else { return false }
        var key = Hasher()
        key.combine(spec)
        key.combine(metadata.st_dev)
        key.combine(metadata.st_ino)
        key.combine(metadata.st_birthtimespec.tv_sec)
        key.combine(metadata.st_birthtimespec.tv_nsec)
        output.pointee = UInt64(bitPattern: Int64(key.finalize()))
        return true
    }
}

// The caller has already bound the unique standard window. The actual
// handoff requires our active composer and an existing regular process.
// Return true for any attempted request. Rust independently reads the result.
@_cdecl("skydive_focus_existing")
public func focusExisting(_ pid: Int32, _ context: UnsafeRawPointer,
                          _ current: @convention(c) (UnsafeRawPointer) -> Bool) -> Bool {
    autoreleasepool {
        guard !Thread.isMainThread, pid > 0, pid != getpid(),
              let app = NSRunningApplication(processIdentifier: pid),
              app.activationPolicy == .regular else { return false }
        return DispatchQueue.main.sync {
            guard let source = NSApp, source.isActive,
                  AXIsProcessTrusted(), skydiveEventAccess(),
                  current(context), !app.isTerminated, !app.isHidden, !app.isActive,
                  NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid()
            else { return false }
            if #available(macOS 14.0, *) {
                source.yieldActivation(to: app)
                if current(context), !app.isTerminated, !app.isHidden, source.isActive,
                   NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid() {
                    _ = app.activate(from: .current, options: [])
                }
            } else {
                _ = app.activate(options: [])
            }
            return true
        }
    }
}

@_cdecl("skydive_activate_pid")
public func skydiveActivatePid(_ pid: Int32) {
    autoreleasepool {
        guard pid > 0, pid != getpid(),
              let target = NSRunningApplication(processIdentifier: pid),
              !target.isTerminated else { return }
        let activate = {
            let source = NSApplication.shared
            _ = target.unhide()
            if NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid() {
                if #available(macOS 14.0, *) {
                    source.yieldActivation(to: target)
                    _ = target.activate(from: .current, options: [.activateAllWindows])
                }
                if !target.isActive && NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid() {
                    source.hide(nil)
                    if source.isHidden { source.unhideWithoutActivation() }
                }
            }
            if !target.isActive {
                if #available(macOS 14.0, *) {
                    source.yieldActivation(to: target)
                    if !target.activate(from: .current, options: [.activateAllWindows]) {
                        _ = target.activate(options: [.activateAllWindows, .activateIgnoringOtherApps])
                    }
                } else {
                    _ = target.activate(options: [.activateAllWindows, .activateIgnoringOtherApps])
                }
            }
        }
        if Thread.isMainThread {
            activate()
        } else {
            DispatchQueue.main.sync(execute: activate)
        }
    }
}

@_cdecl("skydive_frontmost_pid")
public func skydiveFrontmostPid() -> Int32 {
    autoreleasepool {
        NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
    }
}

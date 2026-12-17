// Local disposable benchmark only. The host passes its reviewed synthetic input.
// There is no arbitrary application, destination, script, text or input action.
import AppKit
import ApplicationServices
import Carbon
import CryptoKit
import Darwin

struct Failure: Error {
    let status: String
    init(_ status: String) { self.status = status }
}

typealias Reply = [String: Any]
let bundleID = "com.apple.iWork.Keynote"
let appURL = URL(fileURLWithPath: "/Applications/Keynote.app")
let manager = FileManager.default

func digest(_ data: Data) -> String {
    SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
}

struct FileIdentity: Equatable {
    let device: dev_t
    let inode: ino_t
    let birth: Int
    let nanos: Int

    init(_ url: URL, directory: Bool) throws {
        var info = stat()
        guard lstat(url.path, &info) == 0, info.st_uid == getuid(),
              info.st_mode & S_IFMT == (directory ? S_IFDIR : S_IFREG),
              directory ? info.st_mode & 0o077 == 0 : info.st_nlink == 1,
              directory || (1...64 * 1024 * 1024).contains(info.st_size)
        else { throw Failure("unsafe_file") }
        device = info.st_dev
        inode = info.st_ino
        birth = info.st_birthtimespec.tv_sec
        nanos = info.st_birthtimespec.tv_nsec
    }
}

struct Fixture {
    let source: URL
    let folder: URL
    let directoryID: FileIdentity
    let inputID: FileIdentity
    let hash: String
    let titles: [String]

    init(source path: String, sha256: String, titles: [String]) throws {
        let requested = URL(fileURLWithPath: path)
        let parent = requested.deletingLastPathComponent().resolvingSymlinksInPath()
        let name = requested.deletingPathExtension().lastPathComponent
        guard requested.pathExtension == "pptx", name.hasPrefix("Skydive-"),
              UUID(uuidString: String(name.dropFirst(8))) != nil,
              parent.deletingLastPathComponent().path == manager.temporaryDirectory.resolvingSymlinksInPath().path,
              (1...32).contains(titles.count),
              titles.allSatisfy({ !$0.isEmpty && $0.utf8.count <= 512 }),
              Set(titles).count == titles.count
        else { throw Failure("invalid_fixture") }
        folder = parent
        source = parent.appendingPathComponent(requested.lastPathComponent)
        directoryID = try FileIdentity(folder, directory: true)
        inputID = try FileIdentity(source, directory: false)
        self.titles = titles
        hash = sha256
        try check()
    }

    func check() throws {
        guard try FileIdentity(folder, directory: true) == directoryID,
              try FileIdentity(source, directory: false) == inputID,
              let data = try? Data(contentsOf: source), data.starts(with: [80, 75, 3, 4]),
              digest(data) == hash, try FileIdentity(source, directory: false) == inputID
        else { throw Failure("changed_fixture") }
    }

    var stem: String { source.deletingPathExtension().lastPathComponent }
    var exported: URL { folder.appendingPathComponent("Edited.pptx") }
    var saved: URL { folder.appendingPathComponent("Edited.key") }

    func requireUnused(_ output: URL) throws {
        try check()
        var info = stat()
        guard output == exported || output == saved,
              lstat(output.path, &info) != 0, errno == ENOENT
        else { throw Failure("destination_occupied") }
    }
}

func running() -> [NSRunningApplication] {
    NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
}

func permission(_ address: NSAppleEventDescriptor) -> Int {
    guard let desc = address.aeDesc else { return -1 }
    return Int(AEDeterminePermissionToAutomateTarget(desc, typeWildCard, typeWildCard, false))
}

func preflight() -> Reply {
    let installed = Bundle(url: appURL)?.bundleIdentifier == bundleID
    let count = running().count
    let ax = AXIsProcessTrusted()
    let input = CGPreflightListenEventAccess()
    // Do not target any existing user process, even for Automation preflight.
    let auth = installed && count == 0 ? permission(.init(bundleIdentifier: bundleID)) : -600
    let status = !installed ? "not_installed" :
        !ax ? "accessibility_required" : !input ? "input_monitoring_required" :
        auth != 0 && auth != -600 ? "automation_required" : "ready"
    return ["ok": status == "ready", "status": status, "running": count,
            "automation": auth, "ax": ax, "input": input]
}

func elapsed() -> Double { ProcessInfo.processInfo.systemUptime }

func pause(_ seconds: Double) {
    RunLoop.current.run(until: Date(timeIntervalSinceNow: seconds))
}

func requireQuiet(_ start: Double) throws {
    guard AXIsProcessTrusted(), CGPreflightListenEventAccess(),
          let any = CGEventType(rawValue: UInt32.max),
          CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: any) > elapsed() - start
    else { throw Failure("interrupted") }
}

func launch(_ fixture: Fixture, start: Double, dispatch: () -> Void) throws -> NSRunningApplication {
    let config = NSWorkspace.OpenConfiguration()
    config.addsToRecentItems = false
    config.promptsUserIfNeeded = false
    config.createsNewApplicationInstance = true
    config.arguments = ["-ApplePersistenceIgnoreState", "YES"]
    final class Launch: @unchecked Sendable {
        let done = DispatchSemaphore(value: 0)
        var app: NSRunningApplication?
    }
    let result = Launch()
    try fixture.check()
    let original = Set(running().map { $0.processIdentifier })
    try requireQuiet(start)
    dispatch()
    NSWorkspace.shared.open([fixture.source], withApplicationAt: appURL, configuration: config) { app, error in
        if error == nil { result.app = app }
        result.done.signal()
    }
    while result.done.wait(timeout: .now()) != .success {
        guard elapsed() - start < 12 else { throw Failure("launch_timeout") }
        pause(0.05)
    }
    guard let app = result.app, let date = app.launchDate, date >= Date(timeIntervalSinceNow: -(elapsed() - start + 1)),
          app.bundleIdentifier == bundleID, app.bundleURL?.resolvingSymlinksInPath().path == appURL.path,
          app.executableURL?.resolvingSymlinksInPath().path == "/Applications/Keynote.app/Contents/MacOS/Keynote",
          !original.contains(app.processIdentifier), !app.isTerminated
    else { throw Failure("launch_unverified") }
    return app
}

func ax(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(node, key as CFString, &value) == .success else { return nil }
    return value
}

func focused(_ pid: Int32, name: String) -> AXUIElement? {
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { return nil }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.15)
    guard let item = ax(app, "AXFocusedWindow"), CFGetTypeID(item) == AXUIElementGetTypeID() else { return nil }
    let node = item as! AXUIElement
    AXUIElementSetMessagingTimeout(node, 0.15)
    var sheets: CFTypeRef?
    let sheetStatus = AXUIElementCopyAttributeValue(node, "AXSheets" as CFString, &sheets)
    guard ax(node, "AXSubrole") as? String == "AXStandardWindow",
          ax(node, "AXModal") as? Bool == false,
          let title = ax(node, "AXTitle") as? String,
          title == name || title.hasPrefix(name + ".") || title.hasPrefix(name + " "),
          sheetStatus == .attributeUnsupported || sheetStatus == .noValue ||
              (sheetStatus == .success && (sheets as? [AXUIElement])?.isEmpty == true)
    else { return nil }
    return node
}

// AX font capabilities only, scoped to the uniquely named disposable editor.
// No screen capture, field contents, keyboard or coordinate operation.
func inspectAX(_ window: AXUIElement) -> Reply {
    var stack = [window], count = 0, writableFonts = 0
    let started = elapsed()
    while let item = stack.popLast(), count < 320, elapsed() - started < 1.2 {
        count += 1
        AXUIElementSetMessagingTimeout(item, 0.06)
        var settable = DarwinBoolean(false)
        if AXUIElementIsAttributeSettable(item, "AXFont" as CFString, &settable) == .success, settable.boolValue {
            writableFonts += 1
        }
        if let children = ax(item, "AXChildren") as? [AXUIElement] {
            stack.append(contentsOf: children.prefix(100))
        }
    }
    return ["axNodes": count, "writableFonts": writableFonts]
}

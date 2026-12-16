// Pages' installed scripting dictionary provides typed object specifiers.
// No shell, AppleScript source, key posting, clipboard or menu-title guesses.
import AppKit
import ApplicationServices
import Carbon

private typealias Descriptor = NSAppleEventDescriptor
private func code(_ name: String) -> UInt32 {
    precondition(name.utf8.count == 4)
    return name.utf8.reduce(0) { ($0 << 8) | UInt32($1) }
}

private struct Pages {
    let pid: Int32
    let target: Descriptor

    init?(_ pid: Int32) {
        guard pid > 0, pid != getpid(), AXIsProcessTrusted(), CGPreflightListenEventAccess(),
              let app = NSWorkspace.shared.frontmostApplication, app.processIdentifier == pid,
              !app.isTerminated, app.bundleIdentifier == "com.apple.iWork.Pages",
              app.bundleURL?.resolvingSymlinksInPath().path == "/Applications/Pages.app",
              app.executableURL?.resolvingSymlinksInPath().path == "/Applications/Pages.app/Contents/MacOS/Pages",
              NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.iWork.Pages").count == 1
        else { return nil }
        let address = Descriptor(processIdentifier: pid)
        guard let desc = address.aeDesc,
              AEDeterminePermissionToAutomateTarget(desc, typeWildCard, typeWildCard, false) == noErr
        else { return nil }
        self.pid = pid
        target = address
    }

    private func event(_ id: String) -> Descriptor {
        Descriptor(eventClass: code("core"), eventID: code(id), targetDescriptor: target,
                   returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
    }

    private func result(_ event: Descriptor) -> Descriptor? {
        guard let reply = try? event.sendEvent(options: [.waitForReply, .neverInteract], timeout: 2),
              (reply.paramDescriptor(forKeyword: keyErrorNumber)?.int32Value ?? 0) == 0
        else { return nil }
        return reply.paramDescriptor(forKeyword: keyDirectObject)
    }

    private func spec(_ kind: String, _ form: String, _ key: Descriptor, _ parent: Descriptor? = nil) -> Descriptor? {
        let record = Descriptor.record()
        record.setDescriptor(Descriptor(typeCode: code(kind)), forKeyword: AEKeyword(keyAEDesiredClass))
        record.setDescriptor(Descriptor(enumCode: code(form)), forKeyword: AEKeyword(keyAEKeyForm))
        record.setDescriptor(key, forKeyword: AEKeyword(keyAEKeyData))
        record.setDescriptor(parent ?? Descriptor.null(), forKeyword: AEKeyword(keyAEContainer))
        return record.coerce(toDescriptorType: typeObjectSpecifier)
    }

    private func get(_ object: Descriptor) -> Descriptor? {
        let query = event("getd")
        query.setParam(object, forKeyword: keyDirectObject)
        return result(query)
    }

    private func property(_ key: String, _ object: Descriptor) -> Descriptor? {
        spec("prop", "prop", Descriptor(typeCode: code(key)), object).flatMap(get)
    }

    private func documents() -> Descriptor? {
        var ordinal = code("all ")
        guard let all = Descriptor(descriptorType: typeAbsoluteOrdinal, bytes: &ordinal, length: 4),
              let docs = spec("docu", "indx", all), let ids = property("ID  ", docs),
              ids.descriptorType == typeAEList else { return nil }
        return ids
    }

    // Identify each open document independently of title and front-to-back
    // order. Expose only process-local hashes to the Rust receipt checker.
    func token(_ id: String) -> UInt64 {
        var key = Hasher()
        key.combine(pid)
        key.combine(id)
        return UInt64(bitPattern: Int64(key.finalize()))
    }

    func inventory() -> [[UInt64]]? {
        let app = AXUIElementCreateApplication(pid)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(app,kAXWindowsAttribute as CFString,&raw) == .success,
              let windows = raw as? [AXUIElement], windows.count <= 8,
              let ids = documents(), ids.numberOfItems == windows.count else { return nil }
        for window in windows {
            var subrole: CFTypeRef?
            guard AXUIElementCopyAttributeValue(window,kAXSubroleAttribute as CFString,&subrole) == .success,
                  subrole as? String == "AXStandardWindow" else { return nil }
            var modal: CFTypeRef?
            guard AXUIElementCopyAttributeValue(window,kAXModalAttribute as CFString,&modal) == .success,
                  modal as? Bool == false else { return nil }
            var sheets: CFTypeRef?
            let result = AXUIElementCopyAttributeValue(window,"AXSheets" as CFString,&sheets)
            guard result == .attributeUnsupported || result == .noValue ||
                  (result == .success && (sheets as? [AXUIElement])?.isEmpty == true) else { return nil }
        }
        var records = [[UInt64]]()
        var available = Set<String>()
        for index in windows.indices {
            guard let id = ids.atIndex(index+1)?.stringValue, !id.isEmpty,
                  available.insert(id).inserted else { return nil }
        }
        for index in windows.indices {
            guard let window = spec("cwin","indx",Descriptor(int32:Int32(index+1))),
                  let number = property("ID  ",window)?.int32Value, number > 0,
                  let doc = property("docu",window),
                  let id = property("ID  ",doc)?.stringValue, available.remove(id) != nil,
                  property("file",doc)?.typeCodeValue == code("msng"),
                  property("pDbo",doc)?.booleanValue == true,
                  let modified = property("imod",doc)?.booleanValue,
                  let assigned = property("Tmpl",doc),
                  let template = property("ID  ",assigned)?.stringValue,
                  let body = property("pTxt",doc)?.stringValue, body.utf8.count <= 1_048_576
            else { return nil }
            var digest = Hasher()
            digest.combine(body.utf8.count)
            for byte in body.utf8 { digest.combine(byte) }
            digest.combine(modified)
            digest.combine(template)
            records.append([token(id),UInt64(number),UInt64(bitPattern:Int64(digest.finalize())),body.isEmpty ? 1 : 0])
        }
        guard available.isEmpty, Set(records.map { $0[0] }).count == records.count,
              Set(records.map { $0[1] }).count == records.count, Pages(pid) != nil else { return nil }
        return records.sorted { $0[0] < $1[0] }
    }

    func blankTemplate() -> Descriptor? {
        // Probe stable built-in template identifiers directly, independent
        // of the localized display name or the user's default template.
        for id in ["com.apple.iWork.Pages.template.Blank", "Blank"] {
            if let template = spec("tmpl", "ID  ", Descriptor(string: id)),
               property("ID  ", template)?.stringValue == id { return template }
        }
        return nil
    }

    func make(_ template: Descriptor) -> Descriptor? {
        let request = event("crel")
        let props = Descriptor.record()
        props.setDescriptor(template, forKeyword: code("Tmpl"))
        request.setParam(Descriptor(typeCode: code("docu")), forKeyword: code("kocl"))
        request.setParam(props, forKeyword: code("prdt"))
        return result(request)
    }

    func readback(_ created: Descriptor, _ template: Descriptor) -> UInt64? {
        guard created.descriptorType == typeObjectSpecifier,
              let id = property("ID  ", created)?.stringValue, !id.isEmpty,
              let records = inventory(), records.contains(where: { $0[0] == token(id) && $0[3] == 1 }),
              let window = spec("cwin", "indx", Descriptor(int32: 1)),
              let doc = property("docu", window), property("ID  ", doc)?.stringValue == id,
              let assigned = property("Tmpl", doc),
              let expected = property("ID  ", template)?.stringValue,
              property("ID  ", assigned)?.stringValue == expected,
              let file = property("file", doc), file.typeCodeValue == code("msng"),
              property("pDbo", doc)?.booleanValue == true,
              property("pTxt", doc)?.stringValue == "",
              property("imod", doc)?.booleanValue == false,
              Pages(pid) != nil
        else { return nil }
        return token(id)
    }
}

@_cdecl("skydive_pages_inventory")
public func pagesInventory(_ pid: Int32, _ buffer: UnsafeMutablePointer<UInt64>, _ capacity: Int32) -> Int32 {
    autoreleasepool {
        guard let pages = Pages(pid), pages.blankTemplate() != nil, let rows = pages.inventory(),
              rows.count * 4 <= Int(capacity) else { return -1 }
        for (i, value) in rows.flatMap({$0}).enumerated() { buffer[i] = value }
        return Int32(rows.count)
    }
}

// 0 = definitely not sent, 1 = uncertain, 2 = independently read back.
@_cdecl("skydive_pages_blank")
public func pagesBlank(_ pid: Int32, _ expected: UnsafePointer<UInt64>, _ count: Int32, _ context: UnsafeRawPointer,
                       _ active: @convention(c) (UnsafeRawPointer) -> Bool,
                       _ token: UnsafeMutablePointer<UInt64>) -> Int32 {
    autoreleasepool {
        guard let pages = Pages(pid), let template = pages.blankTemplate(),
              let baseline = pages.inventory(), count >= 0, count < 8, baseline.count == Int(count),
              baseline.flatMap({$0}).elementsEqual(UnsafeBufferPointer(start:expected,count:Int(count)*4)),
              Pages(pid) != nil, active(context) else { return 0 }
        guard let doc = pages.make(template), let id = pages.readback(doc, template), id != 0 else { return 1 }
        token.pointee = id
        return 2
    }
}

// Launch a fresh process only. A resident Pages process may instead be
// brought forward for the empty-session check. Never send Reopen to it.
@_cdecl("skydive_editor_pid")
public func editorPID(_ pages: Bool) -> Int32 {
    let apps = NSRunningApplication.runningApplications(withBundleIdentifier:
        pages ? "com.apple.iWork.Pages" : "com.apple.TextEdit")
    if apps.isEmpty { return 0 }
    guard apps.count == 1, let app = apps.first, !app.isTerminated,
          app.bundleURL?.resolvingSymlinksInPath().path ==
            (pages ? "/Applications/Pages.app" : "/System/Applications/TextEdit.app") else { return -1 }
    return app.processIdentifier
}

private final class EditorLaunch: @unchecked Sendable {
    let done = DispatchSemaphore(value: 0)
    var pid: Int32 = 0
}

@_cdecl("skydive_editor_start")
public func startEditor(_ pages: Bool, _ expected: Int32, _ context: UnsafeRawPointer,
                        _ active: @convention(c) (UnsafeRawPointer) -> Bool) -> Int32 {
    autoreleasepool {
        guard !Thread.isMainThread, expected >= 0, editorPID(pages) == expected,
              AXIsProcessTrusted(), CGPreflightListenEventAccess() else { return -1 }
        if expected > 0 {
            guard pages, let app = NSRunningApplication(processIdentifier: expected),
                  editorPID(true) == expected, active(context) else { return -1 }
            return app.activate(options: []) ? expected : 0
        }
        let path = pages ? "/Applications/Pages.app" : "/System/Applications/TextEdit.app"
        let config = NSWorkspace.OpenConfiguration()
        config.addsToRecentItems = false
        config.promptsUserIfNeeded = false
        config.createsNewApplicationInstance = true
        config.arguments = ["-ApplePersistenceIgnoreState", "YES"]
        let receipt = EditorLaunch()
        guard editorPID(pages) == 0, active(context) else { return -1 }
        NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: path), configuration: config) { app, error in
            if error == nil { receipt.pid = app?.processIdentifier ?? 0 }
            receipt.done.signal()
        }
        guard receipt.done.wait(timeout: .now() + .seconds(6)) == .success else { return 0 }
        return receipt.pid
    }
}

// The receipt is a process-local hash of the actual Pages document ID.
// Resolve by unique ID again rather than writing to "document 1".
private extension Pages {
    func insert(token: UInt64, text: String, current: () -> Bool) -> Int32 {
        guard !text.isEmpty, let template = blankTemplate(),
              let before = inventory(), let windowBefore = spec("cwin","indx",Descriptor(int32:1)),
              let front = property("docu",windowBefore),
              let id = property("ID  ",front)?.stringValue, self.token(id) == token,
              let doc = spec("docu", "ID  ", Descriptor(string: id)),
              let body = spec("prop", "prop", Descriptor(typeCode: code("pTxt")), doc),
              readback(doc, template) == token else { return 0 }
        let request = event("setd")
        request.setParam(body, forKeyword: keyDirectObject)
        request.setParam(Descriptor(string: text), forKeyword: code("data"))
        guard Pages(pid) != nil, property("pTxt", doc)?.stringValue == "", current() else { return 0 }
        _ = result(request)
        guard Pages(pid) != nil, let after = inventory(), after.count == before.count,
              after.filter({ $0[0] != token }) == before.filter({ $0[0] != token }),
              let window = spec("cwin", "indx", Descriptor(int32: 1)),
              let displayed = property("docu", window),
              property("ID  ", displayed)?.stringValue == id,
              property("file", doc)?.typeCodeValue == code("msng"),
              property("pTxt", doc)?.stringValue == text,
              property("imod", doc)?.booleanValue == true else { return 1 }
        return 2
    }
}

@_cdecl("skydive_pages_fill")
public func fillPages(_ pid: Int32, _ token: UInt64, _ raw: UnsafePointer<CChar>,
                      _ context: UnsafeRawPointer,
                      _ active: @convention(c) (UnsafeRawPointer) -> Bool) -> Int32 {
    autoreleasepool {
        guard let pages = Pages(pid), let text = String(validatingUTF8: raw) else { return 0 }
        return pages.insert(token: token, text: text) { active(context) }
    }
}

// Called only from the explicit Pages Automation setup button.
@_cdecl("skydive_request_pages_access")
public func requestPagesAccess() -> Bool {
    autoreleasepool {
        let pid = editorPID(true)
        guard pid > 0, Bundle.main.object(forInfoDictionaryKey: "NSAppleEventsUsageDescription") != nil
        else { return false }
        let target = Descriptor(processIdentifier: pid)
        guard let address = target.aeDesc else { return false }
        return AEDeterminePermissionToAutomateTarget(address, typeWildCard, typeWildCard, true) == noErr
    }
}

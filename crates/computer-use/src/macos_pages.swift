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

private func spec(_ kind: String, _ form: String, _ key: Descriptor, _ parent: Descriptor? = nil) -> Descriptor? {
    let record = Descriptor.record()
    record.setDescriptor(Descriptor(typeCode: code(kind)), forKeyword: AEKeyword(keyAEDesiredClass))
    record.setDescriptor(Descriptor(enumCode: code(form)), forKeyword: AEKeyword(keyAEKeyForm))
    record.setDescriptor(key, forKeyword: AEKeyword(keyAEKeyData))
    record.setDescriptor(parent ?? Descriptor.null(), forKeyword: AEKeyword(keyAEContainer))
    return record.coerce(toDescriptorType: typeObjectSpecifier)
}

private struct Pages {
    let pid: Int32
    let target: Descriptor

    init?(_ pid: Int32, foreground: Bool = true) {
        guard pid > 0, pid != getpid(), AXIsProcessTrusted(), CGPreflightListenEventAccess(),
              let app = NSRunningApplication(processIdentifier: pid),
              !foreground || NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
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

    // AppKit's title-bar accessory can appear in AXWindows as a small
    // dialog. Ignore only a nonmodal, unfocused accessory with no document
    // or sheets, fully contained by a standard window's title strip.
    private func accessory(_ node: AXUIElement, in windows: [AXUIElement]) -> Bool {
        func frame(_ item: AXUIElement) -> CGRect? {
            var point: CFTypeRef?
            var size: CFTypeRef?
            var rect = CGRect.zero
            guard AXUIElementCopyAttributeValue(item, kAXPositionAttribute as CFString, &point) == .success,
                  AXUIElementCopyAttributeValue(item, kAXSizeAttribute as CFString, &size) == .success,
                  let point = point, let size = size,
                  CFGetTypeID(point) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID(),
                  AXValueGetValue(point as! AXValue, .cgPoint, &rect.origin),
                  AXValueGetValue(size as! AXValue, .cgSize, &rect.size),
                  rect.width > 0, rect.height > 0 else { return nil }
            return rect
        }
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(node,kAXFocusedAttribute as CFString,&raw) == .success,
              raw as? Bool == false,
              AXUIElementCopyAttributeValue(node,kAXDocumentAttribute as CFString,&raw) == .noValue,
              let rect = frame(node), rect.width <= 96, rect.height <= 32 else { return false }
        return windows.contains { parent in
            var kind: CFTypeRef?
            guard AXUIElementCopyAttributeValue(parent,kAXSubroleAttribute as CFString,&kind) == .success,
                  kind as? String == "AXStandardWindow", let parentFrame = frame(parent) else { return false }
            return CGRect(x: parentFrame.minX, y: parentFrame.minY, width: parentFrame.width, height: 48).contains(rect)
        }
    }

    func inventory(foreground: Bool = true) -> [[UInt64]]? {
        let app = AXUIElementCreateApplication(pid)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(app,kAXWindowsAttribute as CFString,&raw) == .success,
              let allWindows = raw as? [AXUIElement], allWindows.count <= 12,
              let ids = documents() else { return nil }
        var windows = [AXUIElement]()
        for window in allWindows {
            var subrole: CFTypeRef?
            guard AXUIElementCopyAttributeValue(window,kAXSubroleAttribute as CFString,&subrole) == .success else { return nil }
            var modal: CFTypeRef?
            guard AXUIElementCopyAttributeValue(window,kAXModalAttribute as CFString,&modal) == .success,
                  modal as? Bool == false else { return nil }
            var sheets: CFTypeRef?
            let result = AXUIElementCopyAttributeValue(window,"AXSheets" as CFString,&sheets)
            guard result == .attributeUnsupported || result == .noValue ||
                  (result == .success && (sheets as? [AXUIElement])?.isEmpty == true) else { return nil }
            // The inactive warnings palette survives dismissal of the cold
            // open panel. It has no associated script document.
            if subrole as? String == "AXFloatingWindow" {
                var focused: CFTypeRef?
                guard AXUIElementCopyAttributeValue(window,kAXFocusedAttribute as CFString,&focused) == .success,
                      focused as? Bool == false else { return nil }
                continue
            }
            if subrole as? String == "AXDialog", accessory(window, in: allWindows) { continue }
            guard subrole as? String == "AXStandardWindow" else { return nil }
            windows.append(window)
        }
        // Only visible tabs have an AX window. Enumerate *every* script
        // document by ID, then associate visible windows with those IDs.
        // Zero denotes a background tab and can never be an action target.
        let count = ids.numberOfItems
        guard count <= 8, count >= windows.count,
              count == 0 || !windows.isEmpty else { return nil }
        var visible = [String: UInt64]()
        for index in windows.indices {
            guard let window = spec("cwin", "indx", Descriptor(int32: Int32(index + 1))),
                  let number = property("ID  ", window)?.int32Value, number > 0,
                  let doc = property("docu", window),
                  let id = property("ID  ", doc)?.stringValue, !id.isEmpty,
                  visible.updateValue(UInt64(number), forKey: id) == nil else { return nil }
        }
        guard Set(visible.values).count == visible.count else { return nil }
        var records = [[UInt64]]()
        var seen = Set<String>()
        for index in 0..<count {
            guard let id = ids.atIndex(index + 1)?.stringValue, !id.isEmpty,
                  seen.insert(id).inserted,
                  let doc = spec("docu", "ID  ", Descriptor(string: id)),
                  property("ID  ", doc)?.stringValue == id,
                  let file = property("file", doc),
                  let modified = property("imod", doc)?.booleanValue,
                  let assigned = property("Tmpl", doc),
                  let template = property("ID  ", assigned)?.stringValue,
                  property("pDbo", doc)?.booleanValue == true,
                  let body = property("pTxt", doc)?.stringValue, body.utf8.count <= 1_048_576
            else { return nil }
            let saved = file.typeCodeValue != code("msng")
            var digest = Hasher()
            if saved {
                // Never read the file from disk or expose its URL to the planner.
                guard let url = file.fileURLValue, url.isFileURL else { return nil }
                digest.combine(url.standardizedFileURL.absoluteString)
            }
            digest.combine(body.utf8.count)
            for byte in body.utf8 { digest.combine(byte) }
            digest.combine(modified)
            digest.combine(template)
            let state: UInt64 = (body.isEmpty ? 1 : 0) | (saved ? 2 : 0)
            records.append([token(id), visible.removeValue(forKey: id) ?? 0,
                            UInt64(bitPattern: Int64(digest.finalize())), state])
        }
        guard visible.isEmpty, Set(records.map { $0[0] }).count == records.count,
              Pages(pid, foreground: foreground) != nil else { return nil }
        return records.sorted { $0[0] < $1[0] }
    }

    // Bind the AX selection to the exact body and window, even with other
    // documents open. A sidebar, header or represented file fails this proof.
    func bodyToken(windowID: UInt64, text: UnsafeBufferPointer<UInt16>) -> UInt64? {
        guard windowID > 0, windowID <= UInt64(Int32.max),
              let window = spec("cwin", "ID  ", Descriptor(int32: Int32(windowID))),
              property("ID  ", window)?.int32Value == Int32(windowID),
              let doc = property("docu",window),
              let id = property("ID  ",doc)?.stringValue, !id.isEmpty,
              property("file",doc)?.typeCodeValue == code("msng"),
              property("pDbo",doc)?.booleanValue == true,
              let value = property("pTxt",doc)?.stringValue,
              value.utf16.elementsEqual(text),
              let again = property("docu", window),
              property("ID  ", again)?.stringValue == id,
              property("file",again)?.typeCodeValue == code("msng")
        else { return nil }
        return token(id)
    }

    func blankTemplate() -> Descriptor? {
        // Probe stable built-in template identifiers directly, independent
        // of the localized display name or the user's default template.
        for id in ["Application/Blank/ISO", "Application/Blank/US", "com.apple.iWork.Pages.template.Blank", "Blank"] {
            if let template = spec("tmpl", "ID  ", Descriptor(string: id)),
               property("ID  ", template)?.stringValue == id,
               let name = property("pnam", template)?.stringValue, !name.isEmpty,
               let named = spec("tmpl", "name", Descriptor(string: name)),
               property("ID  ", named)?.stringValue == id { return named }
        }
        return nil
    }

    func make(_ template: Descriptor) -> Descriptor? {
        let request = event("crel")
        let props = Descriptor.record()
        props.setDescriptor(template, forKeyword: code("Tmpl"))
        request.setParam(Descriptor(typeCode: code("docu")), forKeyword: code("kocl"))
        request.setParam(props, forKeyword: code("prdt"))
        // Pages requires an explicit application subject for creation.
        request.setAttribute(Descriptor.null(), forKeyword: code("subj"))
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

@_cdecl("skydive_pages_body")
public func pagesBody(_ pid: Int32, _ windowID: UInt64, _ foreground: Bool,
                      _ text: UnsafePointer<UInt16>, _ length: Int32) -> UInt64 {
    autoreleasepool {
        guard (0...16384).contains(length), let app = Pages(pid, foreground: foreground),
              let token = app.bodyToken(windowID: windowID, text: UnsafeBufferPointer(start: text, count: Int(length))),
              Pages(pid, foreground: foreground) != nil else { return 0 }
        return token
    }
}

@_cdecl("skydive_pages_inventory")
public func pagesInventory(_ pid: Int32, _ buffer: UnsafeMutablePointer<UInt64>, _ capacity: Int32, _ foreground: Bool) -> Int32 {
    autoreleasepool {
        guard let pages = Pages(pid, foreground: foreground), pages.blankTemplate() != nil,
              let rows = pages.inventory(foreground: foreground),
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
        // Create once. Pages can register a tab in the script dictionary
        // before AppKit has published its window and editable body.
        guard let doc = pages.make(template) else { return 1 }
        let until = ProcessInfo.processInfo.systemUptime + 3
        repeat {
            guard active(context), Pages(pid) != nil else { return 1 }
            if let id = pages.readback(doc, template), id != 0 {
                token.pointee = id
                return 2
            }
            Thread.sleep(forTimeInterval: 0.08)
        } while ProcessInfo.processInfo.systemUptime < until
        return 1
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
            // Yield cooperatively from the composer. A refusal here has
            // never issued New and needs no document reconciliation.
            if app.isActive { return expected }
            return DispatchQueue.main.sync {
                guard editorPID(true) == expected, active(context) else { return -1 }
                if #available(macOS 14.0, *), NSApp?.isActive == true {
                    NSApplication.shared.yieldActivation(to: app)
                    return app.activate(from: .current, options: []) ? expected : -1
                }
                return app.activate(options: []) ? expected : -1
            }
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
        request.setAttribute(Descriptor.null(), forKeyword: code("subj"))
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

@_cdecl("skydive_pages_access_ready")
public func pagesAccessReady(_ pid: Int32) -> Bool {
    autoreleasepool { Pages(pid) != nil }
}

// Read-only permission preflight for an already running, verified editor.
// No event is sent and a background window is never brought forward.
@_cdecl("skydive_pages_automation_ready")
public func pagesAutomationReady(_ pid: Int32) -> Bool {
    autoreleasepool { Pages(pid, foreground: false) != nil }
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

// Only an already-authorized, running system Mail instance. All event codes
// are fixed by Mail.sdef. No recipient, address, send, save or script API.
@_cdecl("skydive_mail_pid")
public func mailPID(_ permission: Int32) -> Int32 {
    let clients = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.mail")
    guard clients.count == 1, let client = clients.first, !client.isTerminated,
          client.bundleURL?.resolvingSymlinksInPath().path == "/System/Applications/Mail.app",
          client.executableURL?.resolvingSymlinksInPath().path == "/System/Applications/Mail.app/Contents/MacOS/Mail"
    else { return 0 }
    if permission == 0 { return client.processIdentifier }
    let address = Descriptor(processIdentifier: client.processIdentifier)
    guard let desc = address.aeDesc,
          AEDeterminePermissionToAutomateTarget(desc, typeWildCard, typeWildCard, permission == 2) == noErr
    else { return 0 }
    return client.processIdentifier
}

@_cdecl("skydive_mail_compose")
public func mailCompose(_ pid: Int32, _ raw: UnsafePointer<CChar>, _ context: UnsafeRawPointer,
                        _ active: @convention(c) (UnsafeRawPointer) -> Bool) -> Int32 {
    autoreleasepool {
        guard pid > 0, mailPID(1) == pid, let text = String(validatingCString: raw), !text.isEmpty else { return 0 }
        let address = Descriptor(processIdentifier: pid)
        func query(_ event: String, _ direct: Descriptor, _ value: Descriptor? = nil) -> Descriptor? {
            let req = Descriptor(eventClass: code("core"), eventID: code(event), targetDescriptor: address,
                                 returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
            req.setParam(direct, forKeyword: keyDirectObject)
            if let value = value { req.setParam(value, forKeyword: keyAEData) }
            guard let reply = try? req.sendEvent(options: [.waitForReply,.neverInteract], timeout: 2),
                  (reply.paramDescriptor(forKeyword: keyErrorNumber)?.int32Value ?? 0) == 0 else { return nil }
            return reply.paramDescriptor(forKeyword: keyDirectObject)
        }
        func prop(_ key: String, _ object: Descriptor) -> Descriptor? {
            spec("prop","prop",Descriptor(typeCode: code(key)), object)
        }
        var ordinal = code("all ")
        guard let all = Descriptor(descriptorType: typeAbsoluteOrdinal, bytes: &ordinal, length: 4),
              let messages = spec("bcke","indx",all,nil),
              let before = query("getd",messages), before.descriptorType == typeAEList, before.numberOfItems == 0
        else { return 0 }
        let create = Descriptor(eventClass: code("core"), eventID: code("crel"), targetDescriptor: address,
                                returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
        let props = Descriptor.record()
        props.setDescriptor(Descriptor(boolean: true), forKeyword: code("pvis"))
        props.setDescriptor(Descriptor(string: ""), forKeyword: code("ctnt"))
        create.setParam(Descriptor(typeCode: code("bcke")), forKeyword: code("kocl"))
        create.setParam(props, forKeyword: code("prdt"))
        guard mailPID(1) == pid, active(context) else { return 0 }
        guard let reply = try? create.sendEvent(options: [.waitForReply,.neverInteract], timeout: 3),
              (reply.paramDescriptor(forKeyword: keyErrorNumber)?.int32Value ?? 0) == 0,
              let message = reply.paramDescriptor(forKeyword: keyDirectObject),
              message.descriptorType == typeObjectSpecifier,
              let identity = prop("ID  ",message), let id = query("getd",identity)?.int32Value,
              let body = prop("ctnt",message), let visible = prop("pvis",message)
        else { return 1 }
        func clean(_ expected: String) -> Bool {
            guard mailPID(1) == pid, let open = query("getd",messages), open.descriptorType == typeAEList,
                  open.numberOfItems == 1, query("getd",identity)?.int32Value == id,
                  query("getd",visible)?.booleanValue == true else { return false }
            for kind in ["trcp","crcp","brcp","atts"] {
                guard let objects = spec(kind,"indx",all,kind == "atts" ? body : message),
                      let values = query("getd",objects), values.descriptorType == typeAEList,
                      values.numberOfItems == 0 else { return false }
            }
            guard let rendered = query("getd",body)?.stringValue else { return false }
            let value = rendered.replacingOccurrences(of:"\r\n",with:"\n").replacingOccurrences(of:"\r",with:"\n")
            return value == expected || value == expected + "\n"
        }
        guard clean(""), active(context) else { return 1 }
        _ = query("setd",body,Descriptor(string: text))
        return clean(text) ? 2 : 1
    }
}

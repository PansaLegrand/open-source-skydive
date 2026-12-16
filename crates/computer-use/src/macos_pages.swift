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

    // The initial hardware trial admits only an empty foreground Pages
    // instance. Restored documents, sheets and choosers remain unsupported.
    func empty() -> Bool {
        let root = AXUIElementCreateApplication(pid)
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(root, kAXWindowsAttribute as CFString, &value) == .success
            && (value as? [AXUIElement])?.isEmpty == true && documents()?.numberOfItems == 0
    }

    func blankTemplate() -> Descriptor? {
        guard let template = spec("tmpl", "name", Descriptor(string: "Blank")),
              let id = property("ID  ", template)?.stringValue,
              ["Blank", "com.apple.iWork.Pages.template.Blank"].contains(id)
        else { return nil }
        return spec("tmpl", "ID  ", Descriptor(string: id))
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
              let ids = documents(), ids.numberOfItems == 1, ids.atIndex(1)?.stringValue == id,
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
        var key = Hasher()
        key.combine(pid)
        key.combine(id)
        return UInt64(bitPattern: Int64(key.finalize()))
    }
}

@_cdecl("skydive_pages_empty")
public func pagesEmpty(_ pid: Int32) -> Bool {
    autoreleasepool {
        guard let pages = Pages(pid), pages.empty(), pages.blankTemplate() != nil else { return false }
        return Pages(pid) != nil
    }
}

// 0 = definitely not sent, 1 = uncertain, 2 = independently read back.
@_cdecl("skydive_pages_blank")
public func pagesBlank(_ pid: Int32, _ context: UnsafeRawPointer,
                       _ active: @convention(c) (UnsafeRawPointer) -> Bool,
                       _ token: UnsafeMutablePointer<UInt64>) -> Int32 {
    autoreleasepool {
        guard let pages = Pages(pid), let template = pages.blankTemplate(),
              pages.empty(), Pages(pid) != nil, active(context) else { return 0 }
        guard let doc = pages.make(template), let id = pages.readback(doc, template), id != 0 else { return 1 }
        token.pointee = id
        return 2
    }
}

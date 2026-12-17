// Typed object specifiers from the installed Keynote scripting dictionary.
// All events use one process address and never request an OS interaction.
import AppKit
import ApplicationServices
import Carbon

typealias AE = NSAppleEventDescriptor
private func code(_ key: String) -> UInt32 {
    precondition(key.utf8.count == 4)
    return key.utf8.reduce(0) { ($0 << 8) | UInt32($1) }
}

private func object(_ kind: String, _ form: String, _ key: AE, _ parent: AE? = nil) throws -> AE {
    let r = AE.record()
    r.setDescriptor(AE(typeCode: code(kind)), forKeyword: AEKeyword(keyAEDesiredClass))
    r.setDescriptor(AE(enumCode: code(form)), forKeyword: AEKeyword(keyAEKeyForm))
    r.setDescriptor(key, forKeyword: AEKeyword(keyAEKeyData))
    r.setDescriptor(parent ?? AE.null(), forKeyword: AEKeyword(keyAEContainer))
    guard let o = r.coerce(toDescriptorType: typeObjectSpecifier) else { throw Failure("specifier") }
    return o
}

private func at(_ kind: String, _ index: Int, _ parent: AE? = nil) throws -> AE {
    try object(kind, "indx", AE(int32: Int32(index)), parent)
}

private func prop(_ key: String, _ parent: AE) throws -> AE {
    try object("prop", "prop", AE(typeCode: code(key)), parent)
}

struct Snapshot: Equatable {
    let id: String
    let window: Int32
    var sizes: [Double]
    var selected: Int
    let titles: [String]
    let structures: [Int32]
    let fonts: [String]
    let otherText: [String]
}

struct Deck {
    let app: NSRunningApplication
    let fixture: Fixture
    let start: Double
    var pid: Int32 { app.processIdentifier }
    var address: AE { AE(processIdentifier: pid) }

    func check() throws {
        guard pid > 0, !app.isTerminated, app.bundleIdentifier == bundleID,
              let launch = app.launchDate, let current = NSRunningApplication(processIdentifier: pid),
              !current.isTerminated, current.bundleIdentifier == bundleID,
              current.launchDate == launch, current.executableURL == app.executableURL,
              current.bundleURL?.resolvingSymlinksInPath().path == appURL.path,
              current.executableURL?.resolvingSymlinksInPath().path == appURL.appendingPathComponent("Contents/MacOS/Keynote").path
        else { throw Failure("process_changed") }
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { throw Failure("focus_changed") }
        try requireQuiet(start)
    }

    private func event(_ event: String, _ direct: AE, suite: String = "core") -> AE {
        let e = AE(eventClass: code(suite), eventID: code(event), targetDescriptor: address,
                   returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
        e.setParam(direct, forKeyword: keyDirectObject)
        return e
    }

    private func send(_ e: AE, write: Bool = false) throws -> AE {
        try check()
        // A preflight is not a lease. Both Keynote interactions and TCC
        // prompts must stay disabled if access changes before this send.
        let silent = AE.SendOptions(rawValue: UInt(kAEDoNotPromptForUserConsent))
        let reply: AE
        do {
            reply = try e.sendEvent(options: [.waitForReply, .neverInteract, silent], timeout: write ? 12 : 1.5)
        } catch {
            let status = write ? "write_unconfirmed" : "read_unconfirmed"
            throw Failure(status + "_" + String((error as NSError).code))
        }
        let number = reply.paramDescriptor(forKeyword: keyErrorNumber)?.int32Value ?? 0
        if number != 0 {
            let status = write ? "write_rejected" : "read_rejected"
            throw Failure(status + "_" + String(number))
        }
        return reply.paramDescriptor(forKeyword: keyDirectObject) ?? AE.null()
    }

    private func get(_ obj: AE) throws -> AE { try send(event("getd", obj)) }

    private func count(_ kind: String, in parent: AE = AE.null()) throws -> Int32 {
        let e = event("cnte", parent)
        e.setParam(AE(typeCode: code(kind)), forKeyword: code("kocl"))
        let result = try send(e)
        guard result.descriptorType == typeSInt32 || result.descriptorType == typeSInt64 else {
            throw Failure("inventory_unavailable")
        }
        return result.int32Value
    }

    func empty() throws -> Bool { try count("docu") == 0 }

    private func requireClean(_ doc: AE) throws {
        let modified = try get(prop("imod", doc))
        guard [typeBoolean, typeFalse].contains(modified.descriptorType), !modified.booleanValue
        else { throw Failure("unsaved") }
    }

    private func document(_ id: String) throws -> AE {
        try object("docu", "ID  ", AE(string: id))
    }

    private func local(_ url: URL, directory: Bool = false) throws {
        let values = try url.resourceValues(forKeys: [
            .volumeIsLocalKey, .isUbiquitousItemKey, .isSymbolicLinkKey
        ])
        // The resource key can be absent for ordinary local files. The
        // filesystem query and exact disposable root are both mandatory.
        if values.isUbiquitousItem == true || manager.isUbiquitousItem(at: url) {
            throw Failure("synced_destination")
        }
        guard values.volumeIsLocal == true, values.isSymbolicLink == false,
              url.deletingLastPathComponent().resolvingSymlinksInPath().path ==
                (directory ? manager.temporaryDirectory.resolvingSymlinksInPath().path : fixture.folder.path)
        else { throw Failure("nonlocal_destination") }
        _ = try FileIdentity(url, directory: directory)
    }

    private func identity(saved: Bool) throws -> (String, Int32) {
        try check()
        guard permission(address) == 0 else { throw Failure("automation_required") }
        guard try count("docu") == 1 else { throw Failure("document_count") }
        let win = try at("cwin", 1)
        let number = try get(prop("ID  ", win)).int32Value
        guard number > 0, let id = try get(prop("ID  ", at("docu", 1))).stringValue, !id.isEmpty,
              let linked = try get(prop("ID  ", get(prop("docu", win)))).stringValue, linked == id
        else { throw Failure("window_identity") }
        let doc = try document(id)
        let location = try get(prop("file", doc))
        try fixture.check()
        try local(fixture.folder, directory: true)
        try local(fixture.source)
        guard let editor = focused(pid, name: saved ? "Edited" : fixture.stem)
        else { throw Failure("editor_unavailable") }
        if saved {
            guard let url = location.fileURLValue, url.isFileURL,
                  url.resolvingSymlinksInPath().path == fixture.saved.path
            else { throw Failure("unexpected_save_location") }
            try local(fixture.saved)
            guard let string = ax(editor, "AXDocument") as? String,
                  let path = URL(string: string), path.isFileURL,
                  path.resolvingSymlinksInPath().path == fixture.saved.path
            else { throw Failure("ax_location_mismatch") }
        } else {
            guard let name = try get(prop("pnam", doc)).stringValue,
                  name == fixture.stem || name == fixture.source.lastPathComponent
            else { throw Failure("import_name_changed") }
            if let url = location.fileURLValue {
                // An imported file may autosave to a synchronized directory.
                // A matching UUID is not authority to change that copy.
                if url.lastPathComponent == fixture.stem + ".key",
                   manager.isUbiquitousItem(at: url) { throw Failure("synced_destination") }
                guard url.isFileURL, url.resolvingSymlinksInPath().path == fixture.source.path
                else { throw Failure("unexpected_import_location") }
            } else if location.descriptorType != typeType || location.typeCodeValue != code("msng") {
                throw Failure("unverified_import_location")
            }
        }
        return (id, number)
    }

    private func titleText(_ slide: AE, expected: String) throws -> AE {
        let item = try prop("sdti", slide)
        let text = try prop("pDTx", item)
        guard try get(prop("Ktsh", slide)).booleanValue,
              try get(text).stringValue == expected else { throw Failure("title_unavailable") }
        let locked = try get(prop("pLck", item))
        guard [typeBoolean, typeFalse].contains(locked.descriptorType), !locked.booleanValue
        else { throw Failure("title_locked") }
        return text
    }

    // Avoid position queries on off-slide objects. Keynote can change the
    // displayed slide while evaluating those. Bind only the native title
    // role for writes, and preserve bystanders with the same wording but
    // different point sizes in the full text inventory.
    private func textProof(_ slide: AE, title: String, size: Double) throws -> [String] {
        let n = try count("shtx", in: slide)
        guard (1...48).contains(n) else { throw Failure("text_item_count") }
        var proof = [String]()
        var matched = false
        for index in 0..<Int(n) {
            let object = try at("shtx", index + 1, slide)
            let text = try prop("pDTx", object)
            guard let value = try get(text).stringValue else { throw Failure("text_unavailable") }
            if value.isEmpty { proof.append("empty"); continue }
            let points = try get(prop("ptsz", text)).doubleValue
            guard points.isFinite, points > 0, let font = try get(prop("font", text)).stringValue, !font.isEmpty
            else { throw Failure("text_style_unavailable") }
            if value == title && points == size {
                proof.append("title:" + font)
                matched = true
            } else {
                proof.append(digest(Data("\(points)\0\(font)\0\(value)".utf8)))
            }
        }
        guard matched else { throw Failure("missing_title_readback") }
        return proof
    }

    private func selectedSlide(_ doc: AE) throws -> Int {
        let selected = try get(prop("crsl", doc))
        let n = Int(try get(prop("KSdN", selected)).int32Value)
        guard n >= 1, n <= fixture.titles.count else { throw Failure("unverified_selection") }
        return n
    }

    func snapshot(saved: Bool, requirePristine: Bool = false) throws -> Snapshot {
        let (id, window) = try identity(saved: saved)
        let doc = try document(id)
        if requirePristine { try requireClean(doc) }
        let selected = try selectedSlide(doc)
        guard try count("KnSd", in: doc) == Int32(fixture.titles.count) else { throw Failure("slide_count") }
        var sizes = [Double](), titles = [String](), fonts = [String](), structure = [Int32]()
        var proofs = [String]()
        for (i, title) in fixture.titles.enumerated() {
            let slide = try at("KnSd", i + 1, doc)
            let text = try titleText(slide, expected: title)
            guard let actual = try get(text).stringValue, actual == title else { throw Failure("changed_title") }
            let size = try get(prop("ptsz", text)).doubleValue
            guard size.isFinite, (1...500).contains(size),
                  let font = try get(prop("font", text)).stringValue, !font.isEmpty else { throw Failure("font_unavailable") }
            sizes.append(size)
            titles.append(actual)
            fonts.append(font)
            structure.append(try count("fmti", in: slide))
            structure.append(try count("shct", in: slide))
            let lines = try textProof(slide, title: actual, size: size)
            structure.append(Int32(lines.count))
            proofs += lines
        }
        let check = try identity(saved: saved)
        guard check == (id, window) else { throw Failure("changed_during_observation") }
        guard try selectedSlide(doc) == selected else { throw Failure("selection_in_transition") }
        return Snapshot(id: id, window: window, sizes: sizes, selected: selected, titles: titles, structures: structure,
                        fonts: fonts, otherText: proofs)
    }

    func apply(_ request: Request, to before: Snapshot, saved: Bool, dispatch: () -> Void) throws -> Snapshot? {
        let doc = try document(before.id)
        var expected = before
        let change: AE
        // The first edit of an unsaved import can cause an automatic
        // synchronized save. Only a verified local copy can be edited.
        guard saved || request.op == "save" else { throw Failure("local_save_required") }
        switch request.op {
        case "select":
            guard let n = request.slide, n > 0, n <= before.sizes.count, n != before.selected else {
                throw Failure("invalid_selection")
            }
            change = try event("setd", prop("crsl", doc))
            change.setParam(try at("KnSd", n, doc), forKeyword: code("data"))
            expected.selected = n
        case "size":
            guard let n = request.slide, n > 0, n <= before.sizes.count,
                  n == before.selected, let points = request.points, points.isFinite, (8...160).contains(points),
                  points != before.sizes[n - 1]
            else { throw Failure("invalid_size") }
            let text = try titleText(at("KnSd", n, doc), expected: before.titles[n - 1])
            change = event("setd", try prop("ptsz", text))
            change.setParam(AE(double: points), forKeyword: code("data"))
            expected.sizes[n - 1] = points
        case "export":
            try fixture.requireUnused(fixture.exported)
            change = event("expo", doc, suite: "Knst")
            change.setParam(AE(fileURL: fixture.exported), forKeyword: code("kfil"))
            change.setParam(AE(enumCode: code("Kppt")), forKeyword: code("exft"))
        case "save":
            guard !saved else { throw Failure("already_saved") }
            try fixture.requireUnused(fixture.saved)
            change = event("save", doc)
            change.setParam(AE(fileURL: fixture.saved), forKeyword: code("kfil"))
            // The .key destination chooses the native format. No conversion option is needed.
        case "close":
            guard saved else { throw Failure("unsaved") }
            change = event("clos", doc)
        default: throw Failure("unsupported")
        }
        guard try identity(saved: saved) == (before.id, before.window) else { throw Failure("changed") }
        try fixture.check()
        if request.op == "save" { try fixture.requireUnused(fixture.saved) }
        if request.op == "export" { try fixture.requireUnused(fixture.exported) }
        // Never supply a "discard changes" option. An editor requiring
        // interaction must refuse the non-interactive close.
        if request.op == "close" || request.op == "save" { try requireClean(doc) }
        guard try selectedSlide(doc) == before.selected else { throw Failure("selection_changed") }
        try check()
        dispatch()
        _ = try send(change, write: true)
        if request.op == "close" {
            guard try empty() else { throw Failure("close_unverified") }
            return nil
        }
        pause(0.1)
        let actual = try snapshot(saved: true, requirePristine: request.op == "save")
        guard expected.id == actual.id else { throw Failure("document_replaced") }
        guard expected.window == actual.window else { throw Failure("window_replaced") }
        guard expected.sizes == actual.sizes else { throw Failure("size_mismatch") }
        guard expected == actual else { throw Failure("layout_or_text_changed") }
        if request.op == "export" || request.op == "save" {
            let url = request.op == "export" ? fixture.exported : fixture.saved
            try local(url)
        }
        try fixture.check()
        return actual
    }
}

import AppKit
import Foundation

struct Request: Decodable {
    let op: String
    let permit, revision: UInt64?
    let pid, window: Int32?
    let document, source, sha256: String?
    let titles: [String]?
    let slide: Int?
    let points: Double?
}

final class Worker {
    var deck: Deck?
    var last: Snapshot?
    var saved = false
    var used: UInt64 = 0
    var revision: UInt64 = 0
    var attempted = false
    var uncertain = false
    var diagnostics: Reply = [:]

    private func token(_ snapshot: Snapshot) -> String { digest(Data(snapshot.id.utf8)) }
    private func report(_ s: Snapshot) -> Reply {
        ["ok": true, "status": "verified", "document": token(s), "window": s.window,
         "pid": deck!.pid, "sizes": s.sizes, "titles": s.titles, "selected": s.selected]
    }

    private func perform(_ r: Request) throws -> Reply {
        if r.op == "preflight" { return preflight() }
        if r.op == "inspect" {
            guard let deck, let last else { throw Failure("no_binding") }
            try deck.fixture.check()
            let observed = try deck.snapshot(saved: saved)
            guard observed == last else { throw Failure("changed") }
            return report(observed)
        }
        guard !uncertain, let id = r.permit, id > used, r.revision == revision else {
            throw Failure("stale_permit")
        }
        used = id
        if r.op == "open" {
            guard deck == nil, revision == 0, let src = r.source, let hash = r.sha256, let titles = r.titles
            else { throw Failure("invalid_open") }
            let fixture = try Fixture(source: src, sha256: hash, titles: titles)
            let start = elapsed()
            let check = preflight()
            guard check["ok"] as? Bool == true else { return check }
            let app = try launch(fixture, start: start) { self.attempted = true }
            let probe = Deck(app: app, fixture: fixture, start: start)
            deck = probe
            diagnostics["pid"] = probe.pid
            var status = -600
            while elapsed() - start < 16 {
                try requireQuiet(start)
                status = permission(probe.address)
                diagnostics["automation"] = status
                if let win = focused(probe.pid, name: fixture.stem) {
                    diagnostics.merge(inspectAX(win)) { _, new in new }
                    break
                }
                if app.isTerminated { throw Failure("terminated") }
                pause(0.15)
            }
            guard status == 0 else { throw Failure("automation_required") }
            // A new import may still be settling its initial slide. No
            // target is bound yet. Only a quiet, clean read can bind one.
            let snapshot: Snapshot
            do {
                snapshot = try probe.snapshot(saved: false, requirePristine: true)
            } catch let failure as Failure where failure.status == "selection_in_transition" {
                try requireQuiet(start)
                diagnostics["importResampled"] = true
                snapshot = try probe.snapshot(saved: false, requirePristine: true)
            }
            last = snapshot
            revision += 1
            return report(snapshot)
        }
        guard let deck, let last, r.pid == deck.pid, r.document == token(last), r.window == last.window
        else { throw Failure("unbound_target") }
        try deck.fixture.check()
        let observed = try deck.snapshot(saved: saved)
        guard observed == last else { throw Failure("changed") }
        let after = try deck.apply(r, to: observed, saved: saved) { self.attempted = true }
        self.last = after
        saved = saved || r.op == "save"
        revision += 1
        if let after { return report(after) }
        return ["ok": true, "status": "closed"]
    }

    func handle(_ line: String) -> Reply {
        attempted = false
        var result: Reply
        do {
            guard line.utf8.count <= 65536 else { throw Failure("too_large") }
            result = try perform(JSONDecoder().decode(Request.self, from: Data(line.utf8)))
        } catch {
            result = ["ok": false, "status": (error as? Failure)?.status ?? "invalid_request"]
        }
        if attempted && result["ok"] as? Bool != true { uncertain = true }
        result.merge(diagnostics) { old, _ in old }
        result["revision"] = revision
        result["attempted"] = attempted
        return result
    }
}

let worker = Worker()
while let line = readLine() {
    autoreleasepool {
        let reply = worker.handle(line)
        if let data = try? JSONSerialization.data(withJSONObject: reply, options: [.sortedKeys]) {
            FileHandle.standardOutput.write(data + Data([10]))
        }
    }
}

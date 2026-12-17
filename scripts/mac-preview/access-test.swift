// Run with the production policy and synthetic responses. No OS permissions,
// keyboard events or desktop input are requested by this test.
import Foundation

@main struct Checks {
    static func main() {
        let access = EventAccess()
        var calls = 0
        func prove() -> Bool { calls += 1; return true }
        precondition(access.allowed(direct: true, trusted: { fatalError() }, now: 1, probe: prove))
        precondition(!access.allowed(direct: false, trusted: { false }, now: 2, probe: prove))
        precondition(calls == 0)
        precondition(!access.allowed(direct: false, trusted: { true }, now: 3, probe: { false }))
        precondition(access.allowed(direct: false, trusted: { true }, now: 4, probe: prove))
        precondition(access.allowed(direct: false, trusted: { true }, now: 4.1, probe: prove))
        precondition(calls == 1)
        precondition(!access.allowed(direct: false, trusted: { false }, now: 4.2, probe: prove))
        precondition(!access.allowed(direct: false, trusted: { true }, now: 4.3, probe: { false }))
        precondition(access.allowed(direct: false, trusted: { true }, now: 5, probe: prove))
        precondition(!access.allowed(direct: false, trusted: { true }, now: 5.5, probe: { false }))
        precondition(calls == 2)
        print("Verified direct access, AX fallback, denial, expiry and revocation.")
    }
}

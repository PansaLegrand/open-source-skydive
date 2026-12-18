// The OS may grant event listening through Accessibility without a separate
// Input Monitoring entry. Never infer that a working event source exists
// solely from the name of an enabled app in System Settings.
import ApplicationServices
import Foundation

// Only used when the direct preflight failed for an AX-trusted process.
// A single requested event type prevents a partially permitted mouse tap
// from masquerading as keyboard access. No run loop ever receives the tap.
private func keyboardAccess() -> Bool {
    guard let port = CGEvent.tapCreate(
        tap: .cgSessionEventTap, place: .tailAppendEventTap, options: .listenOnly,
        eventsOfInterest: CGEventMask(1) << CGEventType.keyDown.rawValue,
        callback: { _, _, _, _ in nil }, userInfo: nil
    ) else { return false }
    defer { CFMachPortInvalidate(port) }
    return CFMachPortIsValid(port) && CGEvent.tapIsEnabled(tap: port)
}

// Avoid creating a tap for every takeover poll. Recheck AX trust even when
// the probe is cached. A denial clears the proof immediately.
final class EventAccess {
    private let lock = NSLock()
    private var verifiedUntil: TimeInterval = 0

    func allowed(direct: Bool, trusted: () -> Bool, now: TimeInterval, probe: () -> Bool) -> Bool {
        if direct { return true }
        let authorized = trusted()
        lock.lock()
        defer { lock.unlock() }
        guard authorized else {
            verifiedUntil = 0
            return false
        }
        if now < verifiedUntil { return true }
        guard probe() else { return false }
        verifiedUntil = now + 0.5
        return true
    }
}

private let access = EventAccess()

@_cdecl("skydive_event_access")
public func skydiveEventAccess() -> Bool {
    access.allowed(direct: CGPreflightListenEventAccess(), trusted: { AXIsProcessTrusted() },
                   now: ProcessInfo.processInfo.systemUptime, probe: keyboardAccess)
}

// Query physical hardware HID state (.hidSystemState) so synthetic CGEventPost
// actions created from .privateState never self-trigger physical takeover while
// real user trackpad, mouse, and keyboard input still preempts immediately.
@_cdecl("skydive_motion_count")
public func skydiveMotionCount() -> UInt32 {
  CGEventSource.counterForEventType(.hidSystemState, eventType: .mouseMoved)
}

@_cdecl("skydive_motion_age")
public func skydiveMotionAge() -> Double {
  CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: .mouseMoved)
}

@_cdecl("skydive_discrete_age")
public func skydiveDiscreteAge() -> Double {
  let discrete: [CGEventType] = [.keyDown, .keyUp, .flagsChanged, .scrollWheel,
    .leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown, .rightMouseUp,
    .rightMouseDragged, .otherMouseDown, .otherMouseUp, .otherMouseDragged,
    .tabletPointer, .tabletProximity]
  var earliest = Double.greatestFiniteMagnitude
  for event in discrete {
    let age = CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: event)
    guard age.isFinite, age >= 0 else { return -1 }
    earliest = min(earliest, age)
  }
  return earliest
}

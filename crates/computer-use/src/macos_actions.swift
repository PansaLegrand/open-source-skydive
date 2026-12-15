// Restrict row selection to Finder's content list and the external M1 fixture.
// Resolve the actual owner locally, regardless of the user's display language.
import AppKit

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

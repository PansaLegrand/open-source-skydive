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

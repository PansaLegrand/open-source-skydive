// Publish the already verified pair as one directory, on one volume.
import AppKit
import Darwin

let args = CommandLine.arguments
guard args.count == 5 else { exit(2) }
let source = args[1], destination = args[2]
let existing = args[3] == "replace"
let restart = args[4] == "run"
let binaries = ["Open Source Skydive.app", "Skydive Reports.app"].map {
    URL(fileURLWithPath: destination).appendingPathComponent($0).standardizedFileURL.path
}
let apps = NSWorkspace.shared.runningApplications
if restart && apps.contains(where: {
    ["io.github.pansalegrand.opensourceskydive", "io.github.pansalegrand.opensourceskydive.preview"]
        .contains($0.bundleIdentifier ?? "") &&
    $0.bundleURL?.standardizedFileURL.path != binaries[0] && !$0.isTerminated
}) {
    fputs("Quit any other Skydive preview first. It was left running.\n", stderr)
    exit(1)
}
let running = apps.filter {
    guard let path = $0.bundleURL?.standardizedFileURL.path else { return false }
    return binaries.contains(path) && !$0.isTerminated
}
for app in running {
    guard restart, existing, running.count == 1,
          app.bundleURL?.standardizedFileURL.path == binaries[0] else {
        fputs("Quit the managed preview and Reports first, or use npm run dev:mac to restart only the preview.\n", stderr)
        exit(1)
    }
    guard app.terminate() else { exit(1) }
    let limit = Date(timeIntervalSinceNow: 8)
    while !app.isTerminated && Date() < limit { RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1)) }
    guard app.isTerminated else {
        fputs("The preview is still running. Installation stopped.\n", stderr)
        exit(1)
    }
}
guard renamex_np(source, destination, UInt32(existing ? RENAME_SWAP : RENAME_EXCL)) == 0 else {
    perror("Could not install the preview")
    exit(1)
}

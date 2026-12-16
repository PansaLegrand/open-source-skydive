// Disposable AppKit process. Its own views are the only state it changes.
// No document URLs, persistence, Apple Events, synthetic input or provider.
import AppKit

@main
@MainActor
final class Editor: NSObject, NSApplicationDelegate {
    private var editors: [NSWindow] = []

    static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let editor = Editor()
        app.delegate = editor
        withExtendedLifetime(editor) { app.run() }
    }
    func applicationDidFinishLaunching(_ notification: Notification) {
        show(populated: true)
        NSApp.activate(ignoringOtherApps: true)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            print("fixture-ready")
            fflush(stdout)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 30) { NSApp.terminate(nil) }
        DispatchQueue.global().async {
            while let line = readLine() {
                DispatchQueue.main.async { self.transition(line) }
            }
            DispatchQueue.main.async { NSApp.terminate(nil) }
        }
    }
    private func show(populated: Bool, editable: Bool = true) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 480, height: 260),
          styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.tabbingMode = .disallowed
        window.title = "Skydive · Disposable editor"
        let text = NSTextView(frame: window.contentView!.bounds)
        text.textContainerInset = NSSize(width: 20, height: 20)
        text.font = NSFont.systemFont(ofSize: 18)
        text.string = populated ? "Synthetic note for the editor test" : ""
        text.isEditable = editable
        text.isAutomaticSpellingCorrectionEnabled = false
        window.contentView!.addSubview(text)
        window.center()
        window.setFrameOrigin(NSPoint(x: window.frame.origin.x + CGFloat(editors.count * 24), y: window.frame.origin.y))
        editors.append(window)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(text)
    }
    private func transition(_ mode: String) {
        guard NSApp.isActive, editors.count == 1 else { return }
        switch mode {
        case "blank": show(populated: false)
        case "populated": show(populated: true)
        case "readonly": show(populated: false, editable: false)
        case "duplicate": show(populated: false); show(populated: false)
        case "replace": show(populated: false); editors.removeFirst().close()
        case "unchanged": break
        default: return
        }
        print("fixture-applied")
        fflush(stdout)
    }
}
